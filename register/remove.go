package register

import (
	"bufio"
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"path/filepath"
	"runtime"
	"strconv"
	"strings"

	"github.com/pelletier/go-toml/v2"
	"github.com/tailscale/hujson"
	"gopkg.in/yaml.v3"
)

const removeUsage = `Remove this MCP server from your apps.

Usage:
    TOOL uninstall mcp [CLIENT ...] [--all] [--dry-run] [--offline]
    --all       remove it from every app where it is registered
    --dry-run   show what would be removed, without writing
    --offline   use a cached or bundled list of apps (no network)
    -h, --help  show this help

Notes:
    1. With no CLIENT, choose from the apps where TOOL is registered.
    2. Only the TOOL entry is removed; other servers, settings and comments in the file stay.
    3. An app where TOOL is not registered is reported and left alone, so a second run changes nothing.
    4. The entry is removed by name, also when it launches a different TOOL build.

Example:
    TOOL uninstall mcp cursor codex
`

// Remove handles the MCP part of "uninstall": [CLIENT ...] [--all] [--dry-run] [--offline].
func Remove(ctx context.Context, name string, args []string, bundle []byte, in io.Reader, out, notice io.Writer) error {
	if !idPattern.MatchString(name) {
		return errors.New("invalid server name")
	}
	var offline, all, dryRun bool
	var names []string
	for _, a := range args {
		switch a {
		case "-h", "--help", "help":
			fmt.Fprint(out, strings.ReplaceAll(removeUsage, "TOOL", name))
			return nil
		case "--offline":
			offline = true
		case "--all":
			all = true
		case "--dry-run":
			dryRun = true
		default:
			if strings.HasPrefix(a, "-") {
				return fmt.Errorf("unknown option %q; use --help", a)
			}
			names = append(names, a)
		}
	}
	if all && len(names) > 0 {
		return errors.New("choose --all or explicit clients")
	}
	found, err := discover(ctx, bundle, offline, notice)
	if err != nil {
		return err
	}
	// Registered entries count wherever the config exists, detected or not.
	var registered []string
	for _, id := range sortedKeys(found.targets) {
		t := found.targets[id]
		if supported(t.c) && registeredIn(t, name) {
			registered = append(registered, id)
		}
	}
	guided := !all && len(names) == 0
	if guided {
		fmt.Fprintf(out, "Apps where %s is registered\n", name)
		if len(registered) == 0 {
			fmt.Fprintln(out, "  None.")
			return nil
		}
		for i, id := range registered {
			fmt.Fprintf(out, "  %d. %s\n     %s\n", i+1, id, found.targets[id].path)
		}
		fmt.Fprint(out, "\nChoose numbers, all, or Enter to skip: ")
		line, err := bufio.NewReader(in).ReadString('\n')
		if err != nil && err != io.EOF {
			return err
		}
		line = strings.TrimSpace(line)
		switch line {
		case "":
			return nil
		case "all":
			names = registered
		default:
			for _, word := range strings.Fields(strings.ReplaceAll(line, ",", " ")) {
				i, err := strconv.Atoi(word)
				if err != nil || i < 1 || i > len(registered) {
					return fmt.Errorf("unknown selection %q", word)
				}
				names = append(names, registered[i-1])
			}
		}
	}
	if all {
		names = registered
		if len(names) == 0 {
			fmt.Fprintf(out, "%s is not registered in any supported app.\n", name)
			return nil
		}
	}
	var errs []error
	seen := map[string]bool{}
	for _, id := range names {
		t, ok := found.targets[id]
		if !ok {
			errs = append(errs, fmt.Errorf("unknown client %q; see %s setup mcp --list", id, name))
			continue
		}
		if !supported(t.c) {
			errs = append(errs, fmt.Errorf("%s: manual setup; remove the %s entry by hand", id, name))
			continue
		}
		key := t.path
		if resolved, err := filepath.EvalSymlinks(key); err == nil {
			key = resolved
		}
		if runtime.GOOS == "windows" {
			key = strings.ToLower(key)
		}
		if seen[key] {
			continue
		}
		seen[key] = true
		if dryRun {
			state := "absent"
			if registeredIn(t, name) {
				state = "would be removed"
			}
			fmt.Fprintf(out, "%s: %s (%s)\n", id, statusText(state), t.path)
			continue
		}
		state, err := uninstall(t.path, t.c, name)
		if err != nil {
			errs = append(errs, fmt.Errorf("%s: %w", id, err))
			continue
		}
		fmt.Fprintf(out, "%s: %s (%s)\n", id, statusText(state), t.path)
	}
	return errors.Join(errs...)
}

func registeredIn(t target, name string) bool {
	b, _, err := readConfig(t.path)
	if err != nil {
		return false
	}
	ed, err := unplan(b, t.c, name)
	return err == nil && ed.status == "ready"
}

func uninstall(path string, c client, name string) (string, error) {
	return rewrite(path, false, func(raw []byte) (edit, error) {
		return unplan(raw, c, name)
	}, func(saved []byte) bool {
		check, err := unplan(saved, c, name)
		return err == nil && check.status == "absent"
	}, "removed")
}

// unplan returns status "absent" when there is no entry named name, else "ready" with the new file.
func unplan(raw []byte, c client, name string) (edit, error) {
	if len(bytes.TrimSpace(raw)) == 0 {
		return edit{status: "absent"}, nil
	}
	switch c.Format {
	case "json":
		return jsonRemove(raw, c, name)
	case "toml":
		return tomlRemove(raw, c, name)
	case "yaml-1.1":
		return yamlRemove(raw, c, name)
	}
	return edit{}, errors.New("unsupported config format")
}

func jsonRemove(raw []byte, c client, name string) (edit, error) {
	v, err := hujson.Parse(bytes.Clone(raw))
	if err != nil {
		return edit{}, err
	}
	standalone := v.Clone()
	standalone.Standardize()
	var root map[string]any
	if err = json.Unmarshal(standalone.Pack(), &root); err != nil || root == nil {
		return edit{}, errors.New("expected a JSON object")
	}
	group, ok := root[c.Key].(map[string]any)
	if root[c.Key] != nil && !ok {
		return edit{}, errors.New("server list is not an object")
	}
	var ops []any
	if _, has := group[name]; has {
		ops = append(ops, map[string]any{"op": "remove", "path": "/" + c.Key + "/" + name})
	}
	// OpenCode may also keep the entry in its native nested map.
	if inner, ok := group["servers"].(map[string]any); ok && c.Resolver == "opencode" {
		if _, has := inner[name]; has {
			ops = append(ops, map[string]any{"op": "remove", "path": "/" + c.Key + "/servers/" + name})
		}
	}
	if len(ops) == 0 {
		return edit{status: "absent"}, nil
	}
	patch, _ := json.Marshal(ops)
	if err = v.Patch(patch); err != nil {
		return edit{}, err
	}
	v.Format()
	return edit{"ready", v.Pack()}, nil
}

// tomlRemove drops the [key.name] table and its subtables line by line, so comments
// elsewhere stay, then checks that the result parses to the old file minus the entry.
func tomlRemove(raw []byte, c client, name string) (edit, error) {
	var root map[string]any
	if err := toml.Unmarshal(raw, &root); err != nil {
		return edit{}, err
	}
	group, ok := root[c.Key].(map[string]any)
	if root[c.Key] != nil && !ok {
		return edit{}, errors.New("server list is not a table")
	}
	if _, has := group[name]; !has {
		return edit{status: "absent"}, nil
	}
	table := c.Key + "." + name
	var kept []string
	skip, dropped := false, false
	for _, line := range strings.Split(string(raw), "\n") {
		if trimmed := strings.TrimSpace(line); strings.HasPrefix(trimmed, "[") {
			header, _, _ := strings.Cut(trimmed, "#")
			header = strings.ReplaceAll(strings.Trim(strings.TrimSpace(header), "[]"), " ", "")
			skip = header == table || strings.HasPrefix(header, table+".")
			dropped = dropped || skip
		}
		if !skip {
			kept = append(kept, line)
		}
	}
	if skip { // the entry was last: keep one final newline
		for len(kept) > 0 && strings.TrimSpace(kept[len(kept)-1]) == "" {
			kept = kept[:len(kept)-1]
		}
		kept = append(kept, "")
	}
	delete(group, name)
	candidate := []byte(strings.Join(kept, "\n"))
	var actual map[string]any
	if err := toml.Unmarshal(candidate, &actual); err == nil {
		if _, kept := actual[c.Key]; !kept && len(group) == 0 {
			delete(root, c.Key)
		}
		if dropped && equal(actual, root) {
			return edit{"ready", candidate}, nil
		}
	}
	return edit{}, errors.New("existing TOML layout needs manual removal")
}

func yamlRemove(raw []byte, c client, name string) (edit, error) {
	var doc yaml.Node
	d := yaml.NewDecoder(bytes.NewReader(raw))
	if err := d.Decode(&doc); err != nil {
		return edit{}, err
	}
	var more yaml.Node
	if err := d.Decode(&more); err != io.EOF {
		return edit{}, errors.New("expected one YAML document")
	}
	if len(doc.Content) == 0 {
		return edit{status: "absent"}, nil
	}
	g, err := yamlField(doc.Content[0], c.Key)
	if err != nil || g == nil {
		return edit{status: "absent"}, err
	}
	if g.Kind != yaml.MappingNode {
		return edit{}, errors.New("server list is not a mapping")
	}
	for i := 0; i < len(g.Content); i += 2 {
		if g.Content[i].Value == name {
			g.Content = append(g.Content[:i], g.Content[i+2:]...)
			out, err := yaml.Marshal(&doc)
			return edit{"ready", out}, err
		}
	}
	return edit{status: "absent"}, nil
}
