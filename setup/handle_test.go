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
		"help doctor":      "demo doctor",
		"setup --help":     "demo setup [engine | mcp]",
		"help install":     "demo setup [engine | mcp]",
		"install -h":       "demo install ...",
		"help uninstall":   "demo uninstall [engine | mcp]",
		"uninstall --help": "Remove demo's MCP server",
		"help update":      "demo update [options]",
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
	if code, ok, _, errw := handle(t, tool, "install", "mcp", "cursor", "-y", "--offline"); !ok || code != ExitOK {
		t.Fatalf("install mcp: ok %v code %d: %s", ok, code, errw)
	}
	config, err := os.ReadFile(filepath.Join(home, ".cursor", "mcp.json"))
	if err != nil || !strings.Contains(string(config), `"demo"`) {
		t.Fatalf("setup mcp wrote %q, %v", config, err)
	}
	if code, ok, _, errw := handle(t, tool, "uninstall", "mcp", "cursor", "--offline"); !ok || code != ExitOK {
		t.Fatalf("uninstall mcp: ok %v code %d: %s", ok, code, errw)
	}
	if config, _ := os.ReadFile(filepath.Join(home, ".cursor", "mcp.json")); strings.Contains(string(config), `"demo"`) {
		t.Fatalf("uninstall left %s", config)
	}
	if code, ok, _, errw := handle(t, tool, "setup", "--bogus"); !ok || code != ExitUsage || !strings.HasPrefix(errw, "demo: ") {
		t.Fatalf("setup --bogus: ok %v code %d, stderr %q", ok, code, errw)
	}
}

func TestRetiredCommands(t *testing.T) {
	_, tool, _ := fixture(t)
	for args, want := range map[string]string{
		"mcp add cursor":   "demo setup mcp",
		"mcp remove":       "demo uninstall mcp",
		"help mcp add":     "demo setup mcp",
		"setup --no-mcp":   "unknown argument",
		"setup engine x":   "not engine",
		"setup --list -y":  "--list takes",
		"uninstall --list": "unknown argument",
		"uninstall --json": "unknown argument",
		"doctor --dry-run": "unknown argument",
		"setup --print -y": "--print takes",
		"setup mcp engine": "", // engine here is a CLIENT name: unknown app, not a usage error
	} {
		code, ok, _, errw := handle(t, tool, strings.Fields(args)...)
		if want == "" {
			if !ok || code == ExitUsage {
				t.Errorf("%s: ok %v code %d: %s", args, ok, code, errw)
			}
			continue
		}
		if !ok || code != ExitUsage || !strings.Contains(errw, want) {
			t.Errorf("%s: ok %v code %d, stderr %q lacks %q", args, ok, code, errw, want)
		}
	}
}
