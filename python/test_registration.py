import json
import os
from pathlib import Path
import tempfile
import sys
import unittest
from unittest.mock import patch

from mcpkit.cli import add, remove
from mcpkit.files import change, drop, install, parse_jsonc, registration_state, remove as uninstall

BUNDLE = Path(__file__).resolve().parents[1] / "clients.json"


class RegistrationTest(unittest.TestCase):
    def test_comments_and_idempotency(self):
        samples = (
            ("json", '{\n // keep\n "mcp_servers": {"other": {},},\n}\n'),
            ("toml", '# keep\n[mcp_servers.other]\ncommand = "other"\n'),
            ("yaml-1.1", '# keep\nmcp_servers:\n  other: {}\n'),
        )
        for format_, fixture in samples:
            with self.subTest(format=format_), tempfile.TemporaryDirectory() as folder:
                path = Path(folder) / "config"
                path.write_text(fixture, encoding="utf-8")
                client = {"format": format_, "key": "mcp_servers", "shape": "standard"}
                for expected in ("added", "configured"):
                    self.assertEqual(install(path, client, "example", ["new", "mcp"], lambda _: False), expected)
                old = path.read_bytes()
                self.assertIn(b"keep", old)
                self.assertIn(b"other", old)
                self.assertEqual(install(path, client, "example", ["newer", "mcp"], lambda _: False), "different launch command")
                self.assertEqual(path.read_bytes(), old)
                self.assertEqual(install(path, client, "example", ["newer", "mcp"], lambda _: True), "added")

    def test_registration_state_explains_difference(self):
        executable = Path(sys.executable)
        desired = {"command": str(executable), "args": ["mcp"]}
        current = {"command": executable.name, "args": ["mcp"]}
        with patch.dict(os.environ, {"PATH": str(executable.parent)}):
            self.assertEqual(registration_state(current, desired), "configured")
            current["args"] = ["other"]
            self.assertEqual(registration_state(current, desired), "different launch arguments")
            current["command"] = "different-binary"
            self.assertEqual(registration_state(current, desired), "different launch command")

    def test_native_opencode(self):
        client = {"format": "json", "key": "mcp", "shape": "opencode", "resolver": "opencode"}
        _, output = change('{"mcp":{"servers":{"other":{},},},}', client, "demo", ["demo", "mcp"])
        doc, _ = parse_jsonc(output)
        self.assertEqual(doc["mcp"]["servers"]["demo"]["command"], ["demo", "mcp"])
        self.assertNotIn("enabled", doc["mcp"]["servers"]["demo"])

    def test_offline_bundle(self):
        with tempfile.TemporaryDirectory() as folder, patch.dict(os.environ, {"HOME": folder, "USERPROFILE": folder}):
            with patch("mcpkit.cli.download", side_effect=AssertionError("unexpected network")):
                self.assertEqual(add("demo", ["demo", "mcp"], ["cursor", "--offline"], BUNDLE), 0)
            file = Path(folder) / ".cursor" / "mcp.json"
            self.assertEqual(json.loads(file.read_text())["mcpServers"]["demo"]["args"], ["mcp"])

    def test_remove_keeps_the_rest(self):
        samples = (
            ("json", '{\n // keep\n "mcp_servers": {"other": {},},\n}\n'),
            ("json", '{\n  "mcp_servers": {\n    "other": {}\n  }\n}\n'),
            ("toml", '# keep\n[mcp_servers.other]\ncommand = "other"\n'),
            ("yaml-1.1", '# keep\nmcp_servers:\n  other: {}\n'),
        )
        for format_, fixture in samples:
            with self.subTest(format=format_, fixture=fixture), tempfile.TemporaryDirectory() as folder:
                path = Path(folder) / "config"
                path.write_text(fixture, encoding="utf-8")
                client = {"format": format_, "key": "mcp_servers", "shape": "standard"}
                self.assertEqual(install(path, client, "example", ["new", "mcp"], lambda _: False), "added")
                for expected in ("removed", "absent"):
                    self.assertEqual(uninstall(path, client, "example"), expected)
                text = path.read_text()
                self.assertIn("other", text)
                self.assertNotIn("example", text)
                if fixture.startswith("# keep") or "// keep" in fixture:
                    self.assertIn("keep", text)
                if format_ == "json" and "//" not in fixture:
                    json.loads(text)

    def test_remove_json_positions(self):
        client = {"format": "json", "key": "s", "shape": "standard"}
        for raw, expected in (
                ('{"s": {"a": 1, "b": 2, "c": 3}}', {"a": 1, "c": 3}),
                ('{"s": {"a": 1, "b": 2}}', {"a": 1}),
                ('{"s": {"b": 2, "a": 1}}', {"a": 1}),
                ('{"s": {"b": 2,}}', {}),
                ('{"s": {"b": 2}}', {})):
            with self.subTest(raw=raw):
                status, output = drop(raw, client, "b")
                self.assertEqual(status, "removed")
                self.assertEqual(parse_jsonc(output)[0]["s"], expected)

    def test_remove_native_opencode_and_missing_file(self):
        client = {"format": "json", "key": "mcp", "shape": "opencode", "resolver": "opencode"}
        _, output = drop('{"mcp":{"servers":{"demo":{},"other":{}}}}', client, "demo")
        self.assertEqual(parse_jsonc(output)[0], {"mcp": {"servers": {"other": {}}}})
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "missing" / "mcp.json"
            self.assertEqual(uninstall(path, {"format": "json", "key": "mcpServers"}, "demo"), "absent")
            self.assertFalse(path.parent.exists())

    def test_remove_command(self):
        with tempfile.TemporaryDirectory() as folder, patch.dict(os.environ, {"HOME": folder, "USERPROFILE": folder}):
            with patch("mcpkit.cli.download", side_effect=AssertionError("unexpected network")):
                self.assertEqual(add("demo", ["demo", "mcp"], ["cursor", "--offline"], BUNDLE), 0)
                file = Path(folder) / ".cursor" / "mcp.json"
                before = file.read_bytes()
                self.assertEqual(remove("demo", ["cursor", "--dry-run", "--offline"], BUNDLE), 0)
                self.assertEqual(file.read_bytes(), before)
                with patch("mcpkit.cli.prompt", return_value="1"):
                    self.assertEqual(remove("demo", ["--offline"], BUNDLE), 0)
                self.assertNotIn("demo", json.loads(file.read_text())["mcpServers"])
                self.assertEqual(remove("demo", ["--all", "--offline"], BUNDLE), 0)
                self.assertEqual(remove("demo", ["no-such-app", "--offline"], BUNDLE), 1)


if __name__ == "__main__":
    unittest.main()
