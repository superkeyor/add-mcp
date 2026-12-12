package update

import (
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
)

// fake serves one release of "o/r" whose assets are files; digest says how each is checked.
func fake(t *testing.T, tag string, files map[string][]byte, digest bool, token string) *httptest.Server {
	t.Helper()
	var srv *httptest.Server
	srv = httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if token != "" && r.Header.Get("Authorization") != "Bearer "+token {
			http.NotFound(w, r)
			return
		}
		if r.URL.Path == "/repos/o/r/releases/latest" {
			rel := Release{Tag: tag, Page: srv.URL + "/o/r/releases/" + tag}
			for name, b := range files {
				a := Asset{Name: name, URL: srv.URL + "/assets/" + name, Size: int64(len(b))}
				if digest {
					a.Digest = fmt.Sprintf("sha256:%x", sha256.Sum256(b))
				}
				rel.Assets = append(rel.Assets, a)
			}
			json.NewEncoder(w).Encode(rel)
			return
		}
		if name, ok := strings.CutPrefix(r.URL.Path, "/assets/"); ok && files[name] != nil {
			if r.Header.Get("Accept") != "application/octet-stream" {
				http.Error(w, "accept", http.StatusBadRequest)
				return
			}
			w.Write(files[name])
			return
		}
		http.NotFound(w, r)
	}))
	t.Cleanup(srv.Close)
	return srv
}

func TestNewer(t *testing.T) {
	for _, c := range []struct {
		a, b string
		want bool
	}{
		{"1.2.0", "1.1.9", true}, {"v1.10.0", "1.9.0", true}, {"1.2", "1.2.0", false}, {"1.2.1", "1.2.1", false},
		{"1.2.0", "1.3.0", false}, {"1.0.0", "dev", true}, {"dev", "1.0.0", false}, {"2.0.0-rc1", "1.9.9", true},
	} {
		if got := Newer(c.a, c.b); got != c.want {
			t.Errorf("Newer(%q, %q) = %v", c.a, c.b, got)
		}
	}
}

func TestDownloadChecksums(t *testing.T) {
	name := AssetName("demo")
	bin := []byte("new build")
	ctx := context.Background()
	// The asset's digest.
	src := Source{Repo: "o/r", API: fake(t, "v2.0.0", map[string][]byte{name: bin}, true, "").URL}
	rel, err := src.Latest(ctx)
	if err != nil || rel.Version() != "2.0.0" {
		t.Fatal(rel, err)
	}
	a, err := rel.Asset(name)
	if err != nil {
		t.Fatal(err)
	}
	if got, err := src.Download(ctx, rel, a); err != nil || string(got) != "new build" {
		t.Fatal(string(got), err)
	}
	if _, err := rel.Asset("other"); err == nil || !strings.Contains(err.Error(), runtime.GOOS) {
		t.Fatal(err)
	}
	// SHA256SUMS when there is no digest; a wrong sum is refused; no checksum at all too.
	sums := []byte(fmt.Sprintf("%x  %s\n", sha256.Sum256(bin), name))
	src.API = fake(t, "v2.0.0", map[string][]byte{name: bin, "SHA256SUMS": sums}, false, "").URL
	rel, _ = src.Latest(ctx)
	a, _ = rel.Asset(name)
	if got, err := src.Download(ctx, rel, a); err != nil || string(got) != "new build" {
		t.Fatal(string(got), err)
	}
	src.API = fake(t, "v2.0.0", map[string][]byte{name: bin, "SHA256SUMS": []byte(strings.Repeat("0", 64) + "  " + name)}, false, "").URL
	rel, _ = src.Latest(ctx)
	a, _ = rel.Asset(name)
	if _, err := src.Download(ctx, rel, a); err == nil || !strings.Contains(err.Error(), "checksum mismatch") {
		t.Fatal(err)
	}
	src.API = fake(t, "v2.0.0", map[string][]byte{name: bin}, false, "").URL
	rel, _ = src.Latest(ctx)
	a, _ = rel.Asset(name)
	if _, err := src.Download(ctx, rel, a); err == nil || !strings.Contains(err.Error(), "no checksum") {
		t.Fatal(err)
	}
}

func TestPrivateNeedsToken(t *testing.T) {
	api := fake(t, "v2.0.0", map[string][]byte{AssetName("demo"): []byte("x")}, true, "secret").URL
	if _, err := (Source{Repo: "o/r", API: api}).Latest(context.Background()); err == nil || !strings.Contains(err.Error(), "GH_TOKEN") {
		t.Fatal(err)
	}
	if _, err := (Source{Repo: "o/r", API: api, Token: "secret"}).Latest(context.Background()); err != nil {
		t.Fatal(err)
	}
}

func TestReplace(t *testing.T) {
	dir := t.TempDir()
	exe := filepath.Join(dir, "demo")
	if err := os.WriteFile(exe, []byte("old"), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := Replace(exe, []byte("new")); err != nil {
		t.Fatal(err)
	}
	if b, _ := os.ReadFile(exe); string(b) != "new" {
		t.Fatal(string(b))
	}
	entries, _ := os.ReadDir(dir)
	if runtime.GOOS != "windows" && len(entries) != 1 {
		t.Fatal("left files behind", entries)
	}
	if info, _ := os.Stat(exe); runtime.GOOS != "windows" && info.Mode().Perm() != 0o755 {
		t.Fatal(info.Mode())
	}
	if runtime.GOOS != "windows" {
		os.Chmod(dir, 0o500)
		defer os.Chmod(dir, 0o700)
		if err := Replace(exe, []byte("x")); err == nil || !strings.Contains(err.Error(), "by hand") {
			t.Fatal(err)
		}
	}
}
