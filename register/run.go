package register

import (
	"bufio"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"github.com/tailscale/hujson"
	"io"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"strconv"
	"strings"
)

const usage = `Set up this MCP server in your apps.

Usage:
    TOOL setup mcp [CLIENT ...] [--offline]
    TOOL setup mcp --all [--offline]
    TOOL setup mcp --list [--offline]
    TOOL setup mcp [CLIENT] --print [--offline]
    -h, --help  show this help

Notes:
    1. With no targets, choose detected apps interactively. --all selects every detected supported app.
    2. --list shows detected and supported apps. --print shows manual configuration.
    3. --offline uses a cached or bundled list. No network access is needed.

Example:
    TOOL setup mcp codex cursor
`

type target struct {
	id             string
	c              client
	path, detected string
}

func statusText(state string) string {
	switch state {
	case "configured":
		return "Already configured"
	case "added":
		return "added and verified"
	case "available":
		return "Available"
	case "unreadable":
		return "Couldn’t read configuration"
	case "removed":
		return "removed and verified"
	case "absent":
		return "Not registered"
	default:
		if strings.HasPrefix(state, "different ") {
			return "Already registered — " + state
		}
		return state
	}
}

func detect(home, path string, c client, extensions []os.DirEntry) string {
	var signals []string
	if exists(path) {
		signals = append(signals, "config")
	}
	for _, bin := range c.Bins {
		if filepath.Base(bin) == bin {
			if _, err := exec.LookPath(bin); err == nil {
				signals = append(signals, bin)
			}
		}
	}
	if runtime.GOOS == "darwin" {
		for _, app := range c.MacApps {
			if exists(filepath.Join("/Applications", app+".app")) || exists(filepath.Join(home, "Applications", app+".app")) {
				signals = append(signals, app+".app")
			}
		}
	}
	for _, dir := range c.Dirs {
		if filepath.IsLocal(dir) && exists(filepath.Join(home, dir)) {
			signals = append(signals, dir)
		}
	}
	if dir := filepath.Dir(path); dir != home && exists(dir) {
		signals = append(signals, "settings folder")
	}
	for _, id := range c.Extensions {
		for _, e := range extensions {
			if strings.HasPrefix(strings.ToLower(e.Name()), id+"-") {
				signals = append(signals, "VS Code extension "+id)
				break
			}
		}
	}
	return strings.Join(signals, ", ")
}
func printEntry(w, notice io.Writer, t target, s server) error {
	if supported(t.c) {
		raw := []byte(nil)
		// A native OpenCode file needs a different wrapper even in print mode.
		if t.c.Resolver == "opencode" {
			b, _, e := readConfig(t.path)
			if e != nil {
				return e
			}
			if len(b) > 0 {
				root, e := hujson.Parse(b)
				if e != nil {
					return e
				}
				if root.Find("/mcp/servers") != nil {
					raw = []byte(`{"mcp":{"servers":{}}}`)
				}
			}
		}
		ed, e := plan(raw, t.c, s, false)
		if e != nil {
			return e
		}
		fmt.Fprintf(notice, "%s (%s)\n", t.id, t.path)
		fmt.Fprintln(w, string(ed.output))
		return nil
	}
	data, err := json.MarshalIndent(map[string]any{"mcpServers": map[string]any{s.Name: s.entry(client{}, false)}}, "", "  ")
	if err == nil {
		fmt.Fprintln(w, string(data))
	}
	return err
}

// Run handles the MCP part of "setup": [CLIENT ...] [--all | --list | --print] [--offline].
// Bundle contains the release snapshot.
func Run(ctx context.Context, name, command string, launch, args []string, bundle []byte, in io.Reader, out, notice io.Writer) error {
	if !idPattern.MatchString(name) || command == "" {
		return errors.New("invalid server name or empty launcher")
	}
	s := server{name, command, launch}
	var offline, all, list, printOnly bool
	var names []string
	for _, a := range args {
		switch a {
		case "-h", "--help", "help":
			fmt.Fprint(out, strings.ReplaceAll(usage, "TOOL", name))
			return nil
		case "--offline":
			offline = true
		case "--all":
			all = true
		case "--list":
			list = true
		case "--print":
			printOnly = true
		default:
			if strings.HasPrefix(a, "-") {
				return fmt.Errorf("unknown option %q; use --help", a)
			}
			names = append(names, a)
		}
	}
	if all && (len(names) > 0 || list || printOnly) || list && (len(names) > 0 || printOnly) {
		return errors.New("choose --all, --list, or explicit clients")
	}
	if printOnly && len(names) == 0 {
		return printEntry(out, notice, target{}, s)
	}
	found, err := discover(ctx, bundle, offline, notice)
	if err != nil {
		return err
	}
	targets, detected, others := found.targets, found.detected, found.others
	reader := bufio.NewReader(in)
	guided := !list && !all && !printOnly && len(names) == 0
	if list || guided {
		fmt.Fprintln(out, "Detected apps")
		if len(detected) == 0 {
			fmt.Fprintln(out, "  None detected.")
		}
		for i, id := range detected {
			t := targets[id]
			fmt.Fprintf(out, "  %d. %s (%s)\n", i+1, id, statusText(stateOf(t, s)))
			fmt.Fprintf(out, "     %s\n", t.path)
			fmt.Fprintf(out, "     Detected by %s\n", t.detected)
		}
		if list {
			if len(others) > 0 {
				fmt.Fprintln(out, "\nOther supported clients")
				for _, id := range others {
					fmt.Fprintf(out, "  %s\n", id)
				}
			}
			return nil
		}
	}
	if guided && len(detected) > 0 {
		fmt.Fprint(out, "\nChoose numbers, all, or Enter to skip: ")
		line, e := reader.ReadString('\n')
		if e != nil && e != io.EOF {
			return e
		}
		line = strings.TrimSpace(line)
		if line == "" {
			return nil
		}
		if line == "all" {
			names = detected
		} else {
			for _, word := range strings.Fields(strings.ReplaceAll(line, ",", " ")) {
				i, e := strconv.Atoi(word)
				if e != nil || i < 1 || i > len(detected) {
					return fmt.Errorf("unknown selection %q", word)
				}
				names = append(names, detected[i-1])
			}
		}
	}
	if all {
		names = detected
	}
	if len(names) == 0 {
		return printEntry(out, notice, target{}, s)
	}
	var errs []error
	seen := map[string]bool{}
	for _, id := range names {
		t, ok := targets[id]
		if !ok || !supported(t.c) {
			fmt.Fprintf(notice, "%s: manual setup\n", id)
			printEntry(out, notice, target{}, s)
			if !ok {
				errs = append(errs, fmt.Errorf("unknown client %q", id))
			}
			continue
		}
		if printOnly {
			if e := printEntry(out, notice, t, s); e != nil {
				errs = append(errs, e)
			}
			continue
		}
		key := t.path
		if resolved, e := filepath.EvalSymlinks(key); e == nil {
			key = resolved
		}
		if runtime.GOOS == "windows" {
			key = strings.ToLower(key)
		}
		if seen[key] {
			continue
		}
		seen[key] = true
		state, e := install(t.path, t.c, s, false)
		if e == nil && strings.HasPrefix(state, "different ") && guided {
			fmt.Fprintf(out, "%s: %s. Update the %s entry? [y/N] ", id, statusText(state), name)
			line, _ := reader.ReadString('\n')
			if strings.EqualFold(strings.TrimSpace(line), "y") {
				state, e = install(t.path, t.c, s, true)
			}
		}
		if e != nil {
			errs = append(errs, fmt.Errorf("%s: %w", id, e))
			continue
		}
		fmt.Fprintf(out, "%s: %s (%s)\n", id, statusText(state), t.path)
		if strings.HasPrefix(state, "different ") && !guided {
			errs = append(errs, fmt.Errorf("%s: existing entry kept", id))
		}
	}
	return errors.Join(errs...)
}

// apps is the catalog for this platform with each supported client's config path.
type apps struct {
	targets          map[string]target
	detected, others []string // supported clients found on this computer, and the rest
}

func discover(ctx context.Context, bundle []byte, offline bool, notice io.Writer) (apps, error) {
	cat, err := load(ctx, bundle, offline, notice)
	if err != nil {
		return apps{}, err
	}
	home, err := os.UserHomeDir()
	if err != nil {
		return apps{}, err
	}
	exts, _ := os.ReadDir(filepath.Join(home, ".vscode", "extensions"))
	found := apps{targets: map[string]target{}}
	for _, id := range sortedKeys(cat.Platforms[runtime.GOOS]) {
		c := cat.Platforms[runtime.GOOS][id]
		t := target{id: id, c: c}
		if supported(c) {
			t.path, err = destination(home, c)
			if err != nil {
				t.c.Review = err.Error()
			} else {
				t.detected = detect(home, t.path, c, exts)
			}
		}
		found.targets[id] = t
		if t.detected != "" {
			found.detected = append(found.detected, id)
		} else if supported(t.c) {
			found.others = append(found.others, id)
		}
	}
	return found, nil
}

// stateOf reads a client's config without changing it: available, configured,
// unreadable, or a "different ..." state when an entry with this name launches something else.
func stateOf(t target, s server) string {
	b, _, err := readConfig(t.path)
	if err != nil {
		return "unreadable"
	}
	ed, err := plan(b, t.c, s, false)
	switch {
	case err != nil:
		return "unreadable"
	case ed.status == "ready":
		return "available"
	}
	return ed.status
}
