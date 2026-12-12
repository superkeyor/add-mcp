package setup

import (
	"context"
	"fmt"
	"io"
)

// shared returns args as Handle runs them ("help doctor" becomes "doctor --help",
// "install" becomes "setup"), or ok false when they name none of the shared commands.
func shared(args []string) (_ []string, ok bool) {
	if len(args) >= 2 && args[0] == "help" {
		switch {
		case len(args) == 2 && isShared(args[1]):
			return []string{canonical(args[1]), "--help"}, true
		case len(args) == 3 && args[1] == "mcp" && (args[2] == "add" || args[2] == "remove"):
			return args[1:], true
		}
		return nil, false
	}
	switch {
	case len(args) >= 1 && isShared(args[0]):
		return append([]string{canonical(args[0])}, args[1:]...), true
	case len(args) >= 2 && args[0] == "mcp" && (args[1] == "add" || args[1] == "remove"):
		return args, true
	}
	return nil, false
}

func isShared(cmd string) bool {
	return cmd == "doctor" || cmd == "setup" || cmd == "install" || cmd == "uninstall" || cmd == "update"
}

// canonical maps the install alias to setup, so help, errors and hints all say setup.
func canonical(cmd string) string {
	if cmd == "install" {
		return "setup"
	}
	return cmd
}

// Handles reports whether Handle would run args, for a tool that prepares its Tool
// only for the shared commands.
func Handles(args []string) bool {
	_, ok := shared(args)
	return ok
}

// Handle runs the commands every tool shares when args name one of them: doctor,
// setup (alias install), uninstall and update, and their help ("help doctor" is "doctor --help").
// The retired "mcp add" and "mcp remove" end with a usage error that names their
// replacement. ok is false for any other args, which the tool handles itself; "mcp"
// alone, which serves MCP, is the tool's own.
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
	case "uninstall":
		return t.Uninstall(ctx, args[1:], in, out, errw), true
	case "update":
		return t.Update(ctx, args[1:], in, out, errw), true
	}
	replacement := map[string]string{"add": "setup mcp", "remove": "uninstall mcp"}[args[1]]
	fmt.Fprintf(errw, "%s: mcp %s is now %s %s; see %s %s --help\n", t.invoke(), args[1], t.invoke(), replacement, t.invoke(), replacement)
	return ExitUsage, true
}
