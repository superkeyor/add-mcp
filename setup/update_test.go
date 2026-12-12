package setup

import (
	"bytes"
	"context"
	"crypto/sha256"
	"encoding/json"
	"fmt"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"runtime"
	"strings"
	"testing"

	"github.com/superkeyor/mcpkit/update"
)

// release serves "o/r" at tag with this platform's demo asset.
func release(t *testing.T, tag string, bin []byte) {
	t.Helper()
	var srv *httptest.Server
	srv = httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		switch r.URL.Path {
		case "/repos/o/r/releases/latest":
			name := update.AssetName("demo")
			json.NewEncoder(w).Encode(update.Release{Tag: tag, Page: "https://example.test/" + tag, Assets: []update.Asset{
				{Name: name, URL: srv.URL + "/asset", Digest: fmt.Sprintf("sha256:%x", sha256.Sum256(bin))}}})
		case "/asset":
			w.Write(bin)
		default:
			http.NotFound(w, r)
		}
	}))
	t.Cleanup(srv.Close)
	t.Setenv("MCPKIT_RELEASE_API", srv.URL)
	t.Setenv("GH_TOKEN", "")
	t.Setenv("GITHUB_TOKEN", "")
}

func runUpdate(tool Tool, in string, args ...string) (int, string, string) {
	var out, errw bytes.Buffer
	code := tool.Update(context.Background(), args, strings.NewReader(in), &out, &errw)
	return code, out.String(), errw.String()
}

func TestUpdateLocalBuildAndChecks(t *testing.T) {
	tool := Tool{Name: "demo", Version: "1.0.0"}
	if code, out, _ := runUpdate(tool, ""); code != ExitOK || !strings.Contains(out, "local build with no published releases") {
		t.Fatal(code, out)
	}
	release(t, "v1.0.0", []byte("same"))
	tool.Release = "o/r"
	if code, out, _ := runUpdate(tool, "", "--dry-run"); code != ExitOK || !strings.Contains(out, "up to date") {
		t.Fatal(code, out)
	}
	release(t, "v1.1.0", []byte("newer"))
	code, out, _ := runUpdate(tool, "", "--dry-run", "--json")
	var rep UpdateReport
	json.Unmarshal([]byte(out), &rep)
	if code != ExitRemaining || rep.Latest != "1.1.0" || rep.Updated || rep.Exit != ExitRemaining {
		t.Fatal(code, out)
	}
	// End of input declines.
	if code, out, _ := runUpdate(tool, ""); code != ExitOK || !strings.Contains(out, "kept") {
		t.Fatal(code, out)
	}
	if code, _, errw := runUpdate(tool, "", "--bogus"); code != ExitUsage || !strings.Contains(errw, "unknown argument") {
		t.Fatal(code, errw)
	}
}

func TestUpdateReplacesAndRunsSetup(t *testing.T) {
	if runtime.GOOS == "windows" {
		t.Skip("the fake executable is a shell script")
	}
	dir := t.TempDir()
	exe := filepath.Join(dir, "demo")
	log := filepath.Join(dir, "ran")
	if err := os.WriteFile(exe, []byte("#!/bin/sh\necho old\n"), 0o755); err != nil {
		t.Fatal(err)
	}
	old := executable
	executable = func() (string, error) { return exe, nil }
	t.Cleanup(func() { executable = old })
	release(t, "v2.0.0", []byte("#!/bin/sh\necho \"$@\" > "+log+"\nexit 3\n"))
	tool := Tool{Name: "demo", Invoke: "demo -p dev", Version: "1.0.0", Release: "o/r"}
	code, out, errw := runUpdate(tool, "", "-y")
	if code != ExitRemaining || !strings.Contains(out, "still needs you") || !strings.Contains(errw, "Updated demo to 2.0.0") {
		t.Fatal(code, out, errw)
	}
	if b, _ := os.ReadFile(log); string(b) != "-p dev setup engine --yes\n" {
		t.Fatalf("new build ran with %q", b)
	}
}
