"""TOOL doctor and TOOL setup for Python MCP tools: the Go setup package's contract.

Run the tool's checks plus MCP registration, offer each available fix, check again,
and report what passed, what was fixed and what still needs the user.
"""
import contextlib
from dataclasses import dataclass
import json
from pathlib import Path
import sys
from typing import Any, Callable

from . import RegistrationError
from .cli import add, lookup, remove

OK, WARN, FAIL, INFO = "ok", "warn", "fail", "info"
EXIT_OK, EXIT_FAILED, EXIT_USAGE, EXIT_REMAINING = 0, 1, 2, 3
HERE = Path(__file__).parent
CATALOG = HERE / "clients.json"     # present in a vendored copy; tests pass their own


@dataclass
class Fix:
    """A change setup makes after the user agrees. run(stream) writes progress there and raises on failure."""
    action: str
    run: Callable[[Any], None]


@dataclass
class Check:
    """One report line. hint is the user's next step when not ok; fix is what setup can do itself."""
    name: str
    status: str
    detail: str = ""
    hint: str = ""
    fix: Fix | None = None
    data: Any = None

    def as_json(self):
        result = {"name": self.name, "status": self.status}
        for key in ("detail", "hint"):
            if getattr(self, key):
                result[key] = getattr(self, key)
        if self.fix:
            result["fix"] = {"action": self.fix.action}
        if self.data is not None:
            result["data"] = self.data
        return result


def usage(name, tool, scope=None):
    """The shared help text. scope is (word, description) for a doctor that takes one, such as vba's APP."""
    text = (HERE / "usage" / f"{name}.txt").read_text(encoding="utf-8")
    if scope:
        text = text.replace("SCOPE ", f"[{scope[0]}] ").replace("SCOPELINE", f"    {scope[0]:<10}  {scope[1]}")
    else:
        text = text.replace("SCOPELINE\n", "").replace("SCOPE ", "")
    return text.replace("TOOL", tool)


class Tool:
    """The server that doctor and setup check and register.

    checks(scope) returns the tool's own checks; scope is None or what the caller passed to doctor.
    """

    def __init__(self, name, launch, checks=None, catalog=None, scope_help=None, invoke=None):
        self.name, self.launch = name, list(launch)
        self.invoke = invoke or name        # how users run the tool, in help and hints
        self.own = checks
        self.catalog = Path(catalog or CATALOG)
        self.scope_help = scope_help

    def _checks(self, scope, clients=(), no_mcp=False, offline=True, notice=None):
        # Only the first registration lookup may use the network; later ones use the refreshed cache.
        state = {"offline": offline}
        notice = notice or sys.stderr

        def run():
            result = list(self.own(scope)) if self.own else []
            if not no_mcp:
                with contextlib.redirect_stdout(notice), contextlib.redirect_stderr(notice):
                    result.append(self.registration(list(clients), state["offline"]))
                state["offline"] = True
            return result
        return run

    def handle(self, args, stdin=None, out=None, err=None):
        """Run the commands every tool shares when args name one: doctor, setup, mcp add and mcp remove,
        and their help (help doctor is doctor --help, help mcp add is mcp add --help). Returns the exit
        status, or None for any other args, which the tool handles itself; mcp alone, which serves MCP,
        is the tool's own. A doctor that takes a scope, such as vba's APP, is the tool's to parse first."""
        stdin, out, err = stdin or sys.stdin, out or sys.stdout, err or sys.stderr
        args = list(args)
        if args[:1] == ["help"] and len(args) > 1:
            if args[1:] in (["doctor"], ["setup"]):
                args = [args[1], "--help"]
            elif args[1:] in (["mcp", "add"], ["mcp", "remove"]):
                args = ["mcp", args[2], "--help"]
            else:
                return None
        if args[:1] == ["doctor"]:
            return self.doctor(args[1:], out=out, err=err)
        if args[:1] == ["setup"]:
            return self.setup(args[1:], stdin, out, err)
        if args[:2] in (["mcp", "add"], ["mcp", "remove"]):
            try:
                with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err), _stdin(stdin):
                    if args[1] == "add":
                        return add(self.name, self.launch, args[2:], self.catalog)
                    return remove(self.name, args[2:], self.catalog)
            except RegistrationError as exc:
                print(f"{self.invoke}: {exc}", file=err)
                return EXIT_FAILED
        return None

    def report(self, scope=None, notice=None):
        """The doctor report as JSON-ready data, without printing: for a tool's MCP doctor tool."""
        return self._report(scope, notice)[0]

    def _report(self, scope, notice):
        checks = self._checks(scope, notice=notice)()
        return {"checks": [c.as_json() for c in checks],
                "exit": EXIT_FAILED if any(c.status == FAIL for c in checks) else EXIT_OK}, checks

    def doctor(self, args, scope=None, out=None, err=None):
        """Run TOOL doctor ARGS; scope comes from the caller's own parsing. Returns the exit status.
        Streams default to sys.stdout and sys.stderr as they are at the call (also when redirected)."""
        out, err = out or sys.stdout, err or sys.stderr
        json_out = False
        for a in args:
            if a in ("-h", "--help", "help"):
                print(usage("doctor", self.invoke, self.scope_help), end="", file=out)
                return EXIT_OK
            if a != "--json":
                print(f"{self.name}: unknown argument {a!r}; see {self.invoke} doctor --help", file=err)
                return EXIT_USAGE
            json_out = True
        report, checks = self._report(scope, err)
        self._print(out, report, checks, json_out, setup=False)
        return report["exit"]

    def setup(self, args, stdin=None, out=None, err=None):
        """Run TOOL setup ARGS. Questions go to err and are answered from stdin:
        an empty line accepts, end of input declines. Returns the exit status."""
        stdin, out, err = stdin or sys.stdin, out or sys.stdout, err or sys.stderr
        flags = {"--dry-run": False, "--json": False, "--no-mcp": False, "--offline": False, "--yes": False}
        clients = []
        for a in args:
            if a in ("-h", "--help", "help"):
                print(usage("setup", self.invoke), end="", file=out)
                return EXIT_OK
            if a == "-y":
                a = "--yes"
            if a in flags:
                flags[a] = True
            elif not a.startswith("-"):
                clients.append(a)
            else:
                print(f"{self.name}: unknown argument {a!r}; see {self.invoke} setup --help", file=err)
                return EXIT_USAGE
        if flags["--no-mcp"] and clients:
            print(f"{self.name}: choose CLIENT or --no-mcp", file=err)
            return EXIT_USAGE
        run = self._checks(None, clients, flags["--no-mcp"], flags["--offline"], err)
        checks = run()
        report = {"planned": [], "fixed": [], "declined": [], "failed": []}
        ran = False
        for c in checks:
            if c.fix is None or c.status in (OK, INFO):
                continue
            action = c.fix.action
            if flags["--dry-run"]:
                report["planned"].append(action)
                continue
            if not flags["--yes"] and not ask(stdin, err, action):
                report["declined"].append(action)
                continue
            ran = True
            print(f"{action}…", file=err)
            try:
                c.fix.run(err)
                report["fixed"].append(action)
            except Exception as exc:        # a fix reports any failure; setup goes on with the rest
                report["failed"].append(f"{action}: {exc}")
        if ran:
            print("Checking again…", file=err)
            checks = run()
        code = EXIT_OK
        if any(c.status == FAIL or (flags["--dry-run"] and c.fix and c.status == WARN) for c in checks):
            code = EXIT_REMAINING
        if report["failed"]:
            code = EXIT_FAILED
        report = {"checks": [c.as_json() for c in checks], **{k: v for k, v in report.items() if v}, "exit": code}
        self._print(out, report, checks, flags["--json"], setup=True)
        return code

    def registration(self, clients, offline):
        """Check the entry in the given apps, or every detected one, and offer to add the missing ones.
        Entries that launch something else are reported, never replaced here."""
        name, invoke = self.name, self.invoke
        check = Check("MCP registration", OK)
        try:
            apps = lookup(name, self.launch, self.catalog, offline)
        except Exception as exc:            # an unreadable catalog leaves manual setup
            check.status, check.detail = FAIL, str(exc)
            check.hint = f"{invoke} mcp add --print shows the entry to add by hand"
            return check
        by_id = {a["id"]: a for a in apps}
        want = [a for a in apps if a["detected"]] if not clients else [by_id[c] for c in clients if c in by_id]
        unknown = [c for c in clients if c not in by_id]
        if not want and not unknown:
            check.status, check.detail = WARN, "no supported app detected"
            check.hint = f"{invoke} mcp add --list shows the supported apps; {invoke} mcp add --print the entry to add by hand"
            return check
        groups = {"configured": [], "missing": [], "different": [], "unreadable": []}
        hints = []
        for a in want:
            if a["state"] == "configured":
                groups["configured"].append(a["id"])
            elif a["state"] == "available":
                groups["missing"].append(a["id"])
            elif a["state"].startswith("different "):
                groups["different"].append(a["id"])
                hints.append(f"{invoke} mcp add {a['id']} shows the existing entry ({a['state']}) and asks before replacing it")
            else:
                groups["unreadable"].append(a["id"])
                hints.append(f"fix or check {a['path']}, then run setup again")
        if unknown:
            hints.append(f"{invoke} mcp add --list shows the app names")
        parts = [f"{label} {', '.join(ids)}" for label, ids in (
            ("registered in", groups["configured"]), ("not registered in", groups["missing"]),
            ("different entry in", groups["different"]), ("can't read the config of", groups["unreadable"]),
            ("unknown app", unknown)) if ids]
        check.detail, check.hint = "; ".join(parts), "; ".join(hints)
        if groups["missing"] or groups["different"] or groups["unreadable"] or unknown:
            check.status = FAIL
        missing = groups["missing"]
        if missing:
            def register(stream):
                with contextlib.redirect_stdout(stream), contextlib.redirect_stderr(stream):
                    if add(name, self.launch, [*missing, "--offline"], self.catalog):
                        raise RuntimeError("registration failed")
            check.fix = Fix(f"Register {name} in {', '.join(missing)}", register)
        return check

    def _print(self, out, report, checks, json_out, setup):
        if json_out:
            print(json.dumps(report, indent=2, ensure_ascii=False), file=out)
            return
        planned = set(report.get("planned", []))
        shown, passed, needs, fixable = set(), 0, 0, 0
        for c in checks:
            print(f"[{c.status:<4}] {c.name}" + (f": {c.detail}" if c.detail else ""), file=out)
            if c.status in (OK, INFO):
                passed += 1
                continue
            if c.fix:
                fixable += 1
                verb = "would:" if c.fix.action in planned else "fix: "
                print(f"       {verb} {c.fix.action}", file=out)
            if c.hint:
                print("       next: (as above)" if c.hint in shown else f"       next: {c.hint}", file=out)
                shown.add(c.hint)
            if c.status == FAIL:
                needs += 1
        for label, key in (("Fixed", "fixed"), ("Declined", "declined"), ("Failed", "failed")):
            for item in report.get(key, []):
                print(f"{label}: {item}", file=out)
        if not setup and fixable:
            print(f"\n{self.invoke} setup can fix {fixable} of these.", file=out)
        elif setup and planned:
            print(f"\nDry run: {len(planned)} fix(es) planned, nothing changed.", file=out)
        elif setup:
            print(f"\n{passed} passed, {len(report.get('fixed', []))} fixed, {needs} need(s) you.", file=out)


@contextlib.contextmanager
def _stdin(stream):
    """Questions of mcp add and mcp remove read sys.stdin: point it at the caller's stream meanwhile."""
    saved, sys.stdin = sys.stdin, stream
    try:
        yield
    finally:
        sys.stdin = saved


def ask(stdin, err, action):
    print(f"{action}? [Y/n] ", end="", file=err, flush=True)
    line = stdin.readline()
    if not line:
        print(file=err)
        return False
    return line.strip().lower() in ("", "y", "yes")
