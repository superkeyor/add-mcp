package register

import (
	"bytes"
	"context"
	"crypto/sha256"
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"os"
	"path/filepath"
	"runtime"
	"strings"
	"testing"
)

type transport func(*http.Request) (*http.Response, error)

func (f transport) RoundTrip(r *http.Request) (*http.Response, error) { return f(r) }
func fixture(t *testing.T) (string, []byte) {
	t.Helper()
	home := t.TempDir()
	for _, k := range []string{"HOME", "USERPROFILE", "LOCALAPPDATA", "APPDATA", "XDG_CACHE_HOME", "XDG_CONFIG_HOME"} {
		t.Setenv(k, home)
	}
	for _, k := range []string{"CODEX_HOME", "HERMES_HOME", "KIMI_CODE_HOME", "GROK_HOME"} {
		t.Setenv(k, "")
	}
	b, e := os.ReadFile("../clients.json")
	if e != nil {
		t.Fatal(e)
	}
	return home, b
}
func TestPreserve(t *testing.T) {
	for _, tc := range []struct{ format, key, raw string }{
		{"json", "servers", "{\n // keep this\n \"servers\": {\"other\": {},},\n}"},
		{"toml", "mcp_servers", "# keep this\n[mcp_servers.other]\ncommand='x'\n"},
		{"yaml-1.1", "mcp_servers", "# keep this\nmcp_servers:\n  other:\n    command: x\n"},
	} {
		t.Run(tc.format, func(t *testing.T) {
			s := server{"peek", "/Program Files/a b", []string{"mcp"}}
			c := client{Format: tc.format, Key: tc.key}
			path := filepath.Join(t.TempDir(), "fixture")
			if e := os.WriteFile(path, []byte(tc.raw), 0600); e != nil {
				t.Fatal(e)
			}
			for _, want := range []string{"added", "configured"} {
				got, e := install(path, c, s, false)
				if e != nil || got != want {
					t.Fatalf("%s: %s %v", want, got, e)
				}
			}
			b, _ := os.ReadFile(path)
			if !bytes.Contains(b, []byte("keep this")) || !bytes.Contains(b, []byte("other")) {
				t.Fatal(string(b))
			}
			s.Command = "new"
			got, e := install(path, c, s, false)
			if e != nil || got != "different launch command" {
				t.Fatal(got, e)
			}
			after, _ := os.ReadFile(path)
			if state, err := install(path, c, s, true); err != nil || state != "added" {
				t.Fatal("confirmed update", state, err)
			}
			if !bytes.Equal(b, after) {
				t.Fatal("changed conflict")
			}
		})
	}
}
func TestOfflineAndRefresh(t *testing.T) {
	home, b := fixture(t)
	old := http.DefaultClient
	defer func() { http.DefaultClient = old }()
	http.DefaultClient = &http.Client{Transport: transport(func(*http.Request) (*http.Response, error) { t.Fatal("unexpected request"); return nil, nil })}
	var out bytes.Buffer
	run := func(args ...string) error {
		return Run(context.Background(), "peek", "example", []string{"mcp"}, args, b, strings.NewReader("all\n"), &out, &out)
	}
	if e := run("cursor", "--offline"); e != nil {
		t.Fatal(e)
	}
	if _, e := os.Stat(filepath.Join(home, ".cursor", "mcp.json")); e != nil {
		t.Fatal(e)
	}
	cat, _ := checkCatalog(b)
	c := cat.Platforms[runtime.GOOS]["cursor"]
	c.Path = ".example/config.json"
	cat.Platforms[runtime.GOOS]["future"] = c
	updated, _ := json.Marshal(cat)
	sum := fmt.Sprintf("%x", sha256.Sum256(updated))
	http.DefaultClient.Transport = transport(func(r *http.Request) (*http.Response, error) {
		data := updated
		if strings.HasSuffix(r.URL.Path, "latest.json") {
			data = []byte(`{"sha256":"` + sum + `"}`)
		}
		return &http.Response{StatusCode: 200, Body: io.NopCloser(bytes.NewReader(data))}, nil
	})
	if e := run("future"); e != nil {
		t.Fatal(e)
	}
	http.DefaultClient.Transport = transport(func(*http.Request) (*http.Response, error) { return nil, fmt.Errorf("offline") })
	if e := run("future"); e != nil || !strings.Contains(out.String(), "Using the offline list.") {
		t.Fatal(e, out.String())
	}
}
func TestOneWritePerDestination(t *testing.T) {
	home, b := fixture(t)
	cat, _ := checkCatalog(b)
	m := cat.Platforms[runtime.GOOS]
	m["another-cursor"] = m["cursor"]
	b, _ = json.Marshal(cat)
	os.Mkdir(filepath.Join(home, ".cursor"), 0700)
	var out bytes.Buffer
	if e := Run(context.Background(), "peek", "example", []string{"mcp"}, []string{"--offline", "cursor", "another-cursor"}, b, strings.NewReader(""), &out, &out); e != nil || strings.Count(out.String(), ": added") != 1 {
		t.Fatal(e, out.String())
	}
}

func TestRegistrationStateExplainsDifference(t *testing.T) {
	binary, err := os.Executable()
	if err != nil {
		t.Fatal(err)
	}
	t.Setenv("PATH", filepath.Dir(binary))
	desired := map[string]any{"command": binary, "args": []string{"mcp"}}
	current := map[string]any{"command": filepath.Base(binary), "args": []any{"mcp"}}
	if got := registrationState(current, desired); got != "configured" {
		t.Fatal(got)
	}
	current["args"] = []any{"other"}
	if got := registrationState(current, desired); got != "different launch arguments" {
		t.Fatal(got)
	}
	current["command"] = "different-binary"
	if got := registrationState(current, desired); got != "different launch command" {
		t.Fatal(got)
	}
}
