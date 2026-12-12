package main

import (
	"fmt"
	"strings"
)

const usage = `mcptemplate - SUMMARY.

Usage:
    mcptemplate COMMAND [ARGS]
    hello [NAME]    greet NAME (default: world)
    doctor          check the setup and print the next step for each problem
    setup           set up the engine and the MCP server in your apps (alias: install)
    uninstall       remove the MCP server from your apps and undo setup
    update          update to the newest release, then set up its engine
    mcp             serve MCP on stdio
    help            this help; help COMMAND; help guide [SECTION[,SECTION]]
    version         print the version
    -V, --version   print the version
    -h, --help      show this help

Notes:
    1. help COMMAND is the same as COMMAND --help.
    2. Exit status: 0 ok, 1 failure, 2 usage, 3 setup still needs the user.
    3. The agent guide: mcptemplate help guide.

Example:
    mcptemplate hello Ada
`

// commandHelp is each command's help, by name.
var commandHelp = map[string]string{
	"hello": `Greet someone: the template's sample command.

Usage:
    mcptemplate hello [NAME]
    NAME          who to greet (default: world)
    -h, --help    show this help

Notes:
    1. Prints one line.

Example:
    mcptemplate hello Ada
`,
	"mcp": `Run mcptemplate's MCP server on stdio.

Usage:
    mcptemplate mcp
    -h, --help    show this help

Notes:
    1. MCP clients start mcptemplate mcp themselves; mcptemplate setup mcp writes that entry into their configs.
    2. mcptemplate uninstall mcp removes it again.

Example:
    mcptemplate setup mcp --list
`,
}

func help(rest []string) (string, error) {
	switch {
	case len(rest) == 0:
		return usage, nil
	case rest[0] == "guide":
		text, err := agentGuide.Text(strings.Join(rest[1:], ""))
		if err != nil {
			return "", usageError{"help", err.Error()}
		}
		return text, nil
	}
	if text, ok := commandHelp[rest[0]]; ok && len(rest) == 1 {
		return text, nil
	}
	return "", usageError{"help", fmt.Sprintf("unknown command %q", strings.Join(rest, " "))}
}

func hello(rest []string) (string, error) {
	switch {
	case len(rest) == 0:
		return "hello, world\n", nil
	case len(rest) == 1 && !strings.HasPrefix(rest[0], "-"):
		return "hello, " + rest[0] + "\n", nil
	}
	return "", usageError{"hello", "give at most one NAME"}
}
