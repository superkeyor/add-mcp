// Package server is a small MCP server for tools: JSON-RPC 2.0 with initialize, ping,
// tools/list and tools/call, standard library only. Serve runs it over stdio
// (newline-delimited JSON); Respond answers one message, for other transports.
package server

import (
	"bufio"
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"io"
)

// Versions are the protocol versions served, newest first; the first is offered
// when a client asks for one not listed.
var Versions = []string{"2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"}

// JSON-RPC error codes.
const (
	ParseError     = -32700
	InvalidRequest = -32600
	MethodNotFound = -32601
	InvalidParams  = -32602
	InternalError  = -32603
)

// Content is one item of a tool result: text, or an image with Data in base64.
type Content struct {
	Type     string `json:"type"`
	Text     string `json:"text,omitempty"`
	Data     string `json:"data,omitempty"`
	MimeType string `json:"mimeType,omitempty"`
}

// Result is a tool's answer. IsError marks a failure the agent should read and act on.
type Result struct {
	Content []Content `json:"content"`
	IsError bool      `json:"isError,omitempty"`
}

// Text is a successful result with one text item.
func Text(s string) Result { return Result{Content: []Content{{Type: "text", Text: s}}} }

// Fail is a failed result with one text item.
func Fail(s string) Result { return Result{Content: []Content{{Type: "text", Text: s}}, IsError: true} }

// Tool is one MCP tool. Call's error means invalid arguments (JSON-RPC invalid params);
// any other failure is a Result with IsError.
type Tool struct {
	Name        string
	Description string
	InputSchema json.RawMessage // a JSON Schema object
	Annotations any             // optional, e.g. map[string]bool{"readOnlyHint": true}
	Call        func(ctx context.Context, args json.RawMessage) (Result, error)
}

// Typed adapts fn to Tool.Call: it decodes the arguments strictly into T (unknown
// fields are invalid params); absent or null arguments give T's zero value.
func Typed[T any](fn func(ctx context.Context, args T) Result) func(context.Context, json.RawMessage) (Result, error) {
	return func(ctx context.Context, raw json.RawMessage) (Result, error) {
		var args T
		raw = bytes.TrimSpace(raw)
		if len(raw) > 0 && !bytes.Equal(raw, []byte("null")) {
			decoder := json.NewDecoder(bytes.NewReader(raw))
			decoder.DisallowUnknownFields()
			if err := decoder.Decode(&args); err != nil {
				return Result{}, err
			}
		}
		return fn(ctx, args), nil
	}
}

// Server describes the tool's MCP server.
type Server struct {
	Name         string
	Version      string
	Instructions string // the agent guide's first paragraph
	Tools        []Tool
}

type request struct {
	JSONRPC string          `json:"jsonrpc"`
	ID      json.RawMessage `json:"id"`
	Method  string          `json:"method"`
	Params  json.RawMessage `json:"params"`
}

// ErrorBody is a JSON-RPC error response; a nil id becomes null.
func ErrorBody(id json.RawMessage, code int, message string) []byte {
	if id == nil {
		id = json.RawMessage("null")
	}
	body, _ := json.Marshal(map[string]any{"jsonrpc": "2.0", "id": id,
		"error": map[string]any{"code": code, "message": message}})
	return body
}

// Respond answers one JSON-RPC message. It returns nil for notifications and for
// responses from the client, which need no answer.
func (s *Server) Respond(ctx context.Context, raw []byte) []byte {
	raw = bytes.TrimSpace(raw)
	if len(raw) > 0 && raw[0] == '[' {
		return ErrorBody(nil, InvalidRequest, "JSON-RPC batches are not supported")
	}
	var req request
	if err := json.Unmarshal(raw, &req); err != nil {
		return ErrorBody(nil, ParseError, "parse error")
	}
	if req.Method == "" {
		var head map[string]json.RawMessage
		json.Unmarshal(raw, &head)
		if _, ok := head["result"]; ok {
			return nil
		}
		if _, ok := head["error"]; ok {
			return nil
		}
	}
	if req.ID == nil && req.Method != "" {
		return nil
	}
	if req.JSONRPC != "2.0" || req.Method == "" {
		return ErrorBody(req.ID, InvalidRequest, "invalid JSON-RPC request")
	}
	result, code, message := s.dispatch(ctx, req)
	if code != 0 {
		return ErrorBody(req.ID, code, message)
	}
	body, err := json.Marshal(map[string]any{"jsonrpc": "2.0", "id": req.ID, "result": result})
	if err != nil {
		return ErrorBody(req.ID, InternalError, "could not encode the result")
	}
	return body
}

func (s *Server) dispatch(ctx context.Context, req request) (any, int, string) {
	switch req.Method {
	case "initialize":
		var params struct {
			ProtocolVersion string `json:"protocolVersion"`
		}
		json.Unmarshal(req.Params, &params)
		version := Versions[0]
		for _, v := range Versions {
			if params.ProtocolVersion == v {
				version = v
			}
		}
		result := map[string]any{
			"protocolVersion": version,
			"capabilities":    map[string]any{"tools": map[string]any{}},
			"serverInfo":      map[string]any{"name": s.Name, "version": s.Version},
		}
		if s.Instructions != "" {
			result["instructions"] = s.Instructions
		}
		return result, 0, ""
	case "ping":
		return map[string]any{}, 0, ""
	case "tools/list":
		return map[string]any{"tools": s.list()}, 0, ""
	case "tools/call":
		var params struct {
			Name      string          `json:"name"`
			Arguments json.RawMessage `json:"arguments"`
		}
		if err := json.Unmarshal(req.Params, &params); err != nil {
			return nil, InvalidParams, "invalid tools/call params"
		}
		for _, t := range s.Tools {
			if t.Name != params.Name {
				continue
			}
			result, err := t.Call(ctx, params.Arguments)
			if err != nil {
				return nil, InvalidParams, "invalid arguments for " + t.Name + ": " + err.Error()
			}
			if result.Content == nil {
				result.Content = []Content{}
			}
			return result, 0, ""
		}
		return nil, InvalidParams, "unknown tool " + quote(params.Name)
	}
	return nil, MethodNotFound, "method not found: " + req.Method
}

func quote(s string) string { b, _ := json.Marshal(s); return string(b) }

func (s *Server) list() []map[string]any {
	tools := []map[string]any{}
	for _, t := range s.Tools {
		item := map[string]any{"name": t.Name, "description": t.Description, "inputSchema": t.InputSchema}
		if t.Annotations != nil {
			item["annotations"] = t.Annotations
		}
		tools = append(tools, item)
	}
	return tools
}

// Serve answers newline-delimited JSON-RPC from in on out until in ends.
func (s *Server) Serve(ctx context.Context, in io.Reader, out io.Writer) error {
	reader := bufio.NewReader(in)
	writer := bufio.NewWriter(out)
	for {
		line, readErr := reader.ReadBytes('\n')
		if len(bytes.TrimSpace(line)) > 0 {
			if reply := s.Respond(ctx, line); reply != nil {
				if _, err := writer.Write(append(reply, '\n')); err != nil {
					return err
				}
				if err := writer.Flush(); err != nil {
					return err
				}
			}
		}
		if errors.Is(readErr, io.EOF) {
			return nil
		}
		if readErr != nil {
			return readErr
		}
	}
}
