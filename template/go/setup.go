package main

import (
	"context"
	"fmt"
	"os"
	"runtime"

	"github.com/superkeyor/mcpkit/setup"
)

// tool is what mcpkit runs doctor, setup, uninstall and update for.
func tool() setup.Tool {
	exe, err := os.Executable()
	if err != nil {
		exe = "mcptemplate"
	}
	return setup.Tool{Name: "mcptemplate", Command: exe, Launch: []string{"mcp"}, Checks: checks,
		Version: version, Release: releaseSource}
}

// checks are the tool's own: what it needs to work, each with the user's next step.
func checks(context.Context) []setup.Check {
	return []setup.Check{{Name: "mcptemplate", Status: setup.Info,
		Detail: fmt.Sprintf("%s (%s/%s)", version, runtime.GOOS, runtime.GOARCH)}}
}
