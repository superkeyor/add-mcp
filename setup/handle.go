package setup

import (
	"context"
	"fmt"
	"io"

	"github.com/superkeyor/mcpkit"
	"github.com/superkeyor/mcpkit/register"
)

// shared returns args as Handle runs them ("help doctor" becomes "doctor --help"),
// or ok false when they name none of the shared commands.
func shared(args []string) (_ []string, ok bool) {
	if len(args) >= 2 && args[0] == "help" {
		switch {
		case len(args) == 2 && (args[1] == "doctor" || args[1] == "setup"):
			return []string{args[1], "--help"}, true
		case len(args) == 3 && args[1] == "mcp" && (args[2] == "add" || args[2] == "remove"):
			return []string{"mcp", args[2], "--help"}, true
		}
		return nil, false
	}
	switch {
	case len(args) >= 1 && (args[0] == "doctor" || args[0] == "setup"):
		return args, true
	case len(args) >= 2 && args[0] == "mcp" && (args[1] == "add" || args[1] == "remove"):
		return args, true
	}
	return nil, false
}

// Handles reports whether Handle would run args, for a tool that prepares its Tool
// only for the shared commands.
func Handles(args []string) bool {
	_, ok := shared(args)
	return ok
}

// Handle runs the commands every tool shares when args name one of them: doctor,
// setup, mcp add and mcp remove, and their help ("help doctor" is "doctor --help",
// "help mcp add" is "mcp add --help"). ok is false for any other args, which the
// tool handles itself; "mcp" alone, which serves MCP, is the tool's own.
func (t Tool) Handle(ctx context.Context, args []string, in io.Reader, out, errw io.Writer) (code int, ok bool) {
	args, ok = shared(args)
	if !ok {
		return 0, false
	}
	switch args[0] {
	case "doctor":
		return t.Doctor(ctx, args[1:], out, errw), true
	case "setup":
		return t.Setup(ctx, args[1:], in, out, errw), true
	}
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
