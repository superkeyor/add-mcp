// Package update moves a tool's executable to its newest GitHub release: it reads the
// latest release, picks this platform's asset (NAME-<os>-<arch>, .exe on Windows),
// checks its SHA-256 against the asset's GitHub digest or the release's SHA256SUMS,
// and replaces the running executable.
package update

import (
	"bufio"
	"bytes"
	"context"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"os"
	"path/filepath"
	"runtime"
	"strconv"
	"strings"
)

// MaxSize caps a downloaded executable.
const MaxSize = 256 << 20

// Source is where a tool's releases are: "owner/repo" on GitHub. Token, if set, is sent
// for a private repository.
type Source struct {
	Repo  string
	Token string
	API   string // API base URL; empty means MCPKIT_RELEASE_API or https://api.github.com
}

// Asset is one file of a release.
type Asset struct {
	Name   string `json:"name"`
	URL    string `json:"url"` // the API URL, which serves the bytes with Accept: application/octet-stream
	Digest string `json:"digest"`
	Size   int64  `json:"size"`
}

// Release is a GitHub release.
type Release struct {
	Tag    string  `json:"tag_name"`
	Page   string  `json:"html_url"`
	Assets []Asset `json:"assets"`
}

// Version is the release's version: its tag without the leading v.
func (r Release) Version() string { return strings.TrimPrefix(r.Tag, "v") }

// AssetName is the release file of name for this platform, as mcpkit's build profiles name it.
func AssetName(name string) string {
	n := fmt.Sprintf("%s-%s-%s", name, runtime.GOOS, runtime.GOARCH)
	if runtime.GOOS == "windows" {
		n += ".exe"
	}
	return n
}

// TokenFromEnv is GH_TOKEN, else GITHUB_TOKEN.
func TokenFromEnv() string {
	if t := os.Getenv("GH_TOKEN"); t != "" {
		return t
	}
	return os.Getenv("GITHUB_TOKEN")
}

func (s Source) api() string {
	if s.API != "" {
		return strings.TrimSuffix(s.API, "/")
	}
	if a := os.Getenv("MCPKIT_RELEASE_API"); a != "" {
		return strings.TrimSuffix(a, "/")
	}
	return "https://api.github.com"
}

func (s Source) get(ctx context.Context, url, accept string, limit int64) ([]byte, error) {
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, url, nil)
	if err != nil {
		return nil, err
	}
	req.Header.Set("Accept", accept)
	req.Header.Set("X-GitHub-Api-Version", "2022-11-28")
	if s.Token != "" {
		// Go drops it on a redirect to another host, such as the asset's storage.
		req.Header.Set("Authorization", "Bearer "+s.Token)
	}
	resp, err := http.DefaultClient.Do(req)
	if err != nil {
		return nil, err
	}
	defer resp.Body.Close()
	if resp.StatusCode == http.StatusNotFound && s.Token == "" {
		return nil, fmt.Errorf("%s: not found (a private repository needs GH_TOKEN)", url)
	}
	if resp.StatusCode != http.StatusOK {
		return nil, fmt.Errorf("%s: %s", url, resp.Status)
	}
	b, err := io.ReadAll(io.LimitReader(resp.Body, limit+1))
	if err == nil && int64(len(b)) > limit {
		err = fmt.Errorf("%s: larger than %d bytes", url, limit)
	}
	return b, err
}

// Latest is the newest release of the source.
func (s Source) Latest(ctx context.Context) (Release, error) {
	var r Release
	b, err := s.get(ctx, fmt.Sprintf("%s/repos/%s/releases/latest", s.api(), s.Repo), "application/vnd.github+json", 4<<20)
	if err != nil {
		return r, err
	}
	if err := json.Unmarshal(b, &r); err != nil {
		return r, fmt.Errorf("release of %s: %v", s.Repo, err)
	}
	if r.Tag == "" {
		return r, fmt.Errorf("release of %s has no tag", s.Repo)
	}
	return r, nil
}

// Newer reports whether version a is newer than b (numeric dotted versions, an
// optional leading v; anything after - or + is ignored). A version that does not
// parse, such as "dev", is older than every release.
func Newer(a, b string) bool {
	pa, oka := parse(a)
	pb, okb := parse(b)
	switch {
	case !oka:
		return false
	case !okb:
		return true
	}
	for i := 0; i < max(len(pa), len(pb)); i++ {
		var x, y int
		if i < len(pa) {
			x = pa[i]
		}
		if i < len(pb) {
			y = pb[i]
		}
		if x != y {
			return x > y
		}
	}
	return false
}

func parse(v string) ([]int, bool) {
	v = strings.TrimPrefix(v, "v")
	if i := strings.IndexAny(v, "-+"); i >= 0 {
		v = v[:i]
	}
	var parts []int
	for _, p := range strings.Split(v, ".") {
		n, err := strconv.Atoi(p)
		if err != nil || n < 0 {
			return nil, false
		}
		parts = append(parts, n)
	}
	return parts, len(parts) > 0
}

// Asset is the release's file named name, or an error that names the platform.
func (r Release) Asset(name string) (Asset, error) {
	for _, a := range r.Assets {
		if a.Name == name {
			return a, nil
		}
	}
	return Asset{}, fmt.Errorf("release %s has no %s for %s/%s", r.Tag, name, runtime.GOOS, runtime.GOARCH)
}

// Download fetches the asset and checks it against its GitHub digest, else the
// release's SHA256SUMS; one of the two must be there.
func (s Source) Download(ctx context.Context, r Release, a Asset) ([]byte, error) {
	want := ""
	if d, ok := strings.CutPrefix(a.Digest, "sha256:"); ok {
		want = d
	} else if sums, err := r.Asset("SHA256SUMS"); err == nil {
		b, err := s.get(ctx, sums.URL, "application/octet-stream", 1<<20)
		if err != nil {
			return nil, err
		}
		want = sumOf(b, a.Name)
	}
	if want == "" {
		return nil, fmt.Errorf("release %s has no checksum for %s", r.Tag, a.Name)
	}
	b, err := s.get(ctx, a.URL, "application/octet-stream", MaxSize)
	if err != nil {
		return nil, err
	}
	got := sha256.Sum256(b)
	if hex.EncodeToString(got[:]) != strings.ToLower(want) {
		return nil, fmt.Errorf("checksum mismatch for %s: got %x, want %s", a.Name, got, want)
	}
	return b, nil
}

// sumOf finds name in a SHA256SUMS file ("HASH  NAME" or "HASH *NAME" lines).
func sumOf(sums []byte, name string) string {
	sc := bufio.NewScanner(bytes.NewReader(sums))
	for sc.Scan() {
		f := strings.Fields(sc.Text())
		if len(f) == 2 && strings.TrimPrefix(f[1], "*") == name {
			return f[0]
		}
	}
	return ""
}

// Executable is the running executable, symlinks resolved.
func Executable() (string, error) {
	exe, err := os.Executable()
	if err != nil {
		return "", err
	}
	return filepath.EvalSymlinks(exe)
}

// Replace puts data in place of the executable exe: it writes a file beside it and
// renames it over exe, which is safe while exe runs. Windows cannot replace a running
// executable, so there exe is first renamed to exe.old (removed by the next Replace).
func Replace(exe string, data []byte) error {
	dir := filepath.Dir(exe)
	tmp, err := os.CreateTemp(dir, "."+filepath.Base(exe)+".update-*")
	if err != nil {
		return fmt.Errorf("can't write to %s (%v): copy the new version over %s by hand", dir, err, exe)
	}
	defer os.Remove(tmp.Name())
	if _, err := tmp.Write(data); err != nil {
		tmp.Close()
		return err
	}
	if err := tmp.Close(); err != nil {
		return err
	}
	if err := os.Chmod(tmp.Name(), 0o755); err != nil {
		return err
	}
	if runtime.GOOS == "windows" {
		old := exe + ".old"
		os.Remove(old)
		if err := os.Rename(exe, old); err != nil && !errors.Is(err, os.ErrNotExist) {
			return err
		}
	}
	return os.Rename(tmp.Name(), exe)
}
