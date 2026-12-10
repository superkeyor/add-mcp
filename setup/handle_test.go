package setup

import (
	"bytes"
	"context"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func handle(t *testing.T, tool Tool, args ...string) (int, bool, string, string) {
	t.Helper()
	var out, errw bytes.Buffer
	code, ok := tool.Handle(context.Background(), args, strings.NewReader(""), &out, &errw)
	return code, ok, out.String(), errw.String()
}

func TestHandleLeavesOtherCommands(t *testing.T) {
	_, tool, _ := fixture(t)
	for _, args := range [][]string{nil, {"mcp"}, {"help"}, {"help", "run"}, {"run", "doctor"}, {"help", "mcp"}, {"help", "doctor", "x"}} {
		if _, ok, _, _ := handle(t, tool, args...); ok || Handles(args) {
			t.Errorf("%q: handled, want left to the tool", args)
		}
	}
}

func TestHandleHelp(t *testing.T) {
	_, tool, _ := fixture(t)
	for args, want := range map[string]string{
		"help doctor":       "demo doctor",
		"setup --help":      "demo setup",
		"help mcp add":      "Set up this MCP server",
		"help mcp remove":   "Remove this MCP server",
		"mcp remove --help": "Remove this MCP server",
	} {
		code, ok, out, _ := handle(t, tool, strings.Fields(args)...)
		if !Handles(strings.Fields(args)) || !ok || code != ExitOK || !strings.Contains(out, want) {
			t.Errorf("%s: ok %v code %d, output lacks %q:\n%s", args, ok, code, want, out)
		}
	}
}

func TestHandleRuns(t *testing.T) {
	home, tool, _ := fixture(t)
	if code, ok, _, _ := handle(t, tool, "doctor"); !ok || code != ExitFailed {
		t.Fatalf("doctor: ok %v code %d, want handled with failures", ok, code)
	}
	if code, ok, _, errw := handle(t, tool, "mcp", "add", "cursor", "--offline"); !ok || code != ExitOK {
		t.Fatalf("mcp add: ok %v code %d: %s", ok, code, errw)
	}
	config, err := os.ReadFile(filepath.Join(home, ".cursor", "mcp.json"))
	if err != nil || !strings.Contains(string(config), `"demo"`) {
		t.Fatalf("mcp add wrote %q, %v", config, err)
	}
	if code, ok, _, errw := handle(t, tool, "mcp", "remove", "cursor", "--offline"); !ok || code != ExitOK {
		t.Fatalf("mcp remove: ok %v code %d: %s", ok, code, errw)
	}
	if code, ok, _, errw := handle(t, tool, "mcp", "add", "--bogus"); !ok || code != ExitFailed || !strings.HasPrefix(errw, "demo: ") {
		t.Fatalf("mcp add --bogus: ok %v code %d, stderr %q", ok, code, errw)
	}
}
