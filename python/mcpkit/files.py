"""Comment-preserving edits to a client's MCP server map."""
import io
import json
import os
from pathlib import Path
import re
import shutil
import stat
import tempfile

from . import RegistrationError

MAX_CONFIG = 16 * 1024 * 1024
JSON_TOKEN = re.compile(r'"(?:\\.|[^"\\])*"|//[^\r\n]*|/\*[\s\S]*?\*/')
JSON_SPACE = re.compile(r"[ \t\r\n]*")
FORMATS = {"json": {".json", ".jsonc"}, "toml": {".toml"}, "yaml-1.1": {".yaml"}}
DELETE = object()   # patch value that removes the member instead of setting it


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
        any_key, previous_end = False, None
        while masked[pos] != "}":
            name, end = decoder.raw_decode(masked, pos)
            value_start = space(space(end) + 1)
            if name == keys[0]:
                if len(keys) == 1 and value is DELETE:
                    return delete(pos, value_start, previous_end)
                return patch(value_start, keys[1:], value)
            _, end = decoder.raw_decode(masked, value_start)
            any_key, previous_end = True, end
            pos = space(end)
            if masked[pos] != ",":
                break
            pos = space(pos + 1)
        if value is DELETE:
            return raw
        # Insert before the first existing member so its trailing comma and comments survive.
        new = value
        for key in reversed(keys):
            new = {key: new}
        first = space(start + 1)
        separator = "," if any_key else ""
        return raw[:first] + json.dumps(new)[1:-1] + separator + raw[first:]

    def delete(key_start, value_start, previous_end):
        _, end = decoder.raw_decode(masked, value_start)
        after = space(end)
        if masked[after] == ",":
            # A member follows: drop this one, its comma and the blank space up to the next.
            rest = re.match(r"[ \t\r\n]*", raw[after + 1:]).end()
            return raw[:key_start] + raw[after + 1 + rest:]
        if previous_end is not None:
            # The last member: drop it with the separator after the previous one.
            return raw[:previous_end] + raw[end:]
        # The only member, with its trailing comma if any, and the line break and indent before it.
        if raw[after] == ",":
            end = after + 1
        head = raw[:key_start].rstrip(" \t")
        if head.endswith("\n"):
            head = head[:-1].removesuffix("\r")
        else:
            head = raw[:key_start]
        return head + raw[end:]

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


def same_command(old, new):
    if old == new:
        return True
    if not isinstance(old, str) or not isinstance(new, str):
        return False
    try:
        first, second = shutil.which(old), shutil.which(new)
        return bool(first and second and os.path.samefile(first, second))
    except OSError:
        return False


def registration_state(old, desired):
    if not isinstance(old, dict):
        return "different launch settings"
    actual, expected = old.get("command"), desired["command"]
    if isinstance(expected, list):
        if not isinstance(actual, list) or not actual or not same_command(actual[0], expected[0]):
            return "different launch command"
        if actual[1:] != expected[1:]:
            return "different launch arguments"
    else:
        if not same_command(actual, expected):
            return "different launch command"
        if old.get("args") != desired["args"]:
            return "different launch arguments"
    for key, value in desired.items():
        if key in {"command", "args"} or (key in {"environment", "tools"} and key in old):
            continue
        if old.get(key) != value:
            return "different launch settings"
    return "configured"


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
            state = registration_state(old, desired)
            if state == "configured" or not replace:
                return state, None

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
        raise RegistrationError(f"Couldn’t read or edit {client['format']} configuration. Use --print for manual setup.") from exc


def drop(raw, client, server):
    """Remove server's entry: ("absent", None) when there is none, else ("removed", new text)."""
    try:
        format_ = client["format"]
        if not raw.strip():
            return "absent", None
        if format_ == "json":
            doc, patch = parse_jsonc(raw)
        elif format_ == "toml":
            import tomlkit
            doc = tomlkit.parse(raw)
        else:
            from ruamel.yaml import YAML
            yaml = YAML(typ="rt", pure=True)
            yaml.preserve_quotes = True
            yaml.version = (1, 1)
            doc = yaml.load(raw)
            if doc is None:
                return "absent", None
        key = client["key"]
        group = doc.get(key, {})
        if not isinstance(group, dict):
            raise ValueError("expected a server map")
        # OpenCode may also keep the entry in its native nested map.
        native = group.get("servers") if client.get("resolver") == "opencode" else None
        places = [[key]] if server in group else []
        if isinstance(native, dict) and server in native:
            places.append([key, "servers"])
        if not places:
            return "absent", None
        if format_ == "json":
            for keys in places:
                raw = patch(0, keys + [server], DELETE)
                doc, patch = parse_jsonc(raw)
            return "removed", raw
        del group[server]
        if format_ == "toml":
            return "removed", tomlkit.dumps(doc)
        output = io.StringIO()
        yaml.dump(doc, output)
        return "removed", output.getvalue()
    except Exception as exc:
        # Parser diagnostics can include existing configuration values.
        raise RegistrationError(f"Couldn’t read or edit {client['format']} configuration. Remove the {server} entry by hand.") from exc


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
    text = original.decode("utf-8-sig")
    status, output = change(text, client, server, launch)
    if status.startswith("different ") and confirm(status):
        status, output = change(text, client, server, launch, replace=True)
    if output is not None:
        rewrite(path, original, output, lambda saved: change(saved, client, server, launch)[0] == "configured")
    return status


def remove(path, client, server):
    """Remove server's entry from the config at path; a missing file is left missing."""
    if not path.exists():
        return "absent"
    path = path.resolve(strict=True)
    original = read(path)
    status, output = drop(original.decode("utf-8-sig"), client, server)
    if output is not None:
        rewrite(path, original, output, lambda saved: drop(saved, client, server)[0] == "absent")
    return status


def rewrite(path, original, output, verify):
    """Write output under a lock if the file still holds original, keeping a BOM, then verify it."""
    bom = b"\xef\xbb\xbf" if original.startswith(b"\xef\xbb\xbf") else b""
    path.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
    lock = path.with_name(path.name + ".mcpkit.lock")
    fd = os.open(lock, os.O_CREAT | os.O_EXCL | os.O_WRONLY, 0o600)
    try:
        if read(path) != original:
            raise RegistrationError("config changed during setup. Retry.")
        mode = stat.S_IMODE(path.stat().st_mode) if path.exists() else 0o600
        atomic_write(path, bom + output.encode(), mode)
        if not verify(read(path).decode("utf-8-sig")):
            raise RegistrationError("couldn’t verify the saved entry")
    finally:
        os.close(fd)
        lock.unlink()
