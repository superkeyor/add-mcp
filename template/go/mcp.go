package main

import (
	"bytes"
	"context"
	"encoding/json"
	"io"
	"strings"

	"github.com/superkeyor/mcpkit/server"
)

// mcpServer is mcptemplate's MCP server. Each tool builds a command's arguments and runs
// it through run, so the command line and MCP behave the same.
func mcpServer() *server.Server {
	readOnly := map[string]bool{"readOnlyHint": true}
	return &server.Server{Name: "mcptemplate", Version: version, Instructions: agentGuide.Instructions(), Tools: []server.Tool{
		{Name: "help", Description: "Read the mcptemplate agent guide. Call this first.", Annotations: readOnly,
			InputSchema: json.RawMessage(`{"type":"object","properties":{"topic":{"type":"string","description":"\"guide [SECTION[,SECTION]]\" for the agent guide (default), or a command name"}},"additionalProperties":false}`),
			Call: server.Typed(func(ctx context.Context, a struct {
				Topic string `json:"topic"`
			}) server.Result {
				topic := strings.Fields(a.Topic)
				if len(topic) == 0 {
					topic = []string{"guide"}
				}
				return runTool(ctx, append([]string{"help"}, topic...))
			})},
		{Name: "doctor", Description: "Read-only setup checks with the next step for each problem; `mcptemplate setup` in a terminal fixes what it can.",
			Annotations: readOnly, InputSchema: json.RawMessage(`{"type":"object","properties":{},"additionalProperties":false}`),
			Call: server.Typed(func(ctx context.Context, _ struct{}) server.Result {
				report, err := json.MarshalIndent(tool().Report(ctx, io.Discard), "", "  ")
				if err != nil {
					return server.Fail(err.Error())
				}
				return server.Text(string(report))
			})},
		{Name: "hello", Description: "Greet someone: the template's sample tool.", Annotations: readOnly,
			InputSchema: json.RawMessage(`{"type":"object","properties":{"name":{"type":"string","description":"Who to greet (default: world)"}},"additionalProperties":false}`),
			Call: server.Typed(func(ctx context.Context, a struct {
				Name string `json:"name"`
			}) server.Result {
				args := []string{"hello"}
				if a.Name != "" {
					args = append(args, a.Name)
				}
				return runTool(ctx, args)
			})},
	}}
}

// runTool runs a command with no input and turns its output into a tool result.
func runTool(ctx context.Context, args []string) server.Result {
	var out, errw bytes.Buffer
	if code := run(ctx, args, strings.NewReader(""), &out, &errw); code != exitOK {
		return server.Fail(strings.TrimSpace(errw.String() + "\n" + out.String()))
	}
	return server.Text(out.String())
}
