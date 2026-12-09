// Package mcpkit holds the published client catalog that the register and setup
// packages use, so tools need not bundle their own copy.
package mcpkit

import _ "embed"

// Catalog is clients.json at this module version, the list of MCP clients and
// where each keeps its configuration. register and setup fall back to it offline.
//
//go:embed clients.json
var Catalog []byte

// Help texts of TOOL setup and TOOL doctor, shared with the Python port.
var (
	//go:embed python/mcpkit/usage/setup.txt
	SetupUsage string
	//go:embed python/mcpkit/usage/doctor.txt
	DoctorUsage string
)
