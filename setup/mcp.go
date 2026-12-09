package setup

import (
	"context"
	"fmt"
	"io"
	"strings"

	"github.com/superkeyor/mcpkit"
	"github.com/superkeyor/mcpkit/register"
)

// registration checks the tool's entry in the given apps, or in every detected
// supported app, and offers to add the missing ones. Entries that launch something
// else are reported, never replaced here.
func (t Tool) registration(ctx context.Context, clients []string, offline bool, notice io.Writer) Check {
	c := Check{Name: "MCP registration"}
	if t.Catalog == nil {
		t.Catalog = mcpkit.Catalog
	}
	apps, err := register.Lookup(ctx, t.Name, t.Command, t.Launch, t.Catalog, offline, notice)
	if err != nil {
		c.Status, c.Detail = Fail, err.Error()
		c.Hint = fmt.Sprintf("%s mcp add --print shows the entry to add by hand", t.invoke())
		return c
	}
	byID := map[string]register.App{}
	var want []register.App
	for _, a := range apps {
		byID[a.ID] = a
		if len(clients) == 0 && a.Detected != "" {
			want = append(want, a)
		}
	}
	var unknown []string
	for _, id := range clients {
		if a, ok := byID[id]; ok {
			want = append(want, a)
		} else {
			unknown = append(unknown, id)
		}
	}
	if len(want) == 0 && len(unknown) == 0 {
		c.Status, c.Detail = Warn, "no supported app detected"
		c.Hint = fmt.Sprintf("%s mcp add --list shows the supported apps; %s mcp add --print the entry to add by hand", t.invoke(), t.invoke())
		return c
	}
	var configured, missing, different, unreadable []string
	var hints []string
	for _, a := range want {
		switch {
		case a.State == "configured":
			configured = append(configured, a.ID)
		case a.State == "available":
			missing = append(missing, a.ID)
		case register.Different(a.State):
			different = append(different, a.ID)
			hints = append(hints, fmt.Sprintf("%s mcp add %s shows the existing entry (%s) and asks before replacing it", t.invoke(), a.ID, a.State))
		default:
			unreadable = append(unreadable, a.ID)
			hints = append(hints, fmt.Sprintf("fix or check %s, then run setup again", a.Path))
		}
	}
	if len(unknown) > 0 {
		hints = append(hints, fmt.Sprintf("%s mcp add --list shows the app names", t.invoke()))
	}
	var parts []string
	for _, p := range []struct {
		label string
		ids   []string
	}{{"registered in", configured}, {"not registered in", missing}, {"different entry in", different},
		{"can't read the config of", unreadable}, {"unknown app", unknown}} {
		if len(p.ids) > 0 {
			parts = append(parts, p.label+" "+strings.Join(p.ids, ", "))
		}
	}
	c.Detail = strings.Join(parts, "; ")
	c.Hint = strings.Join(hints, "; ")
	c.Status = OK
	if len(missing)+len(different)+len(unreadable)+len(unknown) > 0 {
		c.Status = Fail
	}
	if len(missing) > 0 {
		c.Fix = &Fix{
			Action: fmt.Sprintf("Register %s in %s", t.Name, strings.Join(missing, ", ")),
			Run: func(ctx context.Context, w io.Writer) error {
				args := append(append([]string{}, missing...), "--offline")
				return register.Run(ctx, t.Name, t.Command, t.Launch, args, t.Catalog, strings.NewReader(""), w, w)
			},
		}
	}
	return c
}
