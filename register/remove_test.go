package register

import (
	"bytes"
	"context"
	"encoding/json"
	"io"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func TestRemoveKeepsTheRest(t *testing.T) {
	s := server{"peek", "/bin/peek", []string{"mcp"}}
	for _, tc := range []struct{ format, key, raw string }{
		{"json", "servers", "{\n // keep this\n \"servers\": {\"other\": {},},\n}"},
		{"toml", "mcp_servers", "# keep this\n[mcp_servers.other]\ncommand='x'\n"},
		{"toml", "mcp_servers", "# keep this\n\n[mcp_servers.other]\ncommand='x'\n\n[general]\nx = 1\n"},
		{"yaml-1.1", "mcp_servers", "# keep this\nmcp_servers:\n  other:\n    command: x\n"},
	} {
		t.Run(tc.format, func(t *testing.T) {
			c := client{Format: tc.format, Key: tc.key}
			path := filepath.Join(t.TempDir(), "fixture")
			if err := os.WriteFile(path, []byte(tc.raw), 0600); err != nil {
				t.Fatal(err)
			}
			if state, err := install(path, c, s, false); err != nil || state != "added" {
				t.Fatal(state, err)
			}
			for _, want := range []string{"removed", "absent"} {
				if state, err := uninstall(path, c, "peek"); err != nil || state != want {
					t.Fatalf("%s: %s %v", want, state, err)
				}
			}
			b, _ := os.ReadFile(path)
			if !bytes.Contains(b, []byte("keep this")) || !bytes.Contains(b, []byte("other")) || bytes.Contains(b, []byte("peek")) {
				t.Fatal(string(b))
			}
		})
	}
}

func TestRemoveTOMLSubtablesAndLastEntry(t *testing.T) {
	c := client{Format: "toml", Key: "mcp_servers"}
	raw := "[mcp_servers.other]\ncommand = 'x'\n\n[mcp_servers.peek]\ncommand = 'peek'\nargs = ['mcp']\n\n[mcp_servers.peek.env]\nA = '1'\n"
	ed, err := unplan([]byte(raw), c, "peek")
	if err != nil || ed.status != "ready" {
		t.Fatal(ed.status, err)
	}
	if got, want := string(ed.output), "[mcp_servers.other]\ncommand = 'x'\n"; got != want {
		t.Fatalf("%q", got)
	}
	// A dotted-key entry cannot be cut by table header: refuse instead of guessing.
	if _, err := unplan([]byte("[mcp_servers]\npeek.command = 'peek'\n"), c, "peek"); err == nil {
		t.Fatal("expected manual removal")
	}
}

func TestRemoveNativeOpenCode(t *testing.T) {
	c := client{Format: "json", Key: "mcp", Shape: "opencode", Resolver: "opencode"}
	ed, err := unplan([]byte(`{"mcp":{"servers":{"peek":{},"other":{}}}}`), c, "peek")
	if err != nil || ed.status != "ready" || bytes.Contains(ed.output, []byte("peek")) || !bytes.Contains(ed.output, []byte("other")) {
		t.Fatal(ed.status, err, string(ed.output))
	}
}

func TestRemoveMissingFileIsNotCreated(t *testing.T) {
	path := filepath.Join(t.TempDir(), "missing", "mcp.json")
	if state, err := uninstall(path, client{Format: "json", Key: "mcpServers"}, "peek"); err != nil || state != "absent" {
		t.Fatal(state, err)
	}
	if _, err := os.Stat(filepath.Dir(path)); !os.IsNotExist(err) {
		t.Fatal("created", err)
	}
}

func TestRemoveCommand(t *testing.T) {
	home, b := fixture(t)
	var out bytes.Buffer
	run := func(in string, args ...string) error {
		out.Reset()
		return Remove(context.Background(), "peek", append(args, "--offline"), b, strings.NewReader(in), &out, &out)
	}
	if err := run("", "cursor"); err != nil || !strings.Contains(out.String(), "cursor: Not registered") {
		t.Fatal(err, out.String())
	}
	if err := Run(context.Background(), "peek", "example", []string{"mcp"}, []string{"cursor", "--offline"}, b, strings.NewReader(""), &out, &out); err != nil {
		t.Fatal(err)
	}
	path := filepath.Join(home, ".cursor", "mcp.json")
	before, _ := os.ReadFile(path)
	if err := run("", "cursor", "--dry-run"); err != nil || !strings.Contains(out.String(), "would be removed") {
		t.Fatal(err, out.String())
	}
	if after, _ := os.ReadFile(path); !bytes.Equal(before, after) {
		t.Fatal("dry run wrote")
	}
	if err := run("1\n"); err != nil || !strings.Contains(out.String(), "1. cursor") || !strings.Contains(out.String(), "cursor: removed and verified") {
		t.Fatal(err, out.String())
	}
	if err := run("", "--all"); err != nil || !strings.Contains(out.String(), "not registered in any") {
		t.Fatal(err, out.String())
	}
	if err := run("", "no-such-app"); err == nil {
		t.Fatal("expected unknown client error")
	}
}

func TestRemoveKeepsStrictJSONStrict(t *testing.T) {
	raw := `{"theme": "dark", "mcpServers": {"peek": {"command": "peek"}, "wbs": {"command": "wbs"}}}`
	ed, err := unplan([]byte(raw), client{Format: "json", Key: "mcpServers"}, "peek")
	var v map[string]any
	if err != nil || json.Unmarshal(ed.output, &v) != nil || len(v["mcpServers"].(map[string]any)) != 1 {
		t.Fatal(err, string(ed.output))
	}
}

func TestRegisteredFindsAnyLauncher(t *testing.T) {
	home, b := fixture(t)
	path := filepath.Join(home, ".cursor", "mcp.json")
	if err := os.MkdirAll(filepath.Dir(path), 0700); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(path, []byte(`{"mcpServers": {"peekaboo": {"command": "/opt/elsewhere/peekaboo", "args": ["mcp"]}}}`), 0600); err != nil {
		t.Fatal(err)
	}
	apps, err := Registered(context.Background(), "peekaboo", b, true, io.Discard)
	if err != nil || len(apps) != 1 || apps[0].ID != "cursor" {
		t.Fatal(apps, err)
	}
	if apps, err := Registered(context.Background(), "peek", b, true, io.Discard); err != nil || len(apps) != 0 {
		t.Fatal(apps, err)
	}
}
