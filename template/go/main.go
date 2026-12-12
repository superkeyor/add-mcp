// Command mcptemplate is SUMMARY: a command line and an MCP server (mcptemplate mcp)
// over the same commands.
package main

import (
	"context"
	"fmt"
	"io"
	"os"
)

// version and releaseSource are set at build time (build.sh: -ldflags "-X main.version=...");
// releaseSource is the GitHub owner/repo whose releases update installs, empty for a local build.
var version, releaseSource = "dev", ""

// Exit statuses: 0 ok, 1 failure, 2 usage (3, setup still needs the user, comes from mcpkit).
const (
	exitOK     = 0
	exitFailed = 1
	exitUsage  = 2
)

func main() {
	os.Exit(run(context.Background(), os.Args[1:], os.Stdin, os.Stdout, os.Stderr))
}

// run runs mcptemplate with args (without the program name) and returns the exit status.
func run(ctx context.Context, args []string, in io.Reader, out, errw io.Writer) int {
	if len(args) == 0 {
		fmt.Fprint(out, usage)
		return exitOK
	}
	switch args[0] {
	case "-h", "--help":
		fmt.Fprint(out, usage)
		return exitOK
	case "-V", "--version", "version":
		fmt.Fprintf(out, "mcptemplate %s\n", version)
		return exitOK
	}
	// doctor, setup (install), uninstall and their help come from mcpkit.
	if code, ok := tool().Handle(ctx, args, in, out, errw); ok {
		return code
	}
	cmd, rest := args[0], args[1:]
	if text, ok := commandHelp[cmd]; ok && hasHelpFlag(rest) {
		fmt.Fprint(out, text)
		return exitOK
	}
	var text string
	var err error
	switch cmd {
	case "help":
		text, err = help(rest)
	case "hello":
		text, err = hello(rest)
	case "mcp":
		if len(rest) > 0 {
			err = usageError{cmd, fmt.Sprintf("unknown argument %q", rest[0])}
			break
		}
		if err = mcpServer().Serve(ctx, in, out); err != nil {
			fmt.Fprintln(errw, "mcptemplate mcp:", err)
			return exitFailed
		}
		return exitOK
	default:
		fmt.Fprintf(errw, "mcptemplate: unknown command %q; see mcptemplate --help\n", cmd)
		return exitUsage
	}
	if err != nil {
		fmt.Fprintln(errw, err)
		if _, ok := err.(usageError); ok {
			return exitUsage
		}
		return exitFailed
	}
	fmt.Fprint(out, text)
	return exitOK
}

func hasHelpFlag(args []string) bool {
	for _, a := range args {
		if a == "-h" || a == "--help" {
			return true
		}
	}
	return false
}

// usageError is a command used wrongly: exit status 2.
type usageError struct{ cmd, msg string }

func (e usageError) Error() string {
	return fmt.Sprintf("mcptemplate %s: %s; see mcptemplate %s --help", e.cmd, e.msg, e.cmd)
}
