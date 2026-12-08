"""Comment-preserving edits to a client's MCP server map."""
import io
import json
import os
from pathlib import Path
import re
import stat
import tempfile

from . import RegistrationError

MAX_CONFIG = 16 * 1024 * 1024
JSON_TOKEN = re.compile(r'"(?:\\.|[^"\\])*"|//[^\r\n]*|/\*[\s\S]*?\*/')
JSON_SPACE = re.compile(r"[ \t\r\n]*")
FORMATS = {"json": {".json", ".jsonc"}, "toml": {".toml"}, "yaml-1.1": {".yaml"}}


def supported(client):
    return (not client.get("review")
            and Path(client.get("path", "")).suffix in FORMATS.get(client.get("format"), ())
            and client.get("key") in {"mcp", "mcpServers", "mcp_servers", "servers"}
            and client.get("shape") in {"standard", "opencode", "kimi", "copilot"}
            and client.get("resolver") in {None, "opencode", "hermes"})


def entry(launch, shape=None, native=False):
    if shape == "opencode":
        return {"type": "local", "command": launch, "environment": {}, **({} if native else {"enabled": True})}
    result = {"command": launch[0], "args": launch[1:]}
    if shape == "copilot":
        result.update(type="stdio", tools=["*"])
    if shape == "kimi":
        result["transport"] = "stdio"
    return result


def parse_jsonc(raw):
    # Mask comments and trailing commas with spaces so offsets still refer to the original.
    masked = JSON_TOKEN.sub(lambda m: m[0] if m[0].startswith('"') else re.sub(r"[^\r\n]", " ", m[0]), raw)
    masked = re.sub(r'"(?:\\.|[^"\\])*"|,(?=\s*[}\]])',
                    lambda m: " " if m[0] == "," else m[0], masked)
    decoder = json.JSONDecoder(object_pairs_hook=unique_object)

    def space(pos):
        return JSON_SPACE.match(masked, pos).end()

    def patch(pos, keys, value):
        start = space(pos)
        if not keys:
            _, end = decoder.raw_decode(masked, start)
            return raw[:start] + json.dumps(value) + raw[end:]
        if masked[start] != "{":
            raise ValueError("expected an object")
        pos = space(start + 1)
        any_key = False
        while masked[pos] != "}":
            name, end = decoder.raw_decode(masked, pos)
            value_start = space(space(end) + 1)
            if name == keys[0]:
                return patch(value_start, keys[1:], value)
            _, end = decoder.raw_decode(masked, value_start)
            any_key = True
            pos = space(end)
            if masked[pos] != ",":
                break
            pos = space(pos + 1)
        # Insert before the first existing member so its trailing comma and comments survive.
        new = value
        for key in reversed(keys):
            new = {key: new}
        first = space(start + 1)
        separator = "," if any_key else ""
        return raw[:first] + json.dumps(new)[1:-1] + separator + raw[first:]

    original = decoder.decode(masked.strip())
    return original, patch


def unique_object(pairs):
    result = dict(pairs)
    if len(result) != len(pairs):
        raise ValueError("duplicate JSON config key")
    return result


def server_keys(doc, client, server):
    key = client["key"]
    group = doc.get(key, {})
    if not isinstance(group, dict):
        raise ValueError("expected a server map")
    native = group.get("servers")
    if client.get("resolver") == "opencode" and isinstance(native, dict) and (server in native or len(group) == 1):
        return [key, "servers"], native
    return [key], group


def change(raw, client, server, launch, replace=False):
    try:
        format_ = client["format"]
        if format_ == "json":
            raw = raw if raw.strip() else "{}\n"
            doc, patch = parse_jsonc(raw)
        elif format_ == "toml":
            import tomlkit
            doc = tomlkit.parse(raw)
        else:
            from ruamel.yaml import YAML
            yaml = YAML(typ="rt", pure=True)
            yaml.preserve_quotes = True
            yaml.version = (1, 1)
            doc = yaml.load(raw or "{}")
            if doc is None:
                raise ValueError("expected a YAML mapping")
        keys, group = server_keys(doc, client, server)
        desired = entry(launch, client["shape"], len(keys) == 2)
        old = group.get(server)
        if server in group:
            if isinstance(old, dict) and all(old.get(k) == v for k, v in desired.items()
                                            if k not in {"environment", "tools"} or k not in old):
                return "configured", None
            if not replace:
                return "conflict", None

        # Merge launch fields so unrelated settings on this server entry survive too.
        if isinstance(old, dict):
            desired = {**old, **{k: v for k, v in desired.items() if k not in {"environment", "tools"} or k not in old}}
        if format_ == "json":
            return "added", patch(0, keys + [server], desired)
        if keys[0] not in doc:
            doc[keys[0]] = tomlkit.table() if format_ == "toml" else {}
        group = doc[keys[0]]
        if server not in group or not isinstance(old, dict):
            group[server] = tomlkit.table() if format_ == "toml" else {}
        for key, value in desired.items():
            if key not in group[server] or group[server][key] != value:
                group[server][key] = value
        if format_ == "toml":
            return "added", tomlkit.dumps(doc)
        output = io.StringIO()
        yaml.dump(doc, output)
        return "added", output.getvalue()
    except Exception as exc:
        # Parser diagnostics can include existing configuration values.
        raise RegistrationError(f"Cannot safely edit {client['format']} configuration. Use --print for manual setup.") from exc


def read(path):
    if not path.exists():
        return b""
    if not path.is_file():
        raise RegistrationError("expected a regular config file")
    with path.open("rb") as stream:
        data = stream.read(MAX_CONFIG + 1)
    if len(data) > MAX_CONFIG:
        raise RegistrationError("config file exceeds 16 MiB")
    return data


def atomic_write(path, data, mode=0o600):
    path.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
    with tempfile.NamedTemporaryFile(dir=path.parent, prefix=".mcp-", delete=False) as stream:
        temp = Path(stream.name)
        try:
            stream.write(data)
            stream.flush()
            os.fsync(stream.fileno())
            stream.close()
            temp.chmod(mode)
            temp.replace(path)
        finally:
            temp.unlink(missing_ok=True)


def install(path, client, server, launch, confirm):
    path = path.resolve(strict=path.is_symlink())
    original = read(path)
    bom = b"\xef\xbb\xbf" if original.startswith(b"\xef\xbb\xbf") else b""
    text = original.decode("utf-8-sig")
    status, output = change(text, client, server, launch)
    if status == "conflict" and confirm():
        status, output = change(text, client, server, launch, replace=True)
    if output is not None:
        path.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
        lock = path.with_name(path.name + ".add-mcp.lock")
        fd = os.open(lock, os.O_CREAT | os.O_EXCL | os.O_WRONLY, 0o600)
        try:
            if read(path) != original:
                raise RegistrationError("config changed during setup. Retry.")
            mode = stat.S_IMODE(path.stat().st_mode) if path.exists() else 0o600
            atomic_write(path, bom + output.encode(), mode)
        finally:
            os.close(fd)
            lock.unlink()
    return status
