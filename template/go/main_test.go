package main

import (
	"bytes"
	"context"
	"encoding/json"
	"strings"
	"testing"
)

func runArgs(args ...string) (int, string, string) {
	var out, errw bytes.Buffer
	code := run(context.Background(), args, strings.NewReader(""), &out, &errw)
	return code, out.String(), errw.String()
}

func TestCommands(t *testing.T) {
	for _, c := range []struct {
		args string
		code int
		want string
	}{
		{"hello Ada", exitOK, "hello, Ada\n"},
		{"hello a b", exitUsage, ""},
		{"help hello", exitOK, "Greet"},
		{"hello --help", exitOK, "Greet"},
		{"help guide start", exitOK, "## start: "},
		{"help doctor", exitOK, "mcptemplate doctor"},
		{"help setup", exitOK, "mcptemplate setup [engine | mcp]"},
		{"help uninstall", exitOK, "mcptemplate uninstall [engine | mcp]"},
		{"mcp add", exitUsage, ""},
		{"version", exitOK, "mcptemplate "},
		{"nope", exitUsage, ""},
		{"mcp nope", exitUsage, ""},
	} {
		code, out, errw := runArgs(strings.Fields(c.args)...)
		if code != c.code || !strings.Contains(out, c.want) {
			t.Errorf("%s: exit %d, output %q, stderr %q", c.args, code, out, errw)
		}
	}
}

func TestMCP(t *testing.T) {
	in := strings.Join([]string{
		`{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}`,
		`{"jsonrpc":"2.0","method":"notifications/initialized"}`,
		`{"jsonrpc":"2.0","id":2,"method":"tools/list"}`,
		`{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"hello","arguments":{"name":"Ada"}}}`,
	}, "\n")
	var out bytes.Buffer
	if code := run(context.Background(), []string{"mcp"}, strings.NewReader(in), &out, &bytes.Buffer{}); code != exitOK {
		t.Fatalf("exit %d", code)
	}
	lines := strings.Split(strings.TrimSpace(out.String()), "\n")
	if len(lines) != 3 {
		t.Fatalf("replies %q", lines)
	}
	var list struct {
		Result struct{ Tools []struct{ Name string } }
	}
	json.Unmarshal([]byte(lines[1]), &list)
	if len(list.Result.Tools) != 3 {
		t.Fatalf("tools %s", lines[1])
	}
	if !strings.Contains(lines[2], `"text":"hello, Ada\n"`) {
		t.Fatalf("hello %s", lines[2])
	}
	if !strings.Contains(lines[0], `"instructions":"mcptemplate `) {
		t.Fatalf("initialize %s", lines[0])
	}
}
