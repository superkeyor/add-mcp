package server

import (
	"bytes"
	"context"
	"encoding/json"
	"strings"
	"testing"
)

type echoArgs struct {
	Text string `json:"text"`
}

func demo() *Server {
	return &Server{Name: "demo", Version: "1.0.0", Instructions: "Call help first.", Tools: []Tool{{
		Name: "echo", Description: "Echo text.", InputSchema: json.RawMessage(`{"type":"object","properties":{"text":{"type":"string"}}}`),
		Annotations: map[string]bool{"readOnlyHint": true},
		Call: Typed(func(_ context.Context, a echoArgs) Result {
			if a.Text == "" {
				return Fail("text is required")
			}
			return Text(a.Text)
		}),
	}}}
}

func answer(t *testing.T, s *Server, message string) map[string]any {
	t.Helper()
	reply := s.Respond(context.Background(), []byte(message))
	if reply == nil {
		return nil
	}
	var m map[string]any
	if err := json.Unmarshal(reply, &m); err != nil {
		t.Fatalf("%s: %v", reply, err)
	}
	return m
}

func TestRespond(t *testing.T) {
	s := demo()
	init := answer(t, s, `{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}`)["result"].(map[string]any)
	if init["protocolVersion"] != "2025-06-18" || init["instructions"] != "Call help first." {
		t.Fatalf("initialize %v", init)
	}
	if v := answer(t, s, `{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"1999"}}`)["result"].(map[string]any)["protocolVersion"]; v != Versions[0] {
		t.Fatalf("unknown version answered with %v", v)
	}
	if answer(t, s, `{"jsonrpc":"2.0","method":"notifications/initialized"}`) != nil ||
		answer(t, s, `{"jsonrpc":"2.0","id":7,"result":{}}`) != nil {
		t.Fatal("notifications and client responses need no answer")
	}
	list := answer(t, s, `{"jsonrpc":"2.0","id":2,"method":"tools/list"}`)["result"].(map[string]any)["tools"].([]any)
	if len(list) != 1 || list[0].(map[string]any)["annotations"] == nil {
		t.Fatalf("tools/list %v", list)
	}
	ok := answer(t, s, `{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"echo","arguments":{"text":"hi"}}}`)["result"].(map[string]any)
	if ok["content"].([]any)[0].(map[string]any)["text"] != "hi" || ok["isError"] != nil {
		t.Fatalf("echo %v", ok)
	}
	failed := answer(t, s, `{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"echo"}}`)["result"].(map[string]any)
	if failed["isError"] != true {
		t.Fatalf("missing text %v", failed)
	}
	for message, code := range map[string]float64{
		`not json`: ParseError,
		`[{"jsonrpc":"2.0","id":1,"method":"ping"}]`:                                                  InvalidRequest,
		`{"id":1,"method":"ping"}`:                                                                    InvalidRequest,
		`{"jsonrpc":"2.0","id":5,"method":"nope"}`:                                                    MethodNotFound,
		`{"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"nope"}}`:                     InvalidParams,
		`{"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"echo","arguments":{"x":1}}}`: InvalidParams,
	} {
		e, _ := answer(t, s, message)["error"].(map[string]any)
		if e == nil || e["code"] != code {
			t.Errorf("%s: error %v, want code %v", message, e, code)
		}
	}
}

func TestServe(t *testing.T) {
	var out bytes.Buffer
	in := strings.NewReader("{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}\n\n{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"ping\"}")
	if err := demo().Serve(context.Background(), in, &out); err != nil {
		t.Fatal(err)
	}
	if out.String() != "{\"id\":1,\"jsonrpc\":\"2.0\",\"result\":{}}\n{\"id\":2,\"jsonrpc\":\"2.0\",\"result\":{}}\n" {
		t.Fatalf("output %q", out.String())
	}
}
