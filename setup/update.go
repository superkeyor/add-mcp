package setup

import (
	"bufio"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"os/exec"
	"strings"

	"github.com/superkeyor/mcpkit"
	"github.com/superkeyor/mcpkit/update"
)

// executable is the file update replaces; tests point it elsewhere.
var executable = update.Executable

// UpdateReport is what update prints with --json.
type UpdateReport struct {
	Current string `json:"current"`
	Latest  string `json:"latest,omitempty"`
	URL     string `json:"url,omitempty"`
	Updated bool   `json:"updated"`
	Note    string `json:"note,omitempty"`
	Exit    int    `json:"exit"`
}

// Update runs "TOOL update ARGS": it moves the executable to the newest release of
// t.Release, then runs the new executable's "setup engine --yes". A local build (no
// Release) is left alone.
func (t Tool) Update(ctx context.Context, args []string, in io.Reader, out, errw io.Writer) int {
	inv := t.invoke()
	var dryRun, yes, asJSON bool
	for _, a := range args {
		switch a {
		case "-h", "--help", "help":
			fmt.Fprint(out, strings.ReplaceAll(mcpkit.UpdateUsage, "TOOL", inv))
			return ExitOK
		case "--dry-run":
			dryRun = true
		case "-y", "--yes":
			yes = true
		case "--json":
			asJSON = true
		default:
			fmt.Fprintf(errw, "%s: unknown argument %q; see %s update --help\n", inv, a, inv)
			return ExitUsage
		}
	}
	rep := UpdateReport{Current: t.Version}
	done := func(code int, format string, a ...any) int {
		rep.Exit, rep.Note = code, fmt.Sprintf(format, a...)
		if asJSON {
			b, _ := json.MarshalIndent(rep, "", "  ")
			fmt.Fprintln(out, string(b))
		} else if code == ExitFailed {
			fmt.Fprintf(errw, "%s: %s\n", inv, rep.Note)
		} else {
			fmt.Fprintln(out, rep.Note)
		}
		return code
	}
	if t.Release == "" {
		return done(ExitOK, "%s %s is a local build with no published releases; update it by rebuilding (./build.sh)", t.Name, t.Version)
	}
	src := update.Source{Repo: t.Release, Token: update.TokenFromEnv()}
	rel, err := src.Latest(ctx)
	if err != nil {
		return done(ExitFailed, "%v", err)
	}
	rep.Latest, rep.URL = rel.Version(), rel.Page
	if !update.Newer(rel.Version(), t.Version) {
		return done(ExitOK, "%s %s is up to date (newest release %s)", t.Name, t.Version, rel.Version())
	}
	if dryRun {
		return done(ExitRemaining, "%s %s → %s (%s)", t.Name, t.Version, rel.Version(), rel.Page)
	}
	if !yes && !ask(bufio.NewReader(in), errw, fmt.Sprintf("Update %s %s → %s (%s)", t.Name, t.Version, rel.Version(), rel.Page)) {
		return done(ExitOK, "%s %s kept", t.Name, t.Version)
	}
	name := t.Asset
	if name == "" {
		name = t.Name
	}
	asset, err := rel.Asset(update.AssetName(name))
	if err != nil {
		return done(ExitFailed, "%v", err)
	}
	fmt.Fprintf(errw, "Downloading %s %s…\n", asset.Name, rel.Tag)
	data, err := src.Download(ctx, rel, asset)
	if err != nil {
		return done(ExitFailed, "%v", err)
	}
	exe, err := executable()
	if err == nil {
		err = update.Replace(exe, data)
	}
	if err != nil {
		return done(ExitFailed, "%v", err)
	}
	rep.Updated = true
	fmt.Fprintf(errw, "Updated %s to %s (%s). Running MCP servers keep the old version until their app restarts them.\n", t.Name, rel.Version(), exe)
	// The new executable brings its engine in line; the words after the name in Invoke
	// (such as wbs's -p dev) select the same channel.
	words := strings.Fields(inv)
	cmd := exec.CommandContext(ctx, exe, append(words[1:], "setup", "engine", "--yes")...)
	cmd.Stdout, cmd.Stderr = errw, errw
	code := ExitOK
	if err := cmd.Run(); err != nil {
		var exit *exec.ExitError
		if !errors.As(err, &exit) {
			return done(ExitFailed, "updated, but %s setup engine did not run: %v", inv, err)
		}
		code = exit.ExitCode()
	}
	if code != ExitOK {
		return done(code, "%s updated to %s; %s setup engine still needs you (exit %d)", t.Name, rel.Version(), inv, code)
	}
	return done(ExitOK, "%s updated to %s", t.Name, rel.Version())
}
