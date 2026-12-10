package guide

import (
	"strings"
	"testing"
)

const sample = `Use demo for things. Call help first.

Second paragraph of the preamble.

## start: Core rules
Read when: always.

Start body.

## browser: Live pages
Read when: working on a page.

` + "```" + `
## not: a heading
` + "```" + `

## testing: Tests
Read when: testing.

Testing body.
`

func TestParse(t *testing.T) {
	g := MustParse(sample)
	if g.Instructions() != "Use demo for things. Call help first." {
		t.Fatalf("instructions %q", g.Instructions())
	}
	if len(g.Sections) != 3 || g.Sections[1].Slug != "browser" || g.Sections[1].Hint != "working on a page." {
		t.Fatalf("sections %+v", g.Sections)
	}
	if !strings.Contains(g.Sections[1].Body, "## not: a heading") {
		t.Fatal("heading inside a code fence was parsed")
	}
	for _, bad := range []string{"## broken\n", "## start: Core\nno hint\n", "intro\n## other: X\nRead when: x\n",
		"## start: A\nRead when: a\n## start: B\nRead when: b\n", "## start: A\nRead when: a\n```\n"} {
		if _, err := Parse(bad); err == nil {
			t.Errorf("malformed guide accepted: %q", bad)
		}
	}
	if _, err := Parse(strings.ReplaceAll(sample, "\n", "\r\n")); err != nil {
		t.Fatalf("CRLF guide: %v", err)
	}
}

func TestText(t *testing.T) {
	g := MustParse(sample)
	index, err := g.Text("")
	if err != nil || !strings.HasPrefix(index, g.Preamble) || !strings.HasSuffix(index, g.Sections[0].Body) {
		t.Fatal("default text must be the preamble, index and start section")
	}
	if !strings.Contains(index, "  browser ") || strings.Contains(index, "Testing body") {
		t.Fatalf("index:\n%s", index)
	}
	two, err := g.Text("testing, BROW")
	if err != nil || two != g.Sections[1].Body+"\n"+g.Sections[2].Body {
		t.Fatalf("sections in guide order: %v\n%s", err, two)
	}
	for _, bad := range []string{"nope", ",", "t,x"} {
		if _, err := g.Text(bad); err == nil || !strings.Contains(err.Error(), "start, browser, testing") {
			t.Errorf("bad section %q: %v", bad, err)
		}
	}
}
