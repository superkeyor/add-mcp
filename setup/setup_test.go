package setup

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"io"
	"net/http"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

type offline struct{}

func (offline) RoundTrip(*http.Request) (*http.Response, error) { return nil, errors.New("offline") }

// fixture gives a temporary home where only Cursor is detected, and a tool with
// one fixable check (backend) and one the user must fix (permission).
func fixture(t *testing.T) (home string, tool Tool, backend *bool) {
	t.Helper()
	home = t.TempDir()
	for _, k := range []string{"HOME", "USERPROFILE", "LOCALAPPDATA", "APPDATA", "XDG_CACHE_HOME", "XDG_CONFIG_HOME"} {
		t.Setenv(k, home)
	}
	for _, k := range []string{"CODEX_HOME", "HERMES_HOME", "KIMI_CODE_HOME", "GROK_HOME", "COPILOT_HOME"} {
		t.Setenv(k, "")
	}
	old := http.DefaultClient
	http.DefaultClient = &http.Client{Transport: offline{}}
	t.Cleanup(func() { http.DefaultClient = old })
	catalog, err := os.ReadFile("../clients.json")
	if err != nil {
		t.Fatal(err)
	}
	if err := os.Mkdir(filepath.Join(home, ".cursor"), 0700); err != nil {
		t.Fatal(err)
	}
	installed := false
	backend = &installed
	tool = Tool{Name: "demo", Command: "/opt/demo", Launch: []string{"mcp"}, Catalog: catalog,
		Checks: func(context.Context) []Check {
			b := Check{Name: "Backend", Status: OK}
			if !*backend {
				b.Status, b.Hint = Fail, "demo backend install"
				b.Fix = &Fix{Action: "Install the backend", Run: func(context.Context, io.Writer) error { *backend = true; return nil }}
			}
			return []Check{b, {Name: "Screen Recording", Status: Fail, Hint: "System Settings > Privacy & Security > Screen Recording"}}
		}}
	return home, tool, backend
}

func setup(t *testing.T, tool Tool, in string, args ...string) (Report, int, string) {
	t.Helper()
	var out, errw bytes.Buffer
	code := tool.Setup(context.Background(), append(args, "--json"), strings.NewReader(in), &out, &errw)
	var rep Report
	if err := json.Unmarshal(out.Bytes(), &rep); err != nil {
		t.Fatal(err, out.String(), errw.String())
	}
	return rep, code, errw.String()
}

func status(rep Report, name string) string {
	for _, c := range rep.Checks {
		if c.Name == name {
			return c.Status
		}
	}
	return "missing"
}

func TestDryRunChangesNothing(t *testing.T) {
	home, tool, backend := fixture(t)
	rep, code, _ := setup(t, tool, "", "--dry-run")
	if code != ExitRemaining || len(rep.Planned) != 2 || *backend || len(rep.Fixed) != 0 {
		t.Fatal(code, rep)
	}
	if _, err := os.Stat(filepath.Join(home, ".cursor", "mcp.json")); !os.IsNotExist(err) {
		t.Fatal("dry run wrote the config", err)
	}
}

func TestPartialSuccessThenNoChange(t *testing.T) {
	home, tool, backend := fixture(t)
	rep, code, progress := setup(t, tool, "", "--yes")
	if code != ExitRemaining || len(rep.Fixed) != 2 || !*backend || !strings.Contains(progress, "Checking again") {
		t.Fatal(code, rep, progress)
	}
	if status(rep, "MCP registration") != OK || status(rep, "Backend") != OK || status(rep, "Screen Recording") != Fail {
		t.Fatal(rep.Checks)
	}
	path := filepath.Join(home, ".cursor", "mcp.json")
	first, err := os.ReadFile(path)
	if err != nil {
		t.Fatal(err)
	}
	rep, code, progress = setup(t, tool, "", "--yes")
	if code != ExitRemaining || len(rep.Fixed) != 0 || strings.Contains(progress, "Checking again") {
		t.Fatal("second run", code, rep, progress)
	}
	if again, _ := os.ReadFile(path); !bytes.Equal(first, again) {
		t.Fatal("second run changed the config")
	}
}

func TestAnswersDecideEachFix(t *testing.T) {
	home, tool, backend := fixture(t)
	// Enter accepts the backend; end of input skips the app list.
	rep, code, progress := setup(t, tool, "\n")
	if code != ExitRemaining || !*backend || len(rep.Fixed) != 1 || !strings.Contains(progress, "[Y/n]") ||
		!strings.Contains(progress, "Detected apps") || !strings.Contains(progress, "1. cursor (Available)") {
		t.Fatal(code, rep, progress)
	}
	if _, err := os.Stat(filepath.Join(home, ".cursor", "mcp.json")); !os.IsNotExist(err) {
		t.Fatal("skipped registration ran", err)
	}
}

func TestWizardChoosesApps(t *testing.T) {
	home, tool, backend := fixture(t)
	// n declines the backend; 1 picks cursor from the detected apps.
	rep, code, progress := setup(t, tool, "n\n1\n")
	if code != ExitRemaining || *backend || len(rep.Declined) != 1 || status(rep, "MCP registration") != OK {
		t.Fatal(code, rep, progress)
	}
	if len(rep.Fixed) != 1 || rep.Fixed[0] != "Register demo: registered in cursor" {
		t.Fatal(rep.Fixed)
	}
	if config, err := os.ReadFile(filepath.Join(home, ".cursor", "mcp.json")); err != nil || !strings.Contains(string(config), `"demo"`) {
		t.Fatal(string(config), err)
	}
	// Again: nothing to fix; the list shows cursor configured and Enter skips.
	rep, _, progress = setup(t, tool, "n\n\n")
	if len(rep.Fixed) != 0 || !strings.Contains(progress, "cursor (Already configured)") {
		t.Fatal(rep, progress)
	}
}

func TestScopes(t *testing.T) {
	home, tool, backend := fixture(t)
	rep, _, _ := setup(t, tool, "", "engine", "-y")
	if !*backend || status(rep, "MCP registration") != "missing" || status(rep, "Backend") != OK {
		t.Fatal(rep)
	}
	if _, err := os.Stat(filepath.Join(home, ".cursor", "mcp.json")); !os.IsNotExist(err) {
		t.Fatal("setup engine registered", err)
	}
	rep, code, _ := setup(t, tool, "", "mcp", "-y")
	if code != ExitOK || len(rep.Checks) != 1 || status(rep, "MCP registration") != OK {
		t.Fatal(code, rep)
	}
}

func TestListAndPrint(t *testing.T) {
	_, tool, _ := fixture(t)
	var out, errw bytes.Buffer
	if code := tool.Setup(context.Background(), []string{"mcp", "--list", "--offline"}, strings.NewReader(""), &out, &errw); code != ExitOK ||
		!strings.Contains(out.String(), "Detected apps") || !strings.Contains(out.String(), "cursor (Available)") {
		t.Fatal(code, out.String(), errw.String())
	}
	out.Reset()
	if code := tool.Setup(context.Background(), []string{"--print"}, strings.NewReader(""), &out, &errw); code != ExitOK ||
		!strings.Contains(out.String(), `"/opt/demo"`) {
		t.Fatal(code, out.String())
	}
}

func TestUninstall(t *testing.T) {
	home, tool, backend := fixture(t)
	setup(t, tool, "", "-y")
	removed := 0
	tool.Removals = func(context.Context) []Check {
		if !*backend {
			return []Check{{Name: "Backend", Status: OK, Detail: "not installed"}, {Name: "Screen Recording", Status: Info, Hint: "System Settings"}}
		}
		return []Check{{Name: "Backend", Status: Warn, Detail: "installed", Fix: &Fix{Action: "Remove the backend",
			Run: func(context.Context, io.Writer) error { *backend = false; removed++; return nil }}}}
	}
	uninstall := func(in string, args ...string) (int, string) {
		var out, errw bytes.Buffer
		code := tool.Uninstall(context.Background(), args, strings.NewReader(in), &out, &errw)
		return code, out.String() + errw.String()
	}
	if code, text := uninstall("", "--dry-run", "--offline"); code != ExitRemaining || !*backend || !strings.Contains(text, "cursor: would be removed") ||
		!strings.Contains(text, "would: Remove the backend") {
		t.Fatal(code, text)
	}
	// Without -y: the MCP apps are a list to choose from (end of input skips), the engine asks.
	if code, text := uninstall("", "--offline"); code != ExitOK || !*backend || !strings.Contains(text, "1. cursor") || !strings.Contains(text, "Declined: Remove the backend") {
		t.Fatal(code, text)
	}
	if code, text := uninstall("", "-y", "--offline"); code != ExitOK || *backend || removed != 1 || !strings.Contains(text, "Removed: Remove the backend") {
		t.Fatal(code, text)
	}
	if config, _ := os.ReadFile(filepath.Join(home, ".cursor", "mcp.json")); strings.Contains(string(config), `"demo"`) {
		t.Fatal("entry left", string(config))
	}
	if code, text := uninstall("", "-y", "--offline"); code != ExitOK || removed != 1 || !strings.Contains(text, "not registered in any") {
		t.Fatal("second run", code, text)
	}
}

func TestFailedFixAndAllPassing(t *testing.T) {
	_, tool, _ := fixture(t)
	own := tool.Checks
	tool.Checks = func(ctx context.Context) []Check {
		return []Check{{Name: "Bridge", Status: Fail, Fix: &Fix{Action: "Start the bridge",
			Run: func(context.Context, io.Writer) error { return errors.New("port taken") }}}}
	}
	if rep, code, _ := setup(t, tool, "", "engine", "-y"); code != ExitFailed || len(rep.Failed) != 1 || status(rep, "MCP registration") != "missing" {
		t.Fatal(code, rep)
	}
	tool.Checks = func(ctx context.Context) []Check { return own(ctx)[:1] }
	if rep, code, _ := setup(t, tool, "", "mcp", "-y", "cursor"); code != ExitOK || len(rep.Fixed) != 1 {
		t.Fatal(code, rep)
	}
}

func TestDifferentEntryIsKept(t *testing.T) {
	home, tool, _ := fixture(t)
	path := filepath.Join(home, ".cursor", "mcp.json")
	original := []byte(`{"mcpServers": {"demo": {"command": "/elsewhere/demo", "args": ["mcp"]}}}`)
	if err := os.WriteFile(path, original, 0600); err != nil {
		t.Fatal(err)
	}
	rep, code, _ := setup(t, tool, "", "-y")
	if code != ExitRemaining || status(rep, "MCP registration") != Fail {
		t.Fatal(code, rep)
	}
	for _, c := range rep.Checks {
		if c.Name == "MCP registration" && (c.Fix != nil || !strings.Contains(c.Hint, "demo setup mcp lets you choose cursor")) {
			t.Fatal(c)
		}
	}
	if after, _ := os.ReadFile(path); !bytes.Equal(original, after) {
		t.Fatal("replaced a different entry")
	}
}

func TestEmbeddedCatalogAndData(t *testing.T) {
	_, tool, _ := fixture(t)
	tool.Catalog = nil // falls back to mcpkit.Catalog
	tool.Checks = func(context.Context) []Check {
		return []Check{{Name: "Extension", Status: OK, Data: map[string]any{"version": "1.2"}}}
	}
	rep, code, _ := setup(t, tool, "", "-y")
	if code != ExitOK || status(rep, "MCP registration") != OK {
		t.Fatal(code, rep)
	}
	if v := rep.Checks[0].Data.(map[string]any)["version"]; v != "1.2" {
		t.Fatal(rep.Checks[0])
	}
}

func TestDoctorAndUsage(t *testing.T) {
	home, tool, backend := fixture(t)
	var out, errw bytes.Buffer
	if code := tool.Doctor(context.Background(), nil, &out, &errw); code != ExitFailed || *backend {
		t.Fatal(code, out.String())
	}
	text := out.String()
	for _, want := range []string{"[fail] Backend", "fix:  Install the backend", "next: System Settings", "not registered in cursor", "demo setup can fix 2"} {
		if !strings.Contains(text, want) {
			t.Fatalf("missing %q in\n%s", want, text)
		}
	}
	if _, err := os.Stat(filepath.Join(home, ".cursor", "mcp.json")); !os.IsNotExist(err) {
		t.Fatal("doctor wrote", err)
	}
	for _, args := range [][]string{{"--dry-run"}, {"cursor"}} {
		if code := tool.Doctor(context.Background(), args, &out, &errw); code != ExitUsage {
			t.Fatal(args, code)
		}
	}
	out.Reset()
	if code := tool.Setup(context.Background(), []string{"--help"}, strings.NewReader(""), &out, &errw); code != ExitOK || !strings.Contains(out.String(), "demo setup [engine | mcp] [CLIENT ...]") {
		t.Fatal(code, out.String())
	}
	if code := tool.Setup(context.Background(), []string{"engine", "cursor"}, strings.NewReader(""), &out, &errw); code != ExitUsage {
		t.Fatal(code)
	}
}

func TestDoctorHelpHasNoScope(t *testing.T) {
	var out bytes.Buffer
	if code := (Tool{Name: "demo"}).Doctor(context.Background(), []string{"-h"}, &out, &out); code != ExitOK ||
		strings.Contains(out.String(), "SCOPE") || !strings.Contains(out.String(), "    demo doctor [--json]\n    --json") {
		t.Fatal(code, out.String())
	}
}

func TestInvokeNamesTheCommand(t *testing.T) {
	_, tool, _ := fixture(t)
	tool.Name, tool.Invoke = "demo-dev", "demo -p dev"
	var out bytes.Buffer
	tool.Doctor(context.Background(), nil, &out, io.Discard)
	if !strings.Contains(out.String(), "Register demo-dev in cursor") || !strings.Contains(out.String(), "demo -p dev setup can fix") {
		t.Fatal(out.String())
	}
	out.Reset()
	tool.Setup(context.Background(), []string{"-h"}, strings.NewReader(""), &out, io.Discard)
	if !strings.Contains(out.String(), "    demo -p dev setup [engine | mcp] [CLIENT ...]") {
		t.Fatal(out.String())
	}
}
