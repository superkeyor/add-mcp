// Package register installs a single local stdio server in detected user-level clients.
package register

import (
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
	"regexp"
	"runtime"
	"sort"
	"strings"
	"time"
)

const source = "https://raw.githubusercontent.com/superkeyor/add-mcp/main/"
const limit = 2 << 20

type client struct {
	Label, Path, Key, Format, Shape, Review, Override, Resolver string
	Bins, MacApps, Extensions, Dirs                             []string
}
type catalog struct {
	Schema    int
	Upstream  string
	Platforms map[string]map[string]client
}

var idPattern = regexp.MustCompile(`^[a-z][a-z0-9-]{0,63}$`)
var profilePattern = regexp.MustCompile(`^[a-z0-9][a-z0-9_-]{0,63}$`)

func checkCatalog(data []byte) (catalog, error) {
	var c catalog
	if len(data) > limit || json.Unmarshal(data, &c) != nil || c.Schema != 1 || c.Upstream == "" {
		return c, errors.New("invalid client catalog")
	}
	for _, platform := range []string{"darwin", "linux", "windows"} {
		entries := c.Platforms[platform]
		if len(entries) == 0 {
			return c, fmt.Errorf("missing %s catalog", platform)
		}
		for id, v := range entries {
			if !idPattern.MatchString(id) || strings.ContainsAny(v.Label, "\r\n\x1b") || v.Label == "" {
				return c, errors.New("invalid client name")
			}
			if v.Review != "" {
				continue
			}
			if !filepath.IsLocal(filepath.FromSlash(v.Path)) || strings.ContainsAny(v.Path, "\\:\x00") || filepath.ToSlash(filepath.Clean(v.Path)) != v.Path {
				return c, fmt.Errorf("invalid destination for %s", id)
			}
			// Future schema features stay manual until a consumer supports them.
		}
	}
	return c, nil
}
func supported(v client) bool {
	ext := filepath.Ext(v.Path)
	formatOK := v.Format == "json" && (ext == ".json" || ext == ".jsonc") || v.Format == "toml" && ext == ".toml" || v.Format == "yaml-1.1" && ext == ".yaml"
	return v.Review == "" && formatOK && (v.Key == "mcpServers" || v.Key == "servers" || v.Key == "mcp_servers" || v.Key == "mcp") && (v.Shape == "standard" || v.Shape == "kimi" || v.Shape == "opencode" || v.Shape == "copilot") && (v.Resolver == "" || v.Resolver == "hermes" || v.Resolver == "opencode")
}
func fetch(ctx context.Context, url string) ([]byte, error) {
	req, err := http.NewRequestWithContext(ctx, "GET", url, nil)
	if err != nil {
		return nil, err
	}
	resp, err := http.DefaultClient.Do(req)
	if err != nil {
		return nil, err
	}
	defer resp.Body.Close()
	if resp.StatusCode != 200 {
		return nil, fmt.Errorf("HTTP %d", resp.StatusCode)
	}
	b, err := io.ReadAll(io.LimitReader(resp.Body, limit+1))
	if len(b) > limit {
		return nil, errors.New("catalog too large")
	}
	return b, err
}
func latest(ctx context.Context) ([]byte, error) {
	b, err := fetch(ctx, source+"latest.json")
	if err != nil {
		return nil, err
	}
	var manifest struct{ SHA256 string }
	if err = json.Unmarshal(b, &manifest); err != nil {
		return nil, err
	}
	hash, err := hex.DecodeString(manifest.SHA256)
	if err != nil || len(hash) != sha256.Size {
		return nil, errors.New("invalid snapshot checksum")
	}
	b, err = fetch(ctx, source+"snapshots/"+manifest.SHA256+".json")
	if err != nil {
		return nil, err
	}
	if fmt.Sprintf("%x", sha256.Sum256(b)) != manifest.SHA256 {
		return nil, errors.New("snapshot checksum mismatch")
	}
	_, err = checkCatalog(b)
	return b, err
}
func load(ctx context.Context, bundle []byte, offline bool, notice io.Writer) (catalog, error) {
	dir, cacheErr := os.UserCacheDir()
	cache := filepath.Join(dir, "add-mcp", "clients-v1.json")
	if !offline {
		fmt.Fprintln(notice, "Checking GitHub for an updated list of supported apps…")
		ctx, cancel := context.WithTimeout(ctx, 5*time.Second)
		defer cancel()
		if b, e := latest(ctx); e == nil {
			if cacheErr == nil {
				_ = atomicFile(cache, b, 0600)
			}
			return checkCatalog(b)
		}
		fmt.Fprintln(notice, "Using the offline list.")
	}
	if cacheErr == nil {
		if b, e := os.ReadFile(cache); e == nil {
			if c, e := checkCatalog(b); e == nil {
				return c, nil
			}
		}
	}
	return checkCatalog(bundle)
}
func atomicFile(path string, b []byte, mode os.FileMode) error {
	dir := filepath.Dir(path)
	if err := os.MkdirAll(dir, 0700); err != nil {
		return err
	}
	f, err := os.CreateTemp(dir, ".mcp-*.tmp")
	if err != nil {
		return err
	}
	defer os.Remove(f.Name())
	if err = f.Chmod(mode.Perm()); err == nil {
		_, err = f.Write(b)
	}
	if err == nil {
		err = f.Sync()
	}
	closeErr := f.Close()
	if err != nil {
		return err
	}
	if closeErr != nil {
		return closeErr
	}
	return os.Rename(f.Name(), path)
}
func destination(home string, c client) (string, error) {
	p := filepath.Join(home, filepath.FromSlash(c.Path))
	if runtime.GOOS == "linux" && (strings.HasPrefix(c.Path, ".config/Code/") || strings.HasPrefix(c.Path, ".config/Claude/")) && filepath.IsAbs(os.Getenv("XDG_CONFIG_HOME")) {
		p = filepath.Join(os.Getenv("XDG_CONFIG_HOME"), filepath.FromSlash(strings.TrimPrefix(c.Path, ".config/")))
	}
	if runtime.GOOS == "windows" {
		for prefix, env := range map[string]string{"AppData/Roaming/": "APPDATA", "AppData/Local/": "LOCALAPPDATA"} {
			if strings.HasPrefix(c.Path, prefix) && filepath.IsAbs(os.Getenv(env)) {
				p = filepath.Join(os.Getenv(env), filepath.FromSlash(strings.TrimPrefix(c.Path, prefix)))
			}
		}
	}
	if c.Override != "" {
		switch c.Override {
		case "CODEX_HOME", "GROK_HOME", "HERMES_HOME", "KIMI_CODE_HOME", "COPILOT_HOME":
		default:
			return "", errors.New("unknown config directory override")
		}
		if root := os.Getenv(c.Override); root != "" {
			root = strings.Replace(root, "~/", home+string(filepath.Separator), 1)
			if !filepath.IsAbs(root) {
				return "", errors.New("config directory override must be absolute")
			}
			p = filepath.Join(root, filepath.Base(p))
		}
	}
	if c.Resolver == "opencode" && !exists(p) && exists(strings.TrimSuffix(p, "c")) {
		p = strings.TrimSuffix(p, "c")
	}
	if c.Resolver == "hermes" && filepath.Base(filepath.Dir(filepath.Dir(p))) != "profiles" {
		b, err := os.ReadFile(filepath.Join(filepath.Dir(p), "active_profile"))
		if err != nil && !os.IsNotExist(err) {
			return "", err
		}
		name := strings.ToLower(strings.TrimSpace(string(b)))
		if name != "" && name != "default" {
			if !profilePattern.MatchString(name) {
				return "", errors.New("invalid active Hermes profile")
			}
			p = filepath.Join(filepath.Dir(p), "profiles", name, filepath.Base(p))
		}
	}
	return p, nil
}
func exists(p string) bool { _, err := os.Stat(p); return err == nil }
func sortedKeys[T any](m map[string]T) []string {
	keys := make([]string, 0, len(m))
	for k := range m {
		keys = append(keys, k)
	}
	sort.Strings(keys)
	return keys
}
