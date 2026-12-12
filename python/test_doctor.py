import io
import json
import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from mcpkit.doctor import (Check, Fix, Tool, FAIL, OK, WARN, EXIT_OK, EXIT_FAILED, EXIT_USAGE, EXIT_REMAINING,
                           usage)

BUNDLE = Path(__file__).resolve().parents[1] / "clients.json"


class DoctorTest(unittest.TestCase):
    """The Go setup package's cases: dry run, partial success, answers, failures, kept entries."""

    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.home = Path(folder.name)
        env = {k: folder.name for k in ("HOME", "USERPROFILE", "LOCALAPPDATA", "APPDATA", "XDG_CACHE_HOME", "XDG_CONFIG_HOME")}
        env.update(dict.fromkeys(("CODEX_HOME", "HERMES_HOME", "KIMI_CODE_HOME", "GROK_HOME", "COPILOT_HOME"), ""))
        for p in (patch.dict(os.environ, env), patch("mcpkit.cli.download", side_effect=OSError("offline"))):
            p.start()
            self.addCleanup(p.stop)
        (self.home / ".cursor").mkdir()
        self.config = self.home / ".cursor" / "mcp.json"
        self.backend = False

        def checks(scope):
            backend = Check("Backend", OK)
            if not self.backend:
                backend = Check("Backend", FAIL, hint="demo backend install",
                                fix=Fix("Install the backend", lambda stream: setattr(self, "backend", True)))
            return [backend, Check("Screen Recording", FAIL, hint="System Settings > Privacy & Security")]
        self.tool = Tool("demo", ["/opt/demo", "mcp"], checks, BUNDLE)

    def setup_run(self, stdin="", *args):
        out, err = io.StringIO(), io.StringIO()
        code = self.tool.setup([*args, "--json"], io.StringIO(stdin), out, err)
        return json.loads(out.getvalue()), code, err.getvalue()

    @staticmethod
    def status(report, name):
        return next((c["status"] for c in report["checks"] if c["name"] == name), "missing")

    def test_dry_run_changes_nothing(self):
        report, code, _ = self.setup_run("", "--dry-run")
        self.assertEqual((code, len(report["planned"]), self.backend), (EXIT_REMAINING, 2, False))
        self.assertFalse(self.config.exists())

    def test_partial_success_then_no_change(self):
        report, code, progress = self.setup_run("", "--yes")
        self.assertEqual((code, len(report["fixed"])), (EXIT_REMAINING, 2))
        self.assertIn("Checking again", progress)
        self.assertEqual([self.status(report, n) for n in ("Backend", "Screen Recording", "MCP registration")], [OK, FAIL, OK])
        first = self.config.read_bytes()
        report, code, progress = self.setup_run("", "-y")
        self.assertEqual((code, report.get("fixed")), (EXIT_REMAINING, None))
        self.assertNotIn("Checking again", progress)
        self.assertEqual(self.config.read_bytes(), first)

    def test_answers_decide_each_fix(self):
        report, code, progress = self.setup_run("\n")      # Enter accepts the backend; end of input skips the app list
        self.assertEqual((code, self.backend, len(report["fixed"])), (EXIT_REMAINING, True, 1))
        for want in ("[Y/n]", "Detected apps", "1. cursor (Available)"):
            self.assertIn(want, progress)
        self.assertFalse(self.config.exists())

    def test_wizard_chooses_apps(self):
        report, code, progress = self.setup_run("n\n1\n")   # decline the backend, pick cursor
        self.assertEqual((code, self.backend, len(report["declined"])), (EXIT_REMAINING, False, 1))
        self.assertEqual(report["fixed"], ["Register demo: registered in cursor"])
        self.assertIn('"demo"', self.config.read_text())
        report, _, progress = self.setup_run("n\n\n")
        self.assertNotIn("fixed", report)
        self.assertIn("cursor (Already configured)", progress)

    def test_scopes(self):
        report, _, _ = self.setup_run("", "engine", "-y")
        self.assertEqual((self.backend, self.status(report, "MCP registration")), (True, "missing"))
        self.assertFalse(self.config.exists())
        report, code, _ = self.setup_run("", "mcp", "-y")
        self.assertEqual((code, len(report["checks"]), self.status(report, "MCP registration")), (EXIT_OK, 1, OK))

    def test_list_and_print(self):
        out = io.StringIO()
        self.assertEqual(self.tool.setup(["mcp", "--list", "--offline"], io.StringIO(), out, io.StringIO()), EXIT_OK)
        self.assertIn("cursor (Available)", out.getvalue())
        out = io.StringIO()
        self.assertEqual(self.tool.setup(["--print"], io.StringIO(), out, io.StringIO()), EXIT_OK)
        self.assertIn('"/opt/demo"', out.getvalue())

    def test_uninstall(self):
        self.setup_run("", "-y")
        removed = []

        def removals():
            if not self.backend:
                return [Check("Backend", OK, "not installed"), Check("Screen Recording", "info", hint="System Settings")]
            return [Check("Backend", WARN, "installed",
                          fix=Fix("Remove the backend", lambda s: (setattr(self, "backend", False), removed.append(1))))]
        self.tool.removals = removals

        def run(stdin, *args):
            out, err = io.StringIO(), io.StringIO()
            code = self.tool.uninstall(list(args), io.StringIO(stdin), out, err)
            return code, out.getvalue() + err.getvalue()
        code, text = run("", "--dry-run", "--offline")
        self.assertEqual((code, self.backend), (EXIT_REMAINING, True))
        self.assertIn("cursor: would be removed", text)
        self.assertIn("would: Remove the backend", text)
        code, text = run("", "--offline")
        self.assertEqual((code, self.backend), (EXIT_OK, True))
        self.assertIn("1. cursor", text)
        self.assertIn("Declined: Remove the backend", text)
        code, text = run("", "-y", "--offline")
        self.assertEqual((code, self.backend, len(removed)), (EXIT_OK, False, 1))
        self.assertIn("Removed: Remove the backend", text)
        self.assertNotIn('"demo"', self.config.read_text())
        code, text = run("", "-y", "--offline")
        self.assertEqual((code, len(removed)), (EXIT_OK, 1))
        self.assertIn("not registered in any", text)

    def test_failed_fix_and_all_passing(self):
        own = self.tool.own

        def broken(stream):
            raise RuntimeError("port taken")
        self.tool.own = lambda scope: [Check("Bridge", FAIL, fix=Fix("Start the bridge", broken))]
        report, code, _ = self.setup_run("", "engine", "-y")
        self.assertEqual((code, len(report["failed"]), self.status(report, "MCP registration")), (EXIT_FAILED, 1, "missing"))
        self.tool.own = lambda scope: own(scope)[:1]
        report, code, _ = self.setup_run("", "mcp", "-y", "cursor")
        self.assertEqual((code, len(report["fixed"])), (EXIT_OK, 1))

    def test_different_entry_is_kept(self):
        original = b'{"mcpServers": {"demo": {"command": "/elsewhere/demo", "args": ["mcp"]}}}'
        self.config.write_bytes(original)
        report, code, _ = self.setup_run("", "-y")
        registration = next(c for c in report["checks"] if c["name"] == "MCP registration")
        self.assertEqual((code, registration["status"], "fix" in registration), (EXIT_REMAINING, FAIL, False))
        self.assertIn("demo setup mcp lets you choose cursor", registration["hint"])
        self.assertEqual(self.config.read_bytes(), original)

    def test_doctor_scope_data_and_usage(self):
        seen = []
        self.tool.own = lambda scope: seen.append(scope) or [Check("Word", OK, data={"running": False})]
        out, err = io.StringIO(), io.StringIO()
        self.assertEqual(self.tool.doctor(["--json"], ["word"], out, err), EXIT_FAILED)   # cursor not registered
        self.assertEqual(seen, [["word"]])
        report = json.loads(out.getvalue())
        self.assertEqual(report["checks"][0]["data"], {"running": False})
        self.assertFalse(self.config.exists())
        self.assertEqual(self.tool.doctor(["--dry-run"], None, out, err), EXIT_USAGE)
        self.assertEqual(self.tool.setup(["engine", "cursor"], io.StringIO(), out, err), EXIT_USAGE)
        self.assertEqual(self.tool.report()["exit"], EXIT_FAILED)
        scoped = usage("doctor", "vba", ("APP", "check only this app (default: all)"))
        self.assertIn("    vba [APP] doctor [--json]\n", scoped)
        self.assertIn("    APP         check only this app", scoped)
        plain = usage("doctor", "peek")
        self.assertNotIn("SCOPE", plain)
        self.assertIn("    peek doctor [--json]\n    --json", plain)

    def test_text_output(self):
        out = io.StringIO()
        self.tool.doctor([], None, out, io.StringIO())
        text = out.getvalue()
        for want in ("[fail] Backend", "fix:  Install the backend", "next: System Settings", "not registered in cursor",
                     "demo setup can fix 2"):
            self.assertIn(want, text)

    def test_invoke_names_the_command(self):
        self.tool.name, self.tool.invoke = "demo-dev", "demo -p dev"
        out = io.StringIO()
        self.tool.doctor([], None, out, io.StringIO())
        self.assertIn("Register demo-dev in cursor", out.getvalue())
        self.assertIn("demo -p dev setup can fix", out.getvalue())

    def test_streams_follow_redirection(self):
        """Default streams are looked up at the call, so redirect_stdout (and pytest's capture) sees them."""
        import contextlib
        out = io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(io.StringIO()):
            self.tool.doctor(["--json"])
        self.assertIn('"checks"', out.getvalue())

    def test_update(self):
        from mcpkit import doctor
        self.tool.package, self.tool.version = "demo", "1.0.0"

        def run(*args, stdin=""):
            out, err = io.StringIO(), io.StringIO()
            return self.tool.update(list(args), io.StringIO(stdin), out, err), out.getvalue() + err.getvalue()
        code, text = run()
        self.assertEqual(code, EXIT_OK)
        self.assertIn("uv tool install demo", text)
        calls = []
        fake = type("Done", (), {"returncode": 0})
        with patch.object(doctor, "uv_tool", return_value=True), patch.object(doctor, "pypi_version", return_value="1.2.0"), \
                patch.object(doctor.shutil, "which", return_value="/bin/uv"), \
                patch.object(doctor.subprocess, "run", side_effect=lambda cmd, **kw: calls.append(cmd) or fake()):
            code, text = run("--dry-run", "--json")
            self.assertEqual((code, json.loads(text)["latest"]), (EXIT_REMAINING, "1.2.0"))
            self.assertEqual(run()[0], EXIT_OK)             # end of input declines
            self.assertEqual(calls, [])
            code, text = run("-y")
            self.assertEqual(code, EXIT_OK, text)
            self.assertEqual(calls, [["/bin/uv", "tool", "upgrade", "demo"], ["/opt/demo", "setup", "engine", "--yes"]])
        with patch.object(doctor, "uv_tool", return_value=True), patch.object(doctor, "pypi_version", return_value="1.0.0"):
            self.assertIn("up to date", run()[1])
        self.assertTrue(doctor.newer("1.10.0", "1.9.9"))
        self.assertFalse(doctor.newer("1.0", "1.0.0"))
        self.assertTrue(doctor.newer("1.0.0", "dev"))

    def test_no_app_detected(self):
        (self.home / ".cursor").rmdir()
        check = self.tool.registration([], True)
        self.assertEqual(check.status, WARN)


if __name__ == "__main__":
    unittest.main()
