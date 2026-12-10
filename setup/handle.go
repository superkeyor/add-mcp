package setup

import (
	"context"
	"fmt"
	"io"

	"github.com/superkeyor/mcpkit"
	"github.com/superkeyor/mcpkit/register"
)

// Handle runs the commands every tool shares when args name one of them: doctor,
// setup, mcp add and mcp remove, and their help ("help doctor" is "doctor --help",
// "help mcp add" is "mcp add --help"). ok is false for any other args, which the
// tool handles itself; "mcp" alone, which serves MCP, is the tool's own.
func (t Tool) Handle(ctx context.Context, args []string, in io.Reader, out, errw io.Writer) (code int, ok bool) {
	if len(args) >= 2 && args[0] == "help" {
		switch {
		case len(args) == 2 && (args[1] == "doctor" || args[1] == "setup"):
			args = []string{args[1], "--help"}
		case len(args) == 3 && args[1] == "mcp" && (args[2] == "add" || args[2] == "remove"):
			args = []string{"mcp", args[2], "--help"}
		default:
			return 0, false
		}
	}
	switch {
	case len(args) >= 1 && args[0] == "doctor":
		return t.Doctor(ctx, args[1:], out, errw), true
	case len(args) >= 1 && args[0] == "setup":
		return t.Setup(ctx, args[1:], in, out, errw), true
	case len(args) >= 2 && args[0] == "mcp" && (args[1] == "add" || args[1] == "remove"):
		catalog := t.Catalog
		if catalog == nil {
			catalog = mcpkit.Catalog
		}
		var err error
		if args[1] == "add" {
			err = register.Run(ctx, t.Name, t.Command, t.Launch, args[2:], catalog, in, out, errw)
		} else {
			err = register.Remove(ctx, t.Name, args[2:], catalog, in, out, errw)
		}
		if err != nil {
			fmt.Fprintf(errw, "%s: %v\n", t.invoke(), err)
			return ExitFailed, true
		}
		return ExitOK, true
	}
	return 0, false
}
