package register

import (
	"bytes"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"os"
	"os/exec"
	"path/filepath"
	"strings"

	"github.com/pelletier/go-toml/v2"
	"github.com/tailscale/hujson"
	"gopkg.in/yaml.v3"
)

type server struct {
	Name, Command string
	Args          []string
}

func (s server) entry(c client, native bool) map[string]any {
	if c.Shape == "opencode" {
		m := map[string]any{"type": "local", "command": append([]string{s.Command}, s.Args...), "environment": map[string]any{}}
		if !native {
			m["enabled"] = true
		}
		return m
	}
	m := map[string]any{"command": s.Command, "args": s.Args}
	if c.Shape == "copilot" {
		m["type"] = "stdio"
		m["tools"] = []string{"*"}
	}
	if c.Shape == "kimi" {
		m["transport"] = "stdio"
	}
	return m
}
func equal(a, b any) bool {
	x, _ := json.Marshal(a)
	y, _ := json.Marshal(b)
	return bytes.Equal(x, y)
}

// Look up launchers without running them, and keep user-selected options.
func sameCommand(a, b any) bool {
	if equal(a, b) {
		return true
	}
	old, ok := a.(string)
	next, wanted := b.(string)
	if !ok || !wanted {
		return false
	}
	first, err := exec.LookPath(old)
	second, otherErr := exec.LookPath(next)
	if err != nil || otherErr != nil {
		return false
	}
	left, err := os.Stat(first)
	right, otherErr := os.Stat(second)
	return err == nil && otherErr == nil && os.SameFile(left, right)
}

func registrationState(old any, desired map[string]any) string {
	current, ok := old.(map[string]any)
	if !ok {
		return "different launch settings"
	}
	if args, ok := desired["command"].([]string); ok {
		// OpenCode stores the executable and arguments in one array.
		actual, ok := current["command"].([]any)
		if !ok || len(actual) == 0 || !sameCommand(actual[0], args[0]) {
			return "different launch command"
		}
		if !equal(actual[1:], args[1:]) {
			return "different launch arguments"
		}
	} else {
		if !sameCommand(current["command"], desired["command"]) {
			return "different launch command"
		}
		if !equal(current["args"], desired["args"]) {
			return "different launch arguments"
		}
	}
	for key, value := range desired {
		if key == "command" || key == "args" || ((key == "environment" || key == "tools") && current[key] != nil) {
			continue
		}
		if !equal(current[key], value) {
			return "different launch settings"
		}
	}
	return "configured"
}

type edit struct {
	status string
	output []byte
}

func jsonEdit(raw []byte, c client, s server, replace bool) (edit, error) {
	if len(bytes.TrimSpace(raw)) == 0 {
		raw = []byte("{}\n")
	}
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
	key := c.Key
	group, present := root[key].(map[string]any)
	if _, ok := root[key]; ok && !present {
		return edit{}, errors.New("server list is not an object")
	}
	ptr := "/" + key
	native := false
	if c.Resolver == "opencode" {
		if inner, ok := group["servers"].(map[string]any); ok {
			_, already := inner[s.Name]
			if already || len(group) == 1 {
				native = true
				group = inner
				ptr += "/servers"
			}
		}
	}
	entry := s.entry(c, native)
	value := any(entry)
	if old, ok := group[s.Name]; ok {
		if state := registrationState(old, entry); state == "configured" || !replace {
			return edit{status: state}, nil
		}
		if current, ok := old.(map[string]any); ok && c.Shape == "copilot" {
			for key, existing := range current {
				if _, managed := entry[key]; !managed || key == "tools" {
					entry[key] = existing
				}
			}
		}
	}
	if !present {
		value = map[string]any{s.Name: entry}
	} else {
		ptr += "/" + s.Name
	}
	patch, _ := json.Marshal([]any{map[string]any{"op": "add", "path": ptr, "value": value}})
	if err = v.Patch(patch); err != nil {
		return edit{}, err
	}
	v.Format()
	return edit{"ready", v.Pack()}, nil
}
func tomlEdit(raw []byte, c client, s server, replace bool) (edit, error) {
	var root map[string]any
	if err := toml.Unmarshal(raw, &root); err != nil {
		return edit{}, err
	}
	group, ok := root[c.Key].(map[string]any)
	if root[c.Key] != nil && !ok {
		return edit{}, errors.New("server list is not a table")
	}
	entry := s.entry(c, false)
	if old, ok := group[s.Name]; ok {
		if state := registrationState(old, entry); state == "configured" || !replace {
			return edit{status: state}, nil
		}
		return replaceTOML(raw, c.Key, s, root)
	}
	extra, err := toml.Marshal(map[string]any{c.Key: map[string]any{s.Name: entry}})
	if err != nil {
		return edit{}, err
	}
	// Emit only the new leaf table; an existing parent may have been declared explicitly.
	at := bytes.Index(extra, []byte("["+c.Key+"."+s.Name+"]"))
	if at < 0 {
		return edit{}, errors.New("could not encode TOML table")
	}
	result := append(append(bytes.Clone(raw), '\n'), extra[at:]...)
	var check map[string]any
	if err = toml.Unmarshal(result, &check); err != nil {
		return edit{}, fmt.Errorf("cannot extend existing TOML layout: %w", err)
	}
	return edit{"ready", result}, nil
}

// Replace simple TOML assignments in place, retaining surrounding comments and
// other settings. Verify the whole parsed result before accepting the edit.
func replaceTOML(raw []byte, key string, s server, root map[string]any) (edit, error) {
	tab := "[" + key + "." + s.Name + "]"
	lines := strings.Split(string(raw), "\n")
	section := false
	for i, line := range lines {
		trimmed := strings.TrimSpace(line)
		if strings.HasPrefix(trimmed, "[") {
			header, _, _ := strings.Cut(trimmed, "#")
			section = strings.TrimSpace(header) == tab
			continue
		}
		if !section {
			continue
		}
		lhs, rhs, ok := strings.Cut(line, "=")
		field := strings.TrimSpace(lhs)
		if !ok || (field != "command" && field != "args") {
			continue
		}
		// A hash in a quoted string belongs to the value. A suffix comment
		// starts only where the preceding assignment is valid on its own.
		tail := ""
		for j, ch := range rhs {
			if ch == '#' {
				var check map[string]any
				if toml.Unmarshal([]byte(lhs+"="+rhs[:j]), &check) == nil {
					tail = " " + rhs[j:]
					break
				}
			}
		}
		val := any(s.Command)
		if field == "args" {
			val = s.Args
		}
		encoded, err := toml.Marshal(map[string]any{field: val})
		if err != nil {
			return edit{}, err
		}
		lines[i] = line[:len(line)-len(strings.TrimLeft(line, " \t"))] + strings.TrimSpace(string(encoded)) + tail
	}
	expected := root[key].(map[string]any)[s.Name]
	table, ok := expected.(map[string]any)
	if !ok {
		return edit{}, errors.New("existing TOML entry is not a table")
	}
	table["command"], table["args"] = s.Command, s.Args
	candidate := []byte(strings.Join(lines, "\n"))
	var actual map[string]any
	if err := toml.Unmarshal(candidate, &actual); err != nil || !equal(actual, root) {
		return edit{}, errors.New("existing TOML layout needs manual reconciliation; use --print")
	}
	return edit{"ready", candidate}, nil
}

func yamlField(node *yaml.Node, key string) (*yaml.Node, error) {
	if node.Kind != yaml.MappingNode {
		return nil, errors.New("expected YAML mapping")
	}
	for i := 0; i < len(node.Content); i += 2 {
		if node.Content[i].Value == key {
			return node.Content[i+1], nil
		}
	}
	return nil, nil
}
func yamlEdit(raw []byte, c client, s server, replace bool) (edit, error) {
	if len(bytes.TrimSpace(raw)) == 0 {
		raw = []byte("{}")
	}
	var doc yaml.Node
	d := yaml.NewDecoder(bytes.NewReader(raw))
	if err := d.Decode(&doc); err != nil {
		return edit{}, err
	}
	var more yaml.Node
	if err := d.Decode(&more); err != io.EOF {
		return edit{}, errors.New("expected one YAML document")
	}
	var valid map[string]any
	if err := doc.Decode(&valid); err != nil {
		return edit{}, err
	}
	root := doc.Content[0]
	g, err := yamlField(root, c.Key)
	if err != nil {
		return edit{}, err
	}
	if g == nil {
		g = &yaml.Node{Kind: yaml.MappingNode}
		root.Content = append(root.Content, &yaml.Node{Kind: yaml.ScalarNode, Value: c.Key}, g)
	}
	old, err := yamlField(g, s.Name)
	if err != nil {
		return edit{}, err
	}
	entry := s.entry(c, false)
	var next yaml.Node
	if err = next.Encode(entry); err != nil {
		return edit{}, err
	}
	if old != nil {
		var cur any
		if err = old.Decode(&cur); err != nil {
			return edit{}, err
		}
		if state := registrationState(cur, entry); state == "configured" || !replace {
			return edit{status: state}, nil
		}
		next.HeadComment = old.HeadComment
		next.LineComment = old.LineComment
		next.FootComment = old.FootComment
		*old = next
	} else {
		g.Content = append(g.Content, &yaml.Node{Kind: yaml.ScalarNode, Value: s.Name}, &next)
	}
	out, err := yaml.Marshal(&doc)
	return edit{"ready", out}, err
}
func plan(raw []byte, c client, s server, replace bool) (edit, error) {
	switch c.Format {
	case "json":
		return jsonEdit(raw, c, s, replace)
	case "toml":
		return tomlEdit(raw, c, s, replace)
	case "yaml-1.1":
		return yamlEdit(raw, c, s, replace)
	}
	return edit{}, errors.New("unsupported config format")
}
func readConfig(path string) ([]byte, os.FileMode, error) {
	f, err := os.Open(path)
	if os.IsNotExist(err) {
		return nil, 0600, nil
	}
	if err != nil {
		return nil, 0, err
	}
	defer f.Close()
	st, err := f.Stat()
	if err != nil {
		return nil, 0, err
	}
	if !st.Mode().IsRegular() || st.Size() > 16<<20 {
		return nil, 0, errors.New("expected regular config file under 16 MiB")
	}
	b, err := io.ReadAll(f)
	return b, st.Mode(), err
}
func install(path string, c client, s server, replace bool) (string, error) {
	return rewrite(path, true, func(raw []byte) (edit, error) {
		change, err := plan(raw, c, s, replace)
		if err != nil && !replace {
			return edit{}, errors.New("couldn’t read configuration. Use --print for manual setup")
		}
		return change, err
	}, func(saved []byte) bool {
		check, err := plan(saved, c, s, false)
		return err == nil && check.status == "configured"
	}, "added")
}

// rewrite applies change to the config at path under a lock, writes it atomically and
// verifies the saved file. It returns change's status when there is nothing to write.
// With create false, a missing file is passed to change as empty and never created.
func rewrite(path string, create bool, change func([]byte) (edit, error), verify func([]byte) bool, done string) (string, error) {
	// Resolve existing symlinks before replacing a file. Refuse dangling links.
	if _, err := os.Lstat(path); err == nil {
		p, err := filepath.EvalSymlinks(path)
		if err != nil {
			return "", err
		}
		path = p
	} else if !create {
		next, err := change(nil)
		if err == nil && next.output != nil {
			err = errors.New("nothing to change in a missing config")
		}
		return next.status, err
	}
	if err := os.MkdirAll(filepath.Dir(path), 0700); err != nil {
		return "", err
	}
	lock, err := os.OpenFile(path+".mcpkit.lock", os.O_CREATE|os.O_EXCL|os.O_WRONLY, 0600)
	if err != nil {
		return "", fmt.Errorf("config busy or inaccessible: %w", err)
	}
	lock.Close()
	defer os.Remove(lock.Name())
	raw, mode, err := readConfig(path)
	if err != nil {
		return "", err
	}
	next, err := change(raw)
	if err != nil {
		return "", err
	}
	if next.output == nil {
		return next.status, nil
	}
	current, _, err := readConfig(path)
	if err != nil || !bytes.Equal(raw, current) {
		return "", errors.New("config changed during setup; retry")
	}
	if err := atomicFile(path, next.output, mode); err != nil {
		return "", err
	}
	saved, _, err := readConfig(path)
	if err != nil {
		return "", fmt.Errorf("could not verify the saved config: %w", err)
	}
	if !verify(saved) {
		return "", errors.New("could not verify the saved entry")
	}
	return done, nil
}
