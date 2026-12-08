"""Shared registration CLI used by Python MCP servers."""
import argparse
import hashlib
import json
import os
from pathlib import Path, PurePosixPath
import platform
import re
import shutil
import sys
from urllib.request import urlopen

from . import RegistrationError
from .files import atomic_write, change, entry, install, read, server_keys, supported, parse_jsonc

SOURCE = "https://raw.githubusercontent.com/superkeyor/add-mcp/main/"
PLATFORMS = {"Darwin": "darwin", "Linux": "linux", "Windows": "windows"}
LIMIT = 2 * 1024 * 1024
OVERRIDES = {"CODEX_HOME", "GROK_HOME", "HERMES_HOME", "KIMI_CODE_HOME", "COPILOT_HOME"}
SAFE_ID = re.compile(r"[a-z][a-z0-9-]{0,63}")


def catalog(data):
    if len(data) > LIMIT:
        raise ValueError("catalog is too large")
    payload = json.loads(data)
    if payload["schema"] != 1 or not payload["upstream"]:
        raise ValueError("unknown catalog schema")
    tables = payload["platforms"]
    for system in PLATFORMS.values():
        if not tables[system]:
            raise ValueError("missing platform")
        for name, item in tables[system].items():
            if not SAFE_ID.fullmatch(name) or not isinstance(item, dict):
                raise ValueError("invalid client")
            for field in ("bins", "macApps", "dirs", "extensions"):
                if not isinstance(item.get(field, []), list) or not all(
                        isinstance(s, str) and s.isprintable() for s in item.get(field, [])):
                    raise ValueError("invalid detection signal")
            if not item.get("review"):
                relative_path(item["path"])
    return tables


def relative_path(text):
    path = PurePosixPath(text)
    if not text.isprintable() or path.is_absolute() or ".." in path.parts or not path.parts or ":" in text or "\\" in text:
        raise ValueError("invalid destination")
    return Path(*path.parts)


def download(path):
    with urlopen(SOURCE + path, timeout=2.5) as response:
        data = response.read(LIMIT + 1)
    if len(data) > LIMIT:
        raise ValueError("catalog is too large")
    return data


def clients(bundle, offline, system):
    home = Path.home()
    if system == "windows":
        cache_root = Path(os.environ.get("LOCALAPPDATA") or home / "AppData" / "Local")
    elif system == "darwin":
        cache_root = home / "Library" / "Caches"
    else:
        cache_root = Path(os.environ.get("XDG_CACHE_HOME") or home / ".cache")
    cache = cache_root / "add-mcp" / "clients-v1.json"
    if not offline:
        print("Checking GitHub for an updated list of supported apps…", file=sys.stderr)
        try:
            manifest = json.loads(download("latest.json"))
            sha = manifest["sha256"]
            if manifest["schema"] != 1 or not re.fullmatch(r"[0-9a-f]{64}", sha):
                raise ValueError("invalid catalog manifest")
            data = download(f"snapshots/{sha}.json")
            if hashlib.sha256(data).hexdigest() != sha:
                raise ValueError("catalog checksum mismatch")
            result = catalog(data)[system]
        except (OSError, KeyError, TypeError, ValueError):
            print("Using the offline list.", file=sys.stderr)
        else:
            try:
                atomic_write(cache, data)
            except OSError:
                pass
            return result
    try:
        return catalog(read(cache))[system]
    except (OSError, RegistrationError, KeyError, TypeError, ValueError):
        return catalog(Path(bundle).read_bytes())[system]


def destination(client, system):
    home = Path.home()
    relative = relative_path(client["path"])
    path = home / relative
    if system == "windows":
        for prefix, env in (("AppData/Roaming", "APPDATA"), ("AppData/Local", "LOCALAPPDATA")):
            prefix = Path(prefix)
            root = Path(os.environ.get(env, ""))
            if relative.is_relative_to(prefix) and root.is_absolute():
                path = root / relative.relative_to(prefix)
    elif system == "linux" and relative.parts[:2] in {(".config", "Code"), (".config", "Claude")}:
        root = Path(os.environ.get("XDG_CONFIG_HOME", ""))
        if root.is_absolute():
            path = root.joinpath(*relative.parts[1:])
    override = client.get("override")
    if override:
        if override not in OVERRIDES:
            raise RegistrationError("unknown client config override")
        value = os.environ.get(override)
        if value:
            root = Path(os.path.expandvars(value)).expanduser()
            if not root.is_absolute():
                raise RegistrationError("client config override must be absolute")
            path = root / path.name
    if client.get("resolver") == "opencode" and not path.exists() and path.with_suffix(".json").exists():
        path = path.with_suffix(".json")
    if client.get("resolver") == "hermes" and path.parent.parent.name != "profiles":
        profile = read(path.parent / "active_profile").decode().strip().lower()
        if profile and profile != "default":
            if not re.fullmatch(r"[a-z0-9][a-z0-9_-]{0,63}", profile):
                raise RegistrationError("invalid active Hermes profile")
            path = path.parent / "profiles" / profile / path.name
    return path


def detected(client, path, extensions, system):
    signals = ["config"] if path.exists() else []
    if path.parent != Path.home() and path.parent.is_dir():
        signals.append("settings folder")
    signals.extend(binary for binary in client.get("bins", [])
                   if SAFE_ID.fullmatch(binary) and shutil.which(binary))
    for folder in client.get("dirs", []):
        if (Path.home() / relative_path(folder)).is_dir():
            signals.append(folder)
    if system == "darwin":
        for app in client.get("macApps", []):
            if "/" not in app and any((folder / f"{app}.app").exists()
                                      for folder in (Path("/Applications"), Path.home() / "Applications")):
                signals.append(f"{app}.app")
    for extension in client.get("extensions", []):
        if any(folder.startswith(extension + "-") for folder in extensions):
            signals.append(f"VS Code extension {extension}")
    return ", ".join(signals)


def manual(server, launch, client=None, path=None):
    if path is None:
        print(json.dumps({"mcpServers": {server: entry(launch)}}, indent=2))
        return
    raw = ""
    if client.get("resolver") == "opencode" and path.is_file():
        doc, _ = parse_jsonc(read(path).decode("utf-8-sig").strip() or "{}")
        if len(server_keys(doc, client, server)[0]) == 2:
            raw = '{"mcp":{"servers":{}}}'
    print(f"{path}", file=sys.stderr)
    print(change(raw, client, server, launch)[1].rstrip())


def status_text(state):
    if state.startswith("different "):
        return f"Already registered — {state}"
    return {"configured": "Already configured", "added": "added and verified"}.get(state, state)


def prompt(text):
    try:
        return input(text).strip()
    except EOFError:
        return ""


def add(server, launch, args, bundle):
    parser = argparse.ArgumentParser(prog=f"{server} mcp add", description="Set up this MCP server in your apps.")
    parser.add_argument("clients", metavar="CLIENT", nargs="*", help="client names. Omit to choose detected apps")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--all", action="store_true", help="register with all detected supported apps")
    mode.add_argument("--list", action="store_true", help="show detected and supported apps")
    mode.add_argument("--print", dest="preview", action="store_true", help="show configuration for manual setup")
    parser.add_argument("--offline", action="store_true", help="use a cached or bundled client list")
    try:
        options = parser.parse_intermixed_args(["--help"] if args == ["help"] else args)
        if options.clients and (options.all or options.list):
            parser.error("choose explicit clients or --all or --list")
    except SystemExit as exc:
        return exc.code
    if not SAFE_ID.fullmatch(server) or not launch or not launch[0]:
        raise RegistrationError("invalid server name or launch command")
    system = PLATFORMS.get(platform.system())
    if (options.preview and not options.clients) or system is None:
        manual(server, launch)
        return 0
    entries = clients(bundle, options.offline, system)
    extensions_dir = Path.home() / ".vscode" / "extensions"
    extensions = [p.name.lower() for p in extensions_dir.iterdir()] if extensions_dir.is_dir() else []
    paths, found = {}, {}
    for name, client in sorted(entries.items()):
        if supported(client):
            try:
                path = destination(client, system)
                paths[name] = path
                signals = detected(client, path, extensions, system)
            except (OSError, RegistrationError, ValueError):
                paths.pop(name, None)
                continue
            if signals:
                found[name] = signals
    guided = not (options.clients or options.preview or options.list or options.all)
    if guided or options.list:
        print("Detected apps")
        if not found:
            print("  None detected.")
        for index, (name, signals) in enumerate(found.items(), 1):
            try:
                state, _ = change(read(paths[name]).decode("utf-8-sig"), entries[name], server, launch)
            except (OSError, RegistrationError, ValueError):
                state = "Couldn’t read configuration"
            print(f"  {index}. {name} ({status_text(state) if state != 'added' else 'Available'})")
            print(f"     {paths[name]}")
            print(f"     Detected by {signals}")
        if options.list:
            others = sorted(paths.keys() - found.keys())
            if others:
                print("\nOther supported clients")
                for name in others:
                    print(f"  {name}")
            return 0
    names = options.clients
    if guided and found:
        selection = prompt("\nChoose numbers, all, or Enter to cancel: ")
        if not selection:
            return 0
        if selection == "all":
            names = list(found)
        else:
            try:
                choices = [int(n) for n in selection.replace(",", " ").split()]
                if not choices or any(n < 1 or n > len(found) for n in choices):
                    raise ValueError
                names = [list(found)[n - 1] for n in choices]
            except ValueError:
                raise RegistrationError("choose numbers from the displayed list") from None
    elif options.all:
        names = list(found)
    if not names:
        manual(server, launch)
        return 0
    seen, failed = set(), False
    for name in names:
        path = paths.get(name)
        if path is None:
            print(f"{name}: manual setup", file=sys.stderr)
            manual(server, launch)
            failed |= name not in entries
            continue
        try:
            if options.preview:
                manual(server, launch, entries[name], path)
                continue
            target = path.resolve(strict=path.is_symlink())
            if target in seen:
                continue
            seen.add(target)
            def confirm(state):
                return guided and prompt(f"{name}: {status_text(state)}. Update the {server} entry? [y/N] ").lower() == "y"
            state = install(path, entries[name], server, launch, confirm)
            print(f"{name}: {status_text(state)} ({path})")
            failed |= state.startswith("different ") and not guided
        except (OSError, ValueError, RegistrationError) as exc:
            print(f"{name}: {exc}", file=sys.stderr)
            failed = True
    return int(failed)
