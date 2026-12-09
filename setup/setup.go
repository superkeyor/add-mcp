// Package setup gives MCP tools the same doctor and setup commands: run the tool's
// checks plus MCP registration, offer each available fix, check again, and report
// what passed, what was fixed and what still needs the user.
package setup

import (
	"bufio"
	"context"
	"encoding/json"
	"fmt"
	"io"
	"strings"

	"github.com/superkeyor/mcpkit"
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
	Name    string   // server name in client configs, e.g. peek or wbs-dev
	Invoke  string   // how users run the tool, in help and hints, e.g. "wbs -p dev"; empty means Name
	Command string   // executable that clients launch
	Launch  []string // its arguments, e.g. ["mcp"]
	Catalog []byte   // clients.json; nil uses mcpkit.Catalog
	Checks  Checks   // the tool's own checks; nil for none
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

type options struct {
	dryRun, yes, json, noMCP, offline bool
	clients                           []string
}

func parse(tool string, args []string, doctor bool, out, errw io.Writer) (opt options, done bool, code int) {
	usage := mcpkit.SetupUsage
	if doctor {
		// Go tools take no SCOPE (vba's APP is Python-only).
		usage = strings.NewReplacer("SCOPELINE\n", "", "SCOPE ", "").Replace(mcpkit.DoctorUsage)
	}
	for _, a := range args {
		switch {
		case a == "-h" || a == "--help" || a == "help":
			fmt.Fprint(out, strings.ReplaceAll(usage, "TOOL", tool))
			return opt, true, ExitOK
		case a == "--json":
			opt.json = true
		case !doctor && a == "--dry-run":
			opt.dryRun = true
		case !doctor && (a == "-y" || a == "--yes"):
			opt.yes = true
		case !doctor && a == "--no-mcp":
			opt.noMCP = true
		case !doctor && a == "--offline":
			opt.offline = true
		case !doctor && !strings.HasPrefix(a, "-"):
			opt.clients = append(opt.clients, a)
		default:
			fmt.Fprintf(errw, "%s: unknown argument %q; see %s %s --help\n", tool, a, tool, map[bool]string{true: "doctor", false: "setup"}[doctor])
			return opt, true, ExitUsage
		}
	}
	if opt.noMCP && len(opt.clients) > 0 {
		fmt.Fprintf(errw, "%s: choose CLIENT or --no-mcp\n", tool)
		return opt, true, ExitUsage
	}
	return opt, false, 0
}

// checks combines the tool's checks with MCP registration. Only the first
// registration lookup may use the network; later ones use the refreshed cache.
func (t Tool) checks(opt options, notice io.Writer) Checks {
	offline := opt.offline
	return func(ctx context.Context) []Check {
		var list []Check
		if t.Checks != nil {
			list = t.Checks(ctx)
		}
		if !opt.noMCP {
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
	opt, done, code := parse(t.invoke(), args, true, out, errw)
	if done {
		return code
	}
	rep := t.Report(ctx, errw)
	t.print(out, rep, opt.json, false)
	return rep.Exit
}

// Setup runs "TOOL setup ARGS" and returns its exit status. Questions go to errw
// and are answered from in; an empty line accepts, end of input declines.
func (t Tool) Setup(ctx context.Context, args []string, in io.Reader, out, errw io.Writer) int {
	opt, done, code := parse(t.invoke(), args, false, out, errw)
	if done {
		return code
	}
	run := t.checks(opt, errw)
	rep := Report{Checks: run(ctx)}
	reader := bufio.NewReader(in)
	ran := false
	for _, c := range rep.Checks {
		if c.Fix == nil || c.Status == OK || c.Status == Info {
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
	if ran {
		fmt.Fprintln(errw, "Checking again…")
		rep.Checks = run(ctx)
	}
	rep.Exit = ExitOK
	for _, c := range rep.Checks {
		if c.Status == Fail || opt.dryRun && c.Fix != nil && c.Status == Warn {
			rep.Exit = ExitRemaining
		}
	}
	if len(rep.Failed) > 0 {
		rep.Exit = ExitFailed
	}
	t.print(out, rep, opt.json, true)
	return rep.Exit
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

func (t Tool) print(w io.Writer, rep Report, asJSON, setup bool) {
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
	for _, line := range []struct {
		label string
		items []string
	}{{"Fixed", rep.Fixed}, {"Declined", rep.Declined}, {"Failed", rep.Failed}} {
		for _, item := range line.items {
			fmt.Fprintf(w, "%s: %s\n", line.label, item)
		}
	}
	switch {
	case !setup && fixable > 0:
		fmt.Fprintf(w, "\n%s setup can fix %d of these.\n", t.invoke(), fixable)
	case setup && len(rep.Planned) > 0:
		fmt.Fprintf(w, "\nDry run: %d fix(es) planned, nothing changed.\n", len(rep.Planned))
	case setup:
		fmt.Fprintf(w, "\n%d passed, %d fixed, %d need(s) you.\n", passed, len(rep.Fixed), needs)
	}
}
