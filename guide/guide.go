// Package guide reads a tool's agent guide, the Markdown file that "TOOL help guide"
// prints and whose first paragraph is the MCP server's instructions.
//
// The format: a preamble, then sections that each start with "## slug: Title" and a
// "Read when: ..." line; the first section is start. Headings inside code fences are text.
package guide

import (
	"fmt"
	"regexp"
	"strings"
)

// Section is one "## slug: Title" part of the guide; Body includes its heading.
type Section struct {
	Slug, Title, Hint, Body string
}

// Guide is a parsed guide. Tools may append generated sections, such as a command reference.
type Guide struct {
	Preamble string
	Sections []Section
}

var heading = regexp.MustCompile(`^## ([a-z][a-z0-9-]*): (\S.*)$`)

// Parse splits source into the preamble and its sections.
func Parse(source string) (Guide, error) {
	lines := strings.Split(strings.TrimRight(strings.ReplaceAll(source, "\r\n", "\n"), "\n"), "\n")
	var preamble []string
	var sections []Section
	seen := map[string]bool{}
	fence := false
	for i := 0; i < len(lines); i++ {
		line := lines[i]
		if strings.HasPrefix(line, "```") {
			fence = !fence
		}
		match := heading.FindStringSubmatch(line)
		if fence || match == nil {
			if strings.HasPrefix(line, "## ") && !fence {
				return Guide{}, fmt.Errorf("guide: malformed section heading %q", line)
			}
			if len(sections) == 0 {
				preamble = append(preamble, line)
			} else {
				sections[len(sections)-1].Body += line + "\n"
			}
			continue
		}
		if seen[match[1]] {
			return Guide{}, fmt.Errorf("guide: duplicate section %q", match[1])
		}
		seen[match[1]] = true
		if i+1 >= len(lines) || !strings.HasPrefix(lines[i+1], "Read when: ") {
			return Guide{}, fmt.Errorf("guide: section %q must start with a Read when: line", match[1])
		}
		sections = append(sections, Section{Slug: match[1], Title: match[2], Hint: strings.TrimPrefix(lines[i+1], "Read when: "),
			Body: line + "\n" + lines[i+1] + "\n"})
		i++
	}
	if fence {
		return Guide{}, fmt.Errorf("guide: unterminated code fence")
	}
	for i := range sections {
		sections[i].Body = strings.TrimRight(sections[i].Body, "\n") + "\n"
	}
	if len(sections) == 0 || sections[0].Slug != "start" {
		return Guide{}, fmt.Errorf("guide: the first section must be start")
	}
	return Guide{Preamble: strings.TrimSpace(strings.Join(preamble, "\n")), Sections: sections}, nil
}

// MustParse is Parse for an embedded guide, where an error is a packaging bug.
func MustParse(source string) Guide {
	g, err := Parse(source)
	if err != nil {
		panic(err)
	}
	return g
}

// Instructions is the preamble's first paragraph, for the MCP initialize result.
func (g Guide) Instructions() string {
	first, _, _ := strings.Cut(g.Preamble, "\n\n")
	return first
}

// Text returns the preamble, an index of the sections and the start section when
// topics is blank; otherwise the comma-separated sections in guide order, each
// matched by its slug or a unique prefix of it.
func (g Guide) Text(topics string) (string, error) {
	var out strings.Builder
	if strings.TrimSpace(topics) == "" {
		out.WriteString(g.Preamble + "\n\nSections:\n")
		for _, s := range g.Sections {
			fmt.Fprintf(&out, "  %-11s %3d lines  %s\n", s.Slug, strings.Count(s.Body, "\n"), s.Hint)
		}
		out.WriteString("\n" + g.Sections[0].Body)
		return out.String(), nil
	}
	var slugs []string
	for _, s := range g.Sections {
		slugs = append(slugs, s.Slug)
	}
	selected := map[string]bool{}
	for _, topic := range strings.Split(topics, ",") {
		topic = strings.ToLower(strings.TrimSpace(topic))
		var matches []string
		for _, slug := range slugs {
			if slug == topic {
				matches = []string{slug}
				break
			}
			if topic != "" && strings.HasPrefix(slug, topic) {
				matches = append(matches, slug)
			}
		}
		if len(matches) != 1 {
			return "", fmt.Errorf("unknown or ambiguous guide section %q; sections: %s", topic, strings.Join(slugs, ", "))
		}
		selected[matches[0]] = true
	}
	for _, s := range g.Sections {
		if selected[s.Slug] {
			if out.Len() > 0 {
				out.WriteString("\n")
			}
			out.WriteString(s.Body)
		}
	}
	return out.String(), nil
}
