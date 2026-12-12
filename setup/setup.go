// Package setup gives MCP tools the same doctor, setup and uninstall commands: run the
// tool's (engine) checks plus MCP registration, offer each available fix, check again,
// and report what passed, what was fixed and what still needs the user; uninstall
// removes the MCP entries and undoes what setup installed.
package setup

import (
	"bufio"
	"context"
	"encoding/json"
	"fmt"
	"io"
	"strings"

	"github.com/superkeyor/mcpkit"
	"github.com/superkeyor/mcpkit/register"
)

// Check statuses, the same words as the tools' doctor reports.
const (
	OK   = "ok"
	Warn = "warn"
	Fail = "fail"
	Info = "info"
)

// Exit statuses of Doctor and Setup.
const (
	ExitOK        = 0 // nothing fails
	ExitFailed    = 1 // doctor: a check fails; setup: a fix failed
	ExitUsage     = 2 // bad arguments
	ExitRemaining = 3 // setup: a check still fails, so something needs the user
)

// Check is one line of a report. Hint is the user's next step when the check is not ok;
// Fix, if set, is what setup can do about it itself.
type Check struct {
	Name   string `json:"name"`
	Status string `json:"status"`
	Detail string `json:"detail,omitempty"`
	Hint   string `json:"hint,omitempty"`
	Fix    *Fix   `json:"fix,omitempty"`
	Data   any    `json:"data,omitempty"` // machine-readable facts for scripts, such as versions
}

// Fix is a change setup makes after the user agrees. Run writes its progress to w.
type Fix struct {
	Action string                                       `json:"action"` // e.g. "Install the backend"
	Run    func(ctx context.Context, w io.Writer) error `json:"-"`
}

// Checks returns the tool's own checks. Setup calls it again after making fixes.
type Checks func(ctx context.Context) []Check

// Tool describes the server the commands set up.
type Tool struct {
	Name    string   // server name in client configs, e.g. peek or wbs2
	Invoke  string   // how users run the tool, in help and hints, e.g. "wbs -p dev"; empty means Name
	Command string   // executable that clients launch
	Launch  []string // its arguments, e.g. ["mcp"]
	Catalog []byte   // clients.json; nil uses mcpkit.Catalog
	Checks  Checks   // the tool's own (engine) checks; nil for none
	// Removals lists what uninstall can undo of the engine: a check that is not ok has
	// a Fix that removes something setup installed, or a Hint for what only the user
	// can undo; ok means nothing is left. nil for nothing to undo.
	Removals Checks
	// For update: this build's version, the GitHub "owner/repo" of its releases (empty
	// for a local build, which update leaves alone), and the release files' name
	// (NAME-<os>-<arch>; empty means Name).
	Version, Release, Asset string
}

// Report is what Doctor and Setup print, as text or with --json.
type Report struct {
	Checks   []Check  `json:"checks"`
	Planned  []string `json:"planned,omitempty"`  // --dry-run: fixes setup would make
	Fixed    []string `json:"fixed,omitempty"`    // fixes made
	Declined []string `json:"declined,omitempty"` // fixes the user turned down
	Failed   []string `json:"failed,omitempty"`   // fixes that returned an error
	Exit     int      `json:"exit"`
}

// Scopes of setup and uninstall: the tool's own checks, or its MCP registration.
const (
	ScopeEngine = "engine"
	ScopeMCP    = "mcp"
)

type options struct {
	dryRun, yes, json, offline, list, print bool
	scope                                   string // "" for both, ScopeEngine or ScopeMCP
	clients                                 []string
}

func (o options) engine() bool { return o.scope != ScopeMCP }
func (o options) mcp() bool    { return o.scope != ScopeEngine }

// parse reads the arguments of doctor, setup or uninstall (cmd).
func parse(tool string, args []string, cmd string, out, errw io.Writer) (opt options, done bool, code int) {
	usage := map[string]string{"setup": mcpkit.SetupUsage, "uninstall": mcpkit.UninstallUsage}[cmd]
	if cmd == "doctor" {
		// Go tools take no SCOPE (vba's APP is Python-only).
		usage = strings.NewReplacer("SCOPELINE\n", "", "SCOPE ", "").Replace(mcpkit.DoctorUsage)
	}
	bad := func(format string, a ...any) (options, bool, int) {
		fmt.Fprintf(errw, "%s: %s; see %s %s --help\n", tool, fmt.Sprintf(format, a...), tool, cmd)
		return opt, true, ExitUsage
	}
	setup, change := cmd == "setup", cmd != "doctor"
	for i, a := range args {
		switch {
		case a == "-h" || a == "--help" || a == "help":
			fmt.Fprint(out, strings.ReplaceAll(usage, "TOOL", tool))
			return opt, true, ExitOK
		case a == "--json" && cmd != "uninstall":
			opt.json = true
		case change && a == "--dry-run":
			opt.dryRun = true
		case change && (a == "-y" || a == "--yes"):
			opt.yes = true
		case change && a == "--offline":
			opt.offline = true
		case setup && a == "--list":
			opt.list = true
		case setup && a == "--print":
			opt.print = true
		case change && i == 0 && (a == ScopeEngine || a == ScopeMCP):
			opt.scope = a
		case change && !strings.HasPrefix(a, "-"):
			opt.clients = append(opt.clients, a)
		default:
			return bad("unknown argument %q", a)
		}
	}
	switch {
	case !opt.mcp() && (len(opt.clients) > 0 || opt.list || opt.print):
		return bad("CLIENT, --list and --print are for the MCP apps, not engine")
	case opt.list && (opt.print || len(opt.clients) > 0 || opt.yes || opt.dryRun):
		return bad("--list takes no CLIENT, --print, --yes or --dry-run")
	case opt.print && (opt.yes || opt.dryRun):
		return bad("--print takes no --yes or --dry-run")
	}
	return opt, false, 0
}

// registrationName is the name of the MCP registration check in every report.
const registrationName = "MCP registration"

// checks combines the tool's checks with MCP registration, as the scope selects. Only
// the first registration lookup may use the network; later ones use the refreshed cache.
func (t Tool) checks(opt options, notice io.Writer) Checks {
	offline := opt.offline
	return func(ctx context.Context) []Check {
		var list []Check
		if t.Checks != nil && opt.engine() {
			list = t.Checks(ctx)
		}
		if opt.mcp() {
			list = append(list, t.registration(ctx, opt.clients, offline, notice))
			offline = true
		}
		return list
	}
}

func (t Tool) invoke() string {
	if t.Invoke != "" {
		return t.Invoke
	}
	return t.Name
}

func (t Tool) catalog() []byte {
	if t.Catalog == nil {
		return mcpkit.Catalog
	}
	return t.Catalog
}

// Report runs the doctor checks without printing, for a tool's MCP doctor tool.
func (t Tool) Report(ctx context.Context, notice io.Writer) Report {
	rep := Report{Checks: t.checks(options{offline: true}, notice)(ctx), Exit: ExitOK}
	for _, c := range rep.Checks {
		if c.Status == Fail {
			rep.Exit = ExitFailed
		}
	}
	return rep
}

// Doctor runs "TOOL doctor ARGS" and returns its exit status.
func (t Tool) Doctor(ctx context.Context, args []string, out, errw io.Writer) int {
	opt, done, code := parse(t.invoke(), args, "doctor", out, errw)
	if done {
		return code
	}
	rep := t.Report(ctx, errw)
	t.print(out, rep, opt.json, "doctor")
	return rep.Exit
}

// Setup runs "TOOL setup ARGS" and returns its exit status: the engine's fixes, then
// the MCP apps. Without --yes it asks before each fix and lets the user choose among
// the detected apps. Questions go to errw and are answered from in; an empty line
// accepts, end of input declines.
func (t Tool) Setup(ctx context.Context, args []string, in io.Reader, out, errw io.Writer) int {
	opt, done, code := parse(t.invoke(), args, "setup", out, errw)
	if done {
		return code
	}
	reader := bufio.NewReader(in)
	if opt.list || opt.print {
		flags := append([]string{}, opt.clients...)
		if opt.list {
			flags = append(flags, "--list")
		}
		if opt.print {
			flags = append(flags, "--print")
		}
		if opt.offline {
			flags = append(flags, "--offline")
		}
		if err := register.Run(ctx, t.Name, t.Command, t.Launch, flags, t.catalog(), reader, out, errw); err != nil {
			fmt.Fprintf(errw, "%s: %v\n", t.invoke(), err)
			return ExitFailed
		}
		return ExitOK
	}
	run := t.checks(opt, errw)
	rep := Report{Checks: run(ctx)}
	// The wizard lets the user choose among the detected apps instead of offering one fix for all.
	choose := opt.mcp() && !opt.yes && !opt.dryRun && len(opt.clients) == 0
	var skip func(Check) bool
	if choose {
		skip = func(c Check) bool { return c.Name == registrationName }
	}
	ran := apply(ctx, &rep, opt, reader, errw, skip)
	before := detail(rep.Checks, registrationName)
	if choose {
		fmt.Fprintln(errw)
		if err := register.Run(ctx, t.Name, t.Command, t.Launch, []string{"--offline"}, t.catalog(), reader, errw, errw); err != nil {
			rep.Failed = append(rep.Failed, fmt.Sprintf("Register %s: %v", t.Name, err))
		}
		ran = true
	}
	if ran {
		fmt.Fprintln(errw, "Checking again…")
		rep.Checks = run(ctx)
	}
	if after := detail(rep.Checks, registrationName); choose && after != before {
		rep.Fixed = append(rep.Fixed, fmt.Sprintf("Register %s: %s", t.Name, after))
	}
	t.finish(out, &rep, opt, "setup")
	return rep.Exit
}

// Uninstall runs "TOOL uninstall ARGS" and returns its exit status: the MCP apps
// first, then what setup installed for the engine (Tool.Removals).
func (t Tool) Uninstall(ctx context.Context, args []string, in io.Reader, out, errw io.Writer) int {
	opt, done, code := parse(t.invoke(), args, "uninstall", out, errw)
	if done {
		return code
	}
	reader := bufio.NewReader(in)
	failed := false
	if opt.mcp() {
		flags := append([]string{}, opt.clients...)
		if (opt.yes || opt.dryRun) && len(opt.clients) == 0 {
			flags = append(flags, "--all")
		}
		if opt.dryRun {
			flags = append(flags, "--dry-run")
		}
		if opt.offline {
			flags = append(flags, "--offline")
		}
		if err := register.Remove(ctx, t.Name, flags, t.catalog(), reader, out, errw); err != nil {
			fmt.Fprintf(errw, "%s: %v\n", t.invoke(), err)
			failed = true
		}
	}
	if opt.engine() && t.Removals != nil {
		if opt.mcp() {
			fmt.Fprintln(out)
		}
		rep := Report{Checks: t.Removals(ctx)}
		if apply(ctx, &rep, opt, reader, errw, nil) {
			fmt.Fprintln(errw, "Checking again…")
			rep.Checks = t.Removals(ctx)
		}
		t.finish(out, &rep, opt, "uninstall")
		if rep.Exit != ExitOK && !failed {
			return rep.Exit
		}
	}
	if failed {
		return ExitFailed
	}
	return ExitOK
}

// apply offers the fix of every check that is not ok, unless skip says otherwise: it
// plans them on a dry run, asks unless --yes, and records the outcome in rep. It
// reports whether any fix ran, so the caller checks again.
func apply(ctx context.Context, rep *Report, opt options, reader *bufio.Reader, errw io.Writer, skip func(Check) bool) (ran bool) {
	for _, c := range rep.Checks {
		if c.Fix == nil || c.Status == OK || c.Status == Info || skip != nil && skip(c) {
			continue
		}
		action := c.Fix.Action
		switch {
		case opt.dryRun:
			rep.Planned = append(rep.Planned, action)
			continue
		case !opt.yes && !ask(reader, errw, action):
			rep.Declined = append(rep.Declined, action)
			continue
		}
		ran = true
		fmt.Fprintf(errw, "%s…\n", action)
		if err := c.Fix.Run(ctx, errw); err != nil {
			rep.Failed = append(rep.Failed, fmt.Sprintf("%s: %v", action, err))
		} else {
			rep.Fixed = append(rep.Fixed, action)
		}
	}
	return ran
}

// detail is the detail of the named check, or "" when the report has none.
func detail(checks []Check, name string) string {
	for _, c := range checks {
		if c.Name == name {
			return c.Detail
		}
	}
	return ""
}

// finish sets rep.Exit and prints the report.
func (t Tool) finish(out io.Writer, rep *Report, opt options, mode string) {
	rep.Exit = ExitOK
	for _, c := range rep.Checks {
		if c.Status == Fail || opt.dryRun && c.Fix != nil && c.Status == Warn {
			rep.Exit = ExitRemaining
		}
	}
	if len(rep.Failed) > 0 {
		rep.Exit = ExitFailed
	}
	t.print(out, *rep, opt.json, mode)
}

func ask(r *bufio.Reader, w io.Writer, action string) bool {
	fmt.Fprintf(w, "%s? [Y/n] ", action)
	line, err := r.ReadString('\n')
	if err != nil && line == "" {
		fmt.Fprintln(w)
		return false
	}
	answer := strings.ToLower(strings.TrimSpace(line))
	return answer == "" || answer == "y" || answer == "yes"
}

func (t Tool) print(w io.Writer, rep Report, asJSON bool, mode string) {
	if asJSON {
		b, _ := json.MarshalIndent(rep, "", "  ")
		fmt.Fprintln(w, string(b))
		return
	}
	planned := map[string]bool{}
	for _, a := range rep.Planned {
		planned[a] = true
	}
	shown := map[string]bool{} // print each next step once
	var passed, needs, fixable int
	for _, c := range rep.Checks {
		fmt.Fprintf(w, "[%-4s] %s", c.Status, c.Name)
		if c.Detail != "" {
			fmt.Fprintf(w, ": %s", c.Detail)
		}
		fmt.Fprintln(w)
		if c.Status == OK || c.Status == Info {
			passed++
			continue
		}
		if c.Fix != nil {
			fixable++
			verb := "fix: "
			if planned[c.Fix.Action] {
				verb = "would:"
			}
			fmt.Fprintf(w, "       %s %s\n", verb, c.Fix.Action)
		}
		if c.Hint != "" {
			if shown[c.Hint] {
				fmt.Fprintln(w, "       next: (as above)")
			} else {
				shown[c.Hint] = true
				fmt.Fprintf(w, "       next: %s\n", c.Hint)
			}
		}
		if c.Status == Fail {
			needs++
		}
	}
	done := "Fixed"
	if mode == "uninstall" {
		done = "Removed"
	}
	for _, line := range []struct {
		label string
		items []string
	}{{done, rep.Fixed}, {"Declined", rep.Declined}, {"Failed", rep.Failed}} {
		for _, item := range line.items {
			fmt.Fprintf(w, "%s: %s\n", line.label, item)
		}
	}
	switch {
	case mode == "doctor" && fixable > 0:
		fmt.Fprintf(w, "\n%s setup can fix %d of these.\n", t.invoke(), fixable)
	case mode == "doctor":
	case len(rep.Planned) > 0:
		fmt.Fprintf(w, "\nDry run: %d change(s) planned, nothing changed.\n", len(rep.Planned))
	case mode == "uninstall":
		fmt.Fprintf(w, "\n%d removed, %d need(s) you.\n", len(rep.Fixed), needs)
	default:
		fmt.Fprintf(w, "\n%d passed, %d fixed, %d need(s) you.\n", passed, len(rep.Fixed), needs)
	}
}
