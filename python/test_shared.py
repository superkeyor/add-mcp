"""Tool.handle, the guide parser and the MCP server: the Go handle, guide and server tests' cases."""
import io
import json
import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from mcpkit import guide, server
from mcpkit.doctor import Check, Tool, OK, EXIT_OK, EXIT_FAILED, EXIT_USAGE

BUNDLE = Path(__file__).resolve().parents[1] / "clients.json"

SAMPLE = """Use demo for things. Call help first.

Second paragraph of the preamble.

## start: Core rules
Read when: always.

Start body.

## browser: Live pages
Read when: working on a page.

```
## not: a heading
```

## testing: Tests
Read when: testing.

Testing body.
"""


class HandleTest(unittest.TestCase):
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
        self.tool = Tool("demo", ["/opt/demo", "mcp"], lambda scope: [Check("Backend", OK)], BUNDLE)

    def handle(self, *args):
        out, err = io.StringIO(), io.StringIO()
        return self.tool.handle(list(args), io.StringIO(""), out, err), out.getvalue(), err.getvalue()

    def test_leaves_other_commands(self):
        for args in ([], ["mcp"], ["help"], ["help", "run"], ["run", "doctor"], ["help", "mcp"], ["help", "doctor", "x"]):
            self.assertIsNone(self.handle(*args)[0], args)

    def test_help(self):
        for args, want in {"help doctor": "demo doctor", "setup --help": "demo setup [engine | mcp]",
                           "help install": "demo setup [engine | mcp]", "install -h": "demo install ...",
                           "help uninstall": "demo uninstall [engine | mcp]"}.items():
            code, out, _ = self.handle(*args.split())
            self.assertEqual(code, EXIT_OK, args)
            self.assertIn(want, out, args)

    def test_runs(self):
        code, out, _ = self.handle("doctor")
        self.assertEqual(code, EXIT_FAILED)       # Cursor is detected and demo is not registered there yet
        self.assertIn("Backend", out)
        code, _, err = self.handle("install", "mcp", "cursor", "-y", "--offline")
        self.assertEqual(code, EXIT_OK, err)
        self.assertIn('"demo"', (self.home / ".cursor" / "mcp.json").read_text())
        self.assertEqual(self.handle("uninstall", "mcp", "cursor", "--offline")[0], EXIT_OK)
        self.assertNotIn('"demo"', (self.home / ".cursor" / "mcp.json").read_text())
        bad = Tool("Bad Name", ["/opt/demo"], None, BUNDLE)
        err = io.StringIO()
        self.assertEqual(bad.handle(["uninstall", "mcp", "cursor"], io.StringIO(""), io.StringIO(), err), EXIT_FAILED)
        self.assertTrue(err.getvalue().startswith("Bad Name: "))

    def test_retired_and_bad_arguments(self):
        for args, want in {"mcp add cursor": "demo setup mcp", "mcp remove": "demo uninstall mcp",
                           "help mcp add": "demo setup mcp", "setup --no-mcp": "unknown argument",
                           "setup engine x": "not engine", "setup --list -y": "--list takes",
                           "uninstall --list": "unknown argument", "uninstall --json": "unknown argument",
                           "setup --print -y": "--print takes"}.items():
            code, _, err = self.handle(*args.split())
            self.assertEqual(code, EXIT_USAGE, args)
            self.assertIn(want, err, args)


class GuideTest(unittest.TestCase):
    def test_parse(self):
        g = guide.parse(SAMPLE)
        self.assertEqual(g.instructions, "Use demo for things. Call help first.")
        self.assertEqual([s.slug for s in g.sections], ["start", "browser", "testing"])
        self.assertEqual(g.sections[1].hint, "working on a page.")
        self.assertIn("## not: a heading", g.sections[1].body)
        for bad in ("## broken\n", "## start: Core\nno hint\n", "intro\n## other: X\nRead when: x\n",
                    "## start: A\nRead when: a\n## start: B\nRead when: b\n", "## start: A\nRead when: a\n```\n"):
            with self.assertRaises(guide.GuideError, msg=bad):
                guide.parse(bad)
        guide.parse(SAMPLE.replace("\n", "\r\n"))

    def test_text(self):
        g = guide.parse(SAMPLE)
        index = g.text("")
        self.assertTrue(index.startswith(g.preamble) and index.endswith(g.sections[0].body))
        self.assertIn("  browser ", index)
        self.assertNotIn("Testing body", index)
        self.assertEqual(g.text("testing, BROW"), g.sections[1].body + "\n" + g.sections[2].body)
        for bad in ("nope", ",", "t,x"):
            with self.assertRaisesRegex(guide.GuideError, "start, browser, testing"):
                g.text(bad)

    def test_same_as_go(self):
        """The index line format matches the Go package's."""
        self.assertIn("  start         4 lines  always.\n", guide.parse(SAMPLE).text(""))


class ServerTest(unittest.TestCase):
    def setUp(self):
        def echo(args):
            if set(args) - {"text"}:
                raise server.InvalidArguments("unknown argument")
            if not args.get("text"):
                raise RuntimeError("text is required")
            return server.text(args["text"])
        self.server = server.Server("demo", "1.0.0", "Call help first.", (
            server.Tool("echo", "Echo text.", {"type": "object", "properties": {"text": {"type": "string"}}}, echo,
                        {"readOnlyHint": True}),))

    def test_respond(self):
        r = self.server.respond
        init = r({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18"}})
        self.assertEqual(init["result"]["protocolVersion"], "2025-06-18")
        self.assertEqual(init["result"]["instructions"], "Call help first.")
        self.assertEqual(r({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "x"}})
                         ["result"]["protocolVersion"], server.VERSIONS[0])
        self.assertIsNone(r({"jsonrpc": "2.0", "method": "notifications/initialized"}))
        self.assertIsNone(r({"jsonrpc": "2.0", "id": 7, "result": {}}))
        tools = r({"jsonrpc": "2.0", "id": 2, "method": "tools/list"})["result"]["tools"]
        self.assertEqual(tools[0]["annotations"], {"readOnlyHint": True})
        ok = r({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {"name": "echo", "arguments": {"text": "hi"}}})
        self.assertEqual(ok["result"], {"content": [{"type": "text", "text": "hi"}]})
        failed = r({"jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": {"name": "echo"}})
        self.assertTrue(failed["result"]["isError"])
        for message, code in (([{"jsonrpc": "2.0", "id": 1, "method": "ping"}], server.INVALID_REQUEST),
                              ({"id": 1, "method": "ping"}, server.INVALID_REQUEST),
                              ({"jsonrpc": "2.0", "id": 5, "method": "nope"}, server.METHOD_NOT_FOUND),
                              ({"jsonrpc": "2.0", "id": 6, "method": "tools/call", "params": {"name": "nope"}}, server.INVALID_PARAMS),
                              ({"jsonrpc": "2.0", "id": 6, "method": "tools/call", "params": {"name": "echo", "arguments": {"x": 1}}},
                               server.INVALID_PARAMS)):
            self.assertEqual(r(message)["error"]["code"], code, message)

    def test_serve(self):
        out = io.BytesIO()
        lines = [b'{"jsonrpc":"2.0","id":1,"method":"ping"}\n', b"\n", b"not json\n",
                 b'{"jsonrpc":"2.0","method":"notifications/initialized"}\n']
        self.assertEqual(self.server.serve(lines, out), 0)
        replies = [json.loads(line) for line in out.getvalue().splitlines()]
        self.assertEqual(replies[0], {"jsonrpc": "2.0", "id": 1, "result": {}})
        self.assertEqual(replies[1]["error"]["code"], server.PARSE_ERROR)
        self.assertEqual(len(replies), 2)


class LaunchTest(unittest.TestCase):
    def test_forms(self):
        """uvx runs register the newest release; a checkout itself; an install its interpreter."""
        import sys
        from importlib import metadata
        from urllib.request import url2pathname
        from mcpkit import launch
        origin = {"url": "https://files.pythonhosted.org/demo.whl"}

        class Dist:
            def read_text(self, name):
                return json.dumps(origin)
        with tempfile.TemporaryDirectory() as tmp, patch.object(launch.shutil, "which", lambda name: "/bin/uvx"), \
                patch.object(metadata, "distribution", lambda name: Dist()), \
                patch.object(sys, "prefix", str(Path(tmp) / "archive-v0" / "env")):
            self.assertEqual(launch.launcher("demo"), ["/bin/uvx", "-q", "demo@latest", "mcp"])
            self.assertEqual(launch.launcher("demo", "demo-cli"), ["/bin/uvx", "-q", "--from", "demo@latest", "demo-cli", "mcp"])
            origin["url"] = Path(tmp).as_uri()
            self.assertEqual(launch.launcher("demo"), ["/bin/uvx", "--from", url2pathname(Path(tmp).as_uri()[len("file://"):]), "demo", "mcp"])
            with patch.object(sys, "prefix", str(Path(tmp) / "venv")):
                self.assertEqual(launch.launcher("demo"), [sys.executable, "-m", "demo.cli", "mcp"])


if __name__ == "__main__":
    unittest.main()
