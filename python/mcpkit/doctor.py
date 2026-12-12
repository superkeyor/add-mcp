"""TOOL doctor, TOOL setup and TOOL uninstall for Python MCP tools: the Go setup package's contract.

Run the tool's (engine) checks plus MCP registration, offer each available fix, check again,
and report what passed, what was fixed and what still needs the user; uninstall removes the
MCP entries and undoes what setup installed.
"""
import contextlib
from dataclasses import dataclass
import json
from pathlib import Path
import shutil
import subprocess
import sys
import urllib.request
from typing import Any, Callable

from . import RegistrationError
from .cli import add, lookup, remove

OK, WARN, FAIL, INFO = "ok", "warn", "fail", "info"
ENGINE, MCP = "engine", "mcp"               # scopes of setup and uninstall
REGISTRATION = "MCP registration"           # the name of the registration check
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
    """The server that doctor, setup and uninstall check, register and remove.

    checks(scope) returns the tool's own (engine) checks; scope is None or what the caller passed to doctor.
    removals() lists what uninstall can undo of the engine: a check that is not ok has a fix that removes
    something setup installed, or a hint for what only the user can undo; ok means nothing is left.
    """

    def __init__(self, name, launch, checks=None, catalog=None, scope_help=None, invoke=None, removals=None,
                 package=None, version=""):
        self.name, self.launch = name, list(launch)
        self.package, self.version = package, version     # for update: the PyPI project and this version
        self.invoke = invoke or name        # how users run the tool, in help and hints
        self.own = checks
        self.removals = removals
        self.catalog = Path(catalog or CATALOG)
        self.scope_help = scope_help

    def _checks(self, scope, clients=(), which=None, offline=True, notice=None):
        # Only the first registration lookup may use the network; later ones use the refreshed cache.
        state = {"offline": offline}
        notice = notice or sys.stderr

        def run():
            result = list(self.own(scope)) if self.own and which != MCP else []
            if which != ENGINE:
                with contextlib.redirect_stdout(notice), contextlib.redirect_stderr(notice):
                    result.append(self.registration(list(clients), state["offline"]))
                state["offline"] = True
            return result
        return run

    def handle(self, args, stdin=None, out=None, err=None):
        """Run the commands every tool shares when args name one: doctor, setup (alias install), uninstall
        and update, and their help (help doctor is doctor --help). The retired mcp add and mcp remove end
        with a usage error that names their replacement. Returns the exit status, or None for any other
        args, which the tool handles itself; mcp alone, which serves MCP, is the tool's own. A doctor that
        takes a scope, such as vba's APP, is the tool's to parse first."""
        stdin, out, err = stdin or sys.stdin, out or sys.stdout, err or sys.stderr
        args = list(args)
        shared = ("doctor", "setup", "install", "uninstall", "update")
        if args[:1] == ["help"] and len(args) > 1:
            if len(args) == 2 and args[1] in shared:
                args = [args[1], "--help"]
            elif args[1:] in (["mcp", "add"], ["mcp", "remove"]):
                args = args[1:]
            else:
                return None
        if args[:1] == ["install"]:
            args[0] = "setup"
        if args[:1] == ["doctor"]:
            return self.doctor(args[1:], out=out, err=err)
        if args[:1] == ["setup"]:
            return self.setup(args[1:], stdin, out, err)
        if args[:1] == ["uninstall"]:
            return self.uninstall(args[1:], stdin, out, err)
        if args[:1] == ["update"]:
            return self.update(args[1:], stdin, out, err)
        if args[:2] in (["mcp", "add"], ["mcp", "remove"]):
            new = {"add": "setup mcp", "remove": "uninstall mcp"}[args[1]]
            print(f"{self.invoke}: mcp {args[1]} is now {self.invoke} {new}; see {self.invoke} {new} --help", file=err)
            return EXIT_USAGE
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
                print(f"{self.invoke}: unknown argument {a!r}; see {self.invoke} doctor --help", file=err)
                return EXIT_USAGE
            json_out = True
        report, checks = self._report(scope, err)
        self._print(out, report, checks, json_out, "doctor")
        return report["exit"]

    def _parse(self, cmd, args, out, err):
        """The options of setup or uninstall, or the exit status when there is nothing more to do."""
        flags = {"--dry-run": False, "--yes": False, "--offline": False}
        if cmd == "setup":
            flags.update({"--json": False, "--list": False, "--print": False})
        scope, clients = None, []

        def bad(message):
            print(f"{self.invoke}: {message}; see {self.invoke} {cmd} --help", file=err)
            return EXIT_USAGE
        for i, a in enumerate(args):
            if a in ("-h", "--help", "help"):
                print(usage(cmd, self.invoke), end="", file=out)
                return EXIT_OK
            a = "--yes" if a == "-y" else a
            if a in flags:
                flags[a] = True
            elif i == 0 and a in (ENGINE, MCP):
                scope = a
            elif not a.startswith("-"):
                clients.append(a)
            else:
                return bad(f"unknown argument {a!r}")
        opt = {k.lstrip("-").replace("-", "_"): v for k, v in flags.items()}
        if scope == ENGINE and (clients or opt.get("list") or opt.get("print")):
            return bad("CLIENT, --list and --print are for the MCP apps, not engine")
        if opt.get("list") and (opt["print"] or clients or opt["yes"] or opt["dry_run"]):
            return bad("--list takes no CLIENT, --print, --yes or --dry-run")
        if opt.get("print") and (opt["yes"] or opt["dry_run"]):
            return bad("--print takes no --yes or --dry-run")
        return {**opt, "scope": scope, "clients": clients}

    def _register(self, cmd, args, stdin, out, err):
        """The app lists of the client catalog (cli.add for setup, cli.remove for uninstall) with these streams; False on failure."""
        try:
            with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err), _stdin(stdin):
                return not (add(self.name, self.launch, args, self.catalog) if cmd == "add"
                            else remove(self.name, args, self.catalog))
        except RegistrationError as exc:
            print(f"{self.invoke}: {exc}", file=err)
            return False

    def setup(self, args, stdin=None, out=None, err=None):
        """Run TOOL setup ARGS: the engine's fixes, then the MCP apps. Without --yes it asks before each fix
        and lets the user choose among the detected apps. Questions go to err and are answered from stdin:
        an empty line accepts, end of input declines. Returns the exit status."""
        stdin, out, err = stdin or sys.stdin, out or sys.stdout, err or sys.stderr
        opt = self._parse("setup", args, out, err)
        if isinstance(opt, int):
            return opt
        if opt["list"] or opt["print"]:
            flags = [*opt["clients"], *(f"--{k}" for k in ("list", "print", "offline") if opt[k])]
            return EXIT_OK if self._register("add", flags, stdin, out, err) else EXIT_FAILED
        run = self._checks(None, opt["clients"], opt["scope"], opt["offline"], err)
        checks = run()
        report = {"planned": [], "fixed": [], "declined": [], "failed": []}
        # The wizard lets the user choose among the detected apps instead of offering one fix for all.
        choose = opt["scope"] != ENGINE and not (opt["yes"] or opt["dry_run"] or opt["clients"])
        ran = _apply(checks, report, opt, stdin, err, skip=REGISTRATION if choose else None)
        before = _detail(checks, REGISTRATION)
        if choose:
            print(file=err)
            if not self._register("add", ["--offline"], stdin, err, err):
                report["failed"].append(f"Register {self.name}: registration failed")
            ran = True
        if ran:
            print("Checking again…", file=err)
            checks = run()
        after = _detail(checks, REGISTRATION)
        if choose and after != before:
            report["fixed"].append(f"Register {self.name}: {after}")
        return self._finish(out, report, checks, opt, "setup")

    def uninstall(self, args, stdin=None, out=None, err=None):
        """Run TOOL uninstall ARGS: the MCP apps first, then what setup installed for the engine
        (removals). Returns the exit status."""
        stdin, out, err = stdin or sys.stdin, out or sys.stdout, err or sys.stderr
        opt = self._parse("uninstall", args, out, err)
        if isinstance(opt, int):
            return opt
        failed = False
        if opt["scope"] != ENGINE:
            flags = list(opt["clients"])
            if (opt["yes"] or opt["dry_run"]) and not flags:
                flags.append("--all")
            flags += [f"--{k.replace('_', '-')}" for k in ("dry_run", "offline") if opt[k]]
            failed = not self._register("remove", flags, stdin, out, err)
        if opt["scope"] != MCP and self.removals:
            if opt["scope"] != ENGINE:
                print(file=out)
            checks = list(self.removals())
            report = {"planned": [], "fixed": [], "declined": [], "failed": []}
            if _apply(checks, report, opt, stdin, err):
                print("Checking again…", file=err)
                checks = list(self.removals())
            code = self._finish(out, report, checks, {**opt, "json": False}, "uninstall")
            if code and not failed:
                return code
        return EXIT_FAILED if failed else EXIT_OK

    def update(self, args, stdin=None, out=None, err=None):
        """Run TOOL update ARGS: upgrade a uv tool install to the newest release on PyPI (uv tool upgrade),
        then run the new version's setup engine --yes. Any other install (uvx, a checkout) is left alone."""
        stdin, out, err = stdin or sys.stdin, out or sys.stdout, err or sys.stderr
        flags = {"--dry-run": False, "--yes": False, "--json": False}
        for a in args:
            if a in ("-h", "--help", "help"):
                print(usage("update", self.invoke), end="", file=out)
                return EXIT_OK
            a = "--yes" if a == "-y" else a
            if a not in flags:
                print(f"{self.invoke}: unknown argument {a!r}; see {self.invoke} update --help", file=err)
                return EXIT_USAGE
            flags[a] = True
        report = {"current": self.version, "updated": False}

        def done(code, note):
            report.update(exit=code, note=note)
            if flags["--json"]:
                print(json.dumps(report, indent=2, ensure_ascii=False), file=out)
            else:
                print(f"{self.invoke}: {note}" if code == EXIT_FAILED else note, file=err if code == EXIT_FAILED else out)
            return code
        name, version = self.name, self.version
        uv = shutil.which("uv")
        if not self.package or not uv_tool(self.package):
            return done(EXIT_OK, f"{name} {version} is not installed as a uv tool, so there is nothing to update here; "
                                 f"install it with: uv tool install {self.package or name}")
        try:
            latest = pypi_version(self.package)
        except Exception as exc:            # network, PyPI or JSON: say so
            return done(EXIT_FAILED, f"PyPI: {exc}")
        report["latest"] = latest
        report["url"] = f"https://pypi.org/project/{self.package}/{latest}/"
        if not newer(latest, version):
            return done(EXIT_OK, f"{name} {version} is up to date (newest release {latest})")
        change = f"{name} {version} → {latest} ({report['url']})"
        if flags["--dry-run"]:
            return done(EXIT_REMAINING, change)
        if not flags["--yes"] and not ask(stdin, err, f"Update {change}"):
            return done(EXIT_OK, f"{name} {version} kept")
        if not uv:
            return done(EXIT_FAILED, "uv is not on PATH")
        ran = subprocess.run([uv, "tool", "upgrade", self.package], stdout=err, stderr=err)
        if ran.returncode:
            return done(EXIT_FAILED, f"uv tool upgrade {self.package} failed (exit {ran.returncode})")
        report["updated"] = True
        print(f"Updated {name} to {latest}. Running MCP servers keep the old version until their app restarts them.",
              file=err)
        # The tool's own interpreter now runs the new version; the words after the name in invoke select the same scope.
        code = subprocess.run([*self.launch[:-1], *self.invoke.split()[1:], "setup", "engine", "--yes"],
                              stdout=err, stderr=err).returncode
        if code:
            return done(code, f"{name} updated to {latest}; {self.invoke} setup engine still needs you (exit {code})")
        return done(EXIT_OK, f"{name} updated to {latest}")

    def _finish(self, out, report, checks, opt, mode):
        code = EXIT_OK
        if any(c.status == FAIL or (opt["dry_run"] and c.fix and c.status == WARN) for c in checks):
            code = EXIT_REMAINING
        if report["failed"]:
            code = EXIT_FAILED
        report = {"checks": [c.as_json() for c in checks], **{k: v for k, v in report.items() if v}, "exit": code}
        self._print(out, report, checks, opt["json"], mode)
        return code

    def registration(self, clients, offline):
        """Check the entry in the given apps, or every detected one, and offer to add the missing ones.
        Entries that launch something else are reported, never replaced here."""
        name, invoke = self.name, self.invoke
        check = Check(REGISTRATION, OK)
        try:
            apps = lookup(name, self.launch, self.catalog, offline)
        except Exception as exc:            # an unreadable catalog leaves manual setup
            check.status, check.detail = FAIL, str(exc)
            check.hint = f"{invoke} setup mcp --print shows the entry to add by hand"
            return check
        by_id = {a["id"]: a for a in apps}
        want = [a for a in apps if a["detected"]] if not clients else [by_id[c] for c in clients if c in by_id]
        unknown = [c for c in clients if c not in by_id]
        if not want and not unknown:
            check.status, check.detail = WARN, "no supported app detected"
            check.hint = f"{invoke} setup mcp --list shows the supported apps; {invoke} setup mcp --print the entry to add by hand"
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
                hints.append(f"{invoke} setup mcp lets you choose {a['id']}, shows its existing entry ({a['state']}) and asks before replacing it")
            else:
                groups["unreadable"].append(a["id"])
                hints.append(f"fix or check {a['path']}, then run setup again")
        if unknown:
            hints.append(f"{invoke} setup mcp --list shows the app names")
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

    def _print(self, out, report, checks, json_out, mode):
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
        done = "Removed" if mode == "uninstall" else "Fixed"
        for label, key in ((done, "fixed"), ("Declined", "declined"), ("Failed", "failed")):
            for item in report.get(key, []):
                print(f"{label}: {item}", file=out)
        if mode == "doctor":
            if fixable:
                print(f"\n{self.invoke} setup can fix {fixable} of these.", file=out)
        elif planned:
            print(f"\nDry run: {len(planned)} change(s) planned, nothing changed.", file=out)
        elif mode == "uninstall":
            print(f"\n{len(report.get('fixed', []))} removed, {needs} need(s) you.", file=out)
        else:
            print(f"\n{passed} passed, {len(report.get('fixed', []))} fixed, {needs} need(s) you.", file=out)


def _apply(checks, report, opt, stdin, err, skip=None):
    """Offer the fix of every check that is not ok (but the one named skip): planned on a dry run, asked
    unless --yes, the outcome recorded in report. Returns whether any fix ran, so the caller checks again."""
    ran = False
    for c in checks:
        if c.fix is None or c.status in (OK, INFO) or c.name == skip:
            continue
        action = c.fix.action
        if opt["dry_run"]:
            report["planned"].append(action)
            continue
        if not opt["yes"] and not ask(stdin, err, action):
            report["declined"].append(action)
            continue
        ran = True
        print(f"{action}…", file=err)
        try:
            c.fix.run(err)
            report["fixed"].append(action)
        except Exception as exc:        # a fix reports any failure; setup goes on with the rest
            report["failed"].append(f"{action}: {exc}")
    return ran


def _detail(checks, name):
    return next((c.detail for c in checks if c.name == name), "")


def uv_tool(package):
    """Whether this interpreter is package's uv tool environment (uv tool install), which uv tool upgrade updates."""
    prefix = Path(sys.prefix)
    return prefix.name == package and prefix.parent.name == "tools" and (prefix / "uv-receipt.toml").is_file()


def pypi_version(package):
    """The newest release of package on PyPI."""
    url = f"https://pypi.org/pypi/{package}/json"
    with urllib.request.urlopen(urllib.request.Request(url, headers={"Accept": "application/json"}), timeout=10) as r:
        return json.load(r)["info"]["version"]


def newer(a, b):
    """Whether version a is newer than b (numeric dotted parts; a version that does not parse is older)."""
    def parse(v):
        try:
            return [int(p) for p in v.lstrip("v").split("+")[0].split("-")[0].split(".")]
        except ValueError:
            return None
    pa, pb = parse(a), parse(b)
    if pa is None:
        return False
    if pb is None:
        return True
    n = max(len(pa), len(pb))
    return pa + [0] * (n - len(pa)) > pb + [0] * (n - len(pb))


@contextlib.contextmanager
def _stdin(stream):
    """Questions of the app lists (cli.add, cli.remove) read sys.stdin: point it at the caller's stream meanwhile."""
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
