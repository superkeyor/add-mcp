// The bundled VBA adapter passes its catalog and stable launcher as separate arguments.
package main

import (
	"context"
	"fmt"
	"github.com/superkeyor/add-mcp/register"
	"os"
)

func main() {
	if len(os.Args) < 6 {
		fmt.Fprintln(os.Stderr, "Usage: register CATALOG SERVER COMMAND [LAUNCH_ARG ...] -- [ADD_OPTIONS]")
		os.Exit(2)
	}
	split := 4
	for split < len(os.Args) && os.Args[split] != "--" {
		split++
	}
	if split == len(os.Args) {
		fmt.Fprintln(os.Stderr, "missing --")
		os.Exit(2)
	}
	b, e := os.ReadFile(os.Args[1])
	if e == nil {
		e = register.Run(context.Background(), os.Args[2], os.Args[3], os.Args[4:split], os.Args[split+1:], b, os.Stdin, os.Stdout, os.Stderr)
	}
	if e != nil {
		fmt.Fprintln(os.Stderr, e)
		os.Exit(1)
	}
}
