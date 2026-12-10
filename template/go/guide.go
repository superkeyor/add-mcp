package main

import (
	_ "embed"

	"github.com/superkeyor/mcpkit/guide"
)

// The agent guide, shared by "mcptemplate help guide" and the MCP help tool; its first
// paragraph is the MCP server's instructions. A malformed guide is a packaging error.
//
//go:embed docs/guide.md
var guideMD string

var agentGuide = guide.MustParse(guideMD)
