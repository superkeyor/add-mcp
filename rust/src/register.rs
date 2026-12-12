//! The MCP parts of `TOOL setup` and `TOOL uninstall`: install or remove one local stdio server's entry
//! in detected user-level clients, and read their state without changing anything.

use crate::catalog::{Client, destination, load, supported, valid_name};
use crate::config::{Server, install, plan, read_text, uninstall, unplan};
use crate::sys::{exists, goos, home_dir, is_local, look_path};
use crate::{Error, Result, err};
use serde::Serialize;
use std::collections::{BTreeMap, HashSet};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

const USAGE: &str = "Set up this MCP server in your apps.

Usage:
    TOOL setup mcp [CLIENT ...] [--offline]
    TOOL setup mcp --all [--offline]
    TOOL setup mcp --list [--offline]
    TOOL setup mcp [CLIENT] --print [--offline]
    -h, --help  show this help

Notes:
    1. With no targets, choose detected apps interactively. --all selects every detected supported app.
    2. --list shows detected and supported apps. --print shows manual configuration.
    3. --offline uses a cached or bundled list. No network access is needed.

Example:
    TOOL setup mcp codex cursor
";

const REMOVE_USAGE: &str = "Remove this MCP server from your apps.

Usage:
    TOOL uninstall mcp [CLIENT ...] [--all] [--dry-run] [--offline]
    --all       remove it from every app where it is registered
    --dry-run   show what would be removed, without writing
    --offline   use a cached or bundled list of apps (no network)
    -h, --help  show this help

Notes:
    1. With no CLIENT, choose from the apps where TOOL is registered.
    2. Only the TOOL entry is removed; other servers, settings and comments in the file stay.
    3. An app where TOOL is not registered is reported and left alone, so a second run changes nothing.
    4. The entry is removed by name, also when it launches a different TOOL build.

Example:
    TOOL uninstall mcp cursor codex
";

/// One client this platform's writers support, and the state of a server's entry in it.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct App {
    pub id: String,
    pub path: String,
    /// What shows the app is installed; empty if not found.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub detected: String,
    /// available (no entry yet), configured, unreadable, registered, or
    /// "different launch command|arguments|settings" for an entry that launches something else.
    pub state: String,
}

/// Whether an App state is an entry with this name that launches something else.
pub fn different(state: &str) -> bool {
    state.starts_with("different ")
}

#[derive(Clone)]
struct Target {
    id: String,
    c: Client,
    path: PathBuf,
    detected: String,
}

struct Apps {
    targets: BTreeMap<String, Target>,
    detected: Vec<String>,
    others: Vec<String>,
}

fn status_text(state: &str) -> String {
    match state {
        "configured" => "Already configured".into(),
        "added" => "added and verified".into(),
        "available" => "Available".into(),
        "unreadable" => "Couldn’t read configuration".into(),
        "removed" => "removed and verified".into(),
        "absent" => "Not registered".into(),
        s if different(s) => format!("Already registered — {s}"),
        s => s.into(),
    }
}

fn detect(home: &Path, path: &Path, c: &Client, extensions: &[String]) -> String {
    let mut signals = Vec::new();
    if exists(path) {
        signals.push("config".to_string());
    }
    for bin in &c.bins {
        if !bin.contains(['/', '\\']) && look_path(bin).is_some() {
            signals.push(bin.clone());
        }
    }
    if goos() == "darwin" {
        for app in &c.mac_apps {
            let bundle = format!("{app}.app");
            if exists(&Path::new("/Applications").join(&bundle))
                || exists(&home.join("Applications").join(&bundle))
            {
                signals.push(bundle);
            }
        }
    }
    for dir in &c.dirs {
        if is_local(dir) && exists(&home.join(dir)) {
            signals.push(dir.clone());
        }
    }
    if let Some(dir) = path.parent()
        && dir != home
        && exists(dir)
    {
        signals.push("settings folder".into());
    }
    for id in &c.extensions {
        if extensions
            .iter()
            .any(|e| e.to_lowercase().starts_with(&format!("{id}-")))
        {
            signals.push(format!("VS Code extension {id}"));
        }
    }
    signals.join(", ")
}

fn discover(bundle: &[u8], offline: bool, notice: &mut dyn Write) -> Result<Apps> {
    let cat = load(bundle, offline, notice)?;
    let home = home_dir().ok_or_else(|| Error("no home folder".into()))?;
    let exts: Vec<String> = std::fs::read_dir(home.join(".vscode").join("extensions"))
        .map(|rd| {
            rd.flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    let mut found = Apps {
        targets: BTreeMap::new(),
        detected: vec![],
        others: vec![],
    };
    for (id, c) in cat.platforms.get(goos()).into_iter().flatten() {
        let mut t = Target {
            id: id.clone(),
            c: c.clone(),
            path: PathBuf::new(),
            detected: String::new(),
        };
        if supported(c) {
            match destination(&home, c) {
                Ok(p) => {
                    t.detected = detect(&home, &p, c, &exts);
                    t.path = p;
                }
                Err(e) => t.c.review = e.0,
            }
        }
        if !t.detected.is_empty() {
            found.detected.push(id.clone());
        } else if supported(&t.c) {
            found.others.push(id.clone());
        }
        found.targets.insert(id.clone(), t);
    }
    Ok(found)
}

/// available, configured, unreadable, or a "different ..." state.
fn state_of(t: &Target, s: &Server) -> String {
    let Ok(raw) = read_text(&t.path) else {
        return "unreadable".into();
    };
    match plan(&raw, &t.c, s, false) {
        Err(_) => "unreadable".into(),
        Ok(e) if e.status == "ready" => "available".into(),
        Ok(e) => e.status,
    }
}

fn registered_in(t: &Target, name: &str) -> bool {
    read_text(&t.path).is_ok_and(|raw| unplan(&raw, &t.c, name).is_ok_and(|e| e.status == "ready"))
}

fn server(name: &str, command: &str, launch: &[String]) -> Result<Server> {
    if !valid_name(name) || command.is_empty() {
        return err("invalid server name or empty launcher");
    }
    Ok(Server {
        name: name.into(),
        command: command.into(),
        args: launch.to_vec(),
    })
}

/// Read every supported client's config without changing anything.
pub fn lookup(
    name: &str,
    command: &str,
    launch: &[String],
    bundle: &[u8],
    offline: bool,
    notice: &mut dyn Write,
) -> Result<Vec<App>> {
    let s = server(name, command, launch)?;
    let found = discover(bundle, offline, notice)?;
    Ok(found
        .targets
        .values()
        .filter(|t| supported(&t.c))
        .map(|t| App {
            id: t.id.clone(),
            path: t.path.display().to_string(),
            detected: t.detected.clone(),
            state: state_of(t, &s),
        })
        .collect())
}

/// The supported apps that have an entry named name, whatever it launches.
pub fn registered(
    name: &str,
    bundle: &[u8],
    offline: bool,
    notice: &mut dyn Write,
) -> Result<Vec<App>> {
    if !valid_name(name) {
        return err("invalid server name");
    }
    let found = discover(bundle, offline, notice)?;
    Ok(found
        .targets
        .values()
        .filter(|t| supported(&t.c) && registered_in(t, name))
        .map(|t| App {
            id: t.id.clone(),
            path: t.path.display().to_string(),
            detected: t.detected.clone(),
            state: "registered".into(),
        })
        .collect())
}

fn print_entry(
    out: &mut dyn Write,
    notice: &mut dyn Write,
    t: Option<&Target>,
    s: &Server,
) -> Result<()> {
    if let Some(t) = t.filter(|t| supported(&t.c)) {
        let mut raw = String::new();
        // A native OpenCode file needs a different wrapper even in print mode.
        if t.c.resolver == "opencode" {
            let text = read_text(&t.path)?;
            if !text.trim().is_empty()
                && crate::jsonc::parse(&text)?.value["mcp"]["servers"].is_object()
            {
                raw = r#"{"mcp":{"servers":{}}}"#.into();
            }
        }
        let e = plan(&raw, &t.c, s, false)?;
        let _ = writeln!(notice, "{} ({})", t.id, t.path.display());
        let _ = writeln!(out, "{}", e.output.unwrap_or_default());
        return Ok(());
    }
    let entry = s.entry(&Client::default(), false);
    let doc = serde_json::json!({"mcpServers": { s.name.clone(): entry }});
    let _ = writeln!(out, "{}", serde_json::to_string_pretty(&doc).expect("JSON"));
    Ok(())
}

fn choose(input: &mut dyn BufRead, list: &[String]) -> Result<Vec<String>> {
    let mut line = String::new();
    input.read_line(&mut line)?;
    let line = line.trim();
    if line.is_empty() {
        return Ok(vec![]);
    }
    if line == "all" {
        return Ok(list.to_vec());
    }
    line.replace(',', " ")
        .split_whitespace()
        .map(|w| match w.parse::<usize>() {
            Ok(i) if (1..=list.len()).contains(&i) => Ok(list[i - 1].clone()),
            _ => err(format!("unknown selection \"{w}\"")),
        })
        .collect()
}

/// The key that identifies a config file, so each file is written once.
fn file_key(p: &Path) -> String {
    let k = p
        .canonicalize()
        .unwrap_or_else(|_| p.to_path_buf())
        .display()
        .to_string();
    if cfg!(windows) { k.to_lowercase() } else { k }
}

fn joined(errs: Vec<String>) -> Result<()> {
    if errs.is_empty() {
        Ok(())
    } else {
        Err(Error(errs.join("\n")))
    }
}

/// The MCP part of `TOOL setup`: name is the server, command and launch what clients run.
/// bundle is the catalog the tool ships ([`crate::CATALOG`]).
#[allow(clippy::too_many_arguments)] // the same parameters as the Go port
pub fn run(
    name: &str,
    command: &str,
    launch: &[String],
    args: &[String],
    bundle: &[u8],
    input: &mut dyn BufRead,
    out: &mut dyn Write,
    notice: &mut dyn Write,
) -> Result<()> {
    let s = server(name, command, launch)?;
    let (mut offline, mut all, mut list, mut print_only) = (false, false, false, false);
    let mut names: Vec<String> = vec![];
    for a in args {
        match a.as_str() {
            "-h" | "--help" | "help" => {
                let _ = write!(out, "{}", USAGE.replace("TOOL", name));
                return Ok(());
            }
            "--offline" => offline = true,
            "--all" => all = true,
            "--list" => list = true,
            "--print" => print_only = true,
            a if a.starts_with('-') => return err(format!("unknown option \"{a}\"; use --help")),
            a => names.push(a.into()),
        }
    }
    if (all && (!names.is_empty() || list || print_only))
        || (list && (!names.is_empty() || print_only))
    {
        return err("choose --all, --list, or explicit clients");
    }
    if print_only && names.is_empty() {
        return print_entry(out, notice, None, &s);
    }
    let found = discover(bundle, offline, notice)?;
    let guided = !list && !all && !print_only && names.is_empty();
    if list || guided {
        let _ = writeln!(out, "Detected apps");
        if found.detected.is_empty() {
            let _ = writeln!(out, "  None detected.");
        }
        for (i, id) in found.detected.iter().enumerate() {
            let t = &found.targets[id];
            let _ = writeln!(
                out,
                "  {}. {} ({})",
                i + 1,
                id,
                status_text(&state_of(t, &s))
            );
            let _ = writeln!(out, "     {}", t.path.display());
            let _ = writeln!(out, "     Detected by {}", t.detected);
        }
        if list {
            if !found.others.is_empty() {
                let _ = writeln!(out, "\nOther supported clients");
                for id in &found.others {
                    let _ = writeln!(out, "  {id}");
                }
            }
            return Ok(());
        }
    }
    if guided && !found.detected.is_empty() {
        let _ = write!(out, "\nChoose numbers, all, or Enter to skip: ");
        let _ = out.flush();
        names = choose(input, &found.detected)?;
        if names.is_empty() {
            return Ok(());
        }
    }
    if all {
        names = found.detected.clone();
    }
    if names.is_empty() {
        return print_entry(out, notice, None, &s);
    }
    let mut errs = vec![];
    let mut seen = HashSet::new();
    for id in &names {
        let Some(t) = found.targets.get(id).filter(|t| supported(&t.c)) else {
            let _ = writeln!(notice, "{id}: manual setup");
            let _ = print_entry(out, notice, None, &s);
            if !found.targets.contains_key(id) {
                errs.push(format!("unknown client \"{id}\""));
            }
            continue;
        };
        if print_only {
            if let Err(e) = print_entry(out, notice, Some(t), &s) {
                errs.push(e.0);
            }
            continue;
        }
        if !seen.insert(file_key(&t.path)) {
            continue;
        }
        let mut result = install(&t.path, &t.c, &s, false);
        if let Ok(state) = &result
            && different(state)
            && guided
        {
            let _ = write!(
                out,
                "{id}: {}. Update the {name} entry? [y/N] ",
                status_text(state)
            );
            let _ = out.flush();
            let mut line = String::new();
            let _ = input.read_line(&mut line);
            if line.trim().eq_ignore_ascii_case("y") {
                result = install(&t.path, &t.c, &s, true);
            }
        }
        match result {
            Err(e) => errs.push(format!("{id}: {e}")),
            Ok(state) => {
                let _ = writeln!(out, "{id}: {} ({})", status_text(&state), t.path.display());
                if different(&state) && !guided {
                    errs.push(format!("{id}: existing entry kept"));
                }
            }
        }
    }
    joined(errs)
}

/// The MCP part of `TOOL uninstall`.
pub fn remove(
    name: &str,
    args: &[String],
    bundle: &[u8],
    input: &mut dyn BufRead,
    out: &mut dyn Write,
    notice: &mut dyn Write,
) -> Result<()> {
    if !valid_name(name) {
        return err("invalid server name");
    }
    let (mut offline, mut all, mut dry_run) = (false, false, false);
    let mut names: Vec<String> = vec![];
    for a in args {
        match a.as_str() {
            "-h" | "--help" | "help" => {
                let _ = write!(out, "{}", REMOVE_USAGE.replace("TOOL", name));
                return Ok(());
            }
            "--offline" => offline = true,
            "--all" => all = true,
            "--dry-run" => dry_run = true,
            a if a.starts_with('-') => return err(format!("unknown option \"{a}\"; use --help")),
            a => names.push(a.into()),
        }
    }
    if all && !names.is_empty() {
        return err("choose --all or explicit clients");
    }
    let found = discover(bundle, offline, notice)?;
    // Registered entries count wherever the config exists, detected or not.
    let registered: Vec<String> = found
        .targets
        .values()
        .filter(|t| supported(&t.c) && registered_in(t, name))
        .map(|t| t.id.clone())
        .collect();
    if !all && names.is_empty() {
        let _ = writeln!(out, "Apps where {name} is registered");
        if registered.is_empty() {
            let _ = writeln!(out, "  None.");
            return Ok(());
        }
        for (i, id) in registered.iter().enumerate() {
            let _ = writeln!(
                out,
                "  {}. {}\n     {}",
                i + 1,
                id,
                found.targets[id].path.display()
            );
        }
        let _ = write!(out, "\nChoose numbers, all, or Enter to skip: ");
        let _ = out.flush();
        names = choose(input, &registered)?;
        if names.is_empty() {
            return Ok(());
        }
    }
    if all {
        names = registered.clone();
        if names.is_empty() {
            let _ = writeln!(out, "{name} is not registered in any supported app.");
            return Ok(());
        }
    }
    let mut errs = vec![];
    let mut seen = HashSet::new();
    for id in &names {
        let Some(t) = found.targets.get(id) else {
            errs.push(format!(
                "unknown client \"{id}\"; see {name} setup mcp --list"
            ));
            continue;
        };
        if !supported(&t.c) {
            errs.push(format!(
                "{id}: manual setup; remove the {name} entry by hand"
            ));
            continue;
        }
        if !seen.insert(file_key(&t.path)) {
            continue;
        }
        if dry_run {
            let state = if registered_in(t, name) {
                "would be removed"
            } else {
                "absent"
            };
            let _ = writeln!(out, "{id}: {} ({})", status_text(state), t.path.display());
            continue;
        }
        match uninstall(&t.path, &t.c, name) {
            Err(e) => errs.push(format!("{id}: {e}")),
            Ok(state) => {
                let _ = writeln!(out, "{id}: {} ({})", status_text(&state), t.path.display());
            }
        }
    }
    joined(errs)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::Mutex;

    /// Tests that change HOME and friends run one at a time.
    pub static ENV: Mutex<()> = Mutex::new(());

    pub fn fixture() -> (tempfile::TempDir, std::sync::MutexGuard<'static, ()>) {
        let guard = ENV.lock().unwrap_or_else(|e| e.into_inner());
        let home = tempfile::tempdir().unwrap();
        // SAFETY: tests that touch the environment hold ENV.
        unsafe {
            for k in [
                "HOME",
                "USERPROFILE",
                "LOCALAPPDATA",
                "APPDATA",
                "XDG_CACHE_HOME",
                "XDG_CONFIG_HOME",
            ] {
                std::env::set_var(k, home.path());
            }
            for k in [
                "CODEX_HOME",
                "HERMES_HOME",
                "KIMI_CODE_HOME",
                "GROK_HOME",
                "COPILOT_HOME",
            ] {
                std::env::remove_var(k);
            }
            std::env::set_var("MCPKIT_SOURCE", "http://127.0.0.1:9/");
        }
        (home, guard)
    }

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn add_remove_commands() {
        let (home, _g) = fixture();
        let b = crate::CATALOG;
        let launch = args(&["mcp"]);
        let (mut out, mut note) = (Vec::new(), Vec::new());
        run(
            "peek",
            "example",
            &launch,
            &args(&["cursor", "--offline"]),
            b,
            &mut &b""[..],
            &mut out,
            &mut note,
        )
        .unwrap();
        let path = home.path().join(".cursor").join("mcp.json");
        let before = std::fs::read_to_string(&path).unwrap();
        assert!(before.contains("\"peek\""), "{before}");

        let rm = |input: &str, a: &[&str]| -> (Result<()>, String) {
            let mut out = Vec::new();
            let mut a = args(a);
            a.push("--offline".into());
            let r = remove(
                "peek",
                &a,
                b,
                &mut input.as_bytes(),
                &mut out,
                &mut Vec::new(),
            );
            (r, String::from_utf8(out).unwrap())
        };
        let (r, o) = rm("", &["cursor", "--dry-run"]);
        assert!(r.is_ok() && o.contains("would be removed"), "{o}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), before);
        let (r, o) = rm("1\n", &[]);
        assert!(
            r.is_ok() && o.contains("1. cursor") && o.contains("cursor: removed and verified"),
            "{o}"
        );
        let (r, o) = rm("", &["--all"]);
        assert!(r.is_ok() && o.contains("not registered in any"), "{o}");
        let (r, o) = rm("", &["cursor"]);
        assert!(r.is_ok() && o.contains("cursor: Not registered"), "{o}");
        assert!(rm("", &["no-such-app"]).0.is_err());
    }

    #[test]
    fn one_write_per_destination_and_lookup() {
        let (home, _g) = fixture();
        let mut cat: serde_json::Value = serde_json::from_slice(crate::CATALOG).unwrap();
        let cursor = cat["platforms"][goos()]["cursor"].clone();
        cat["platforms"][goos()]["another-cursor"] = cursor;
        let b = serde_json::to_vec(&cat).unwrap();
        std::fs::create_dir(home.path().join(".cursor")).unwrap();
        let mut out = Vec::new();
        let launch = args(&["mcp"]);
        run(
            "peek",
            "example",
            &launch,
            &args(&["--offline", "cursor", "another-cursor"]),
            &b,
            &mut &b""[..],
            &mut out,
            &mut Vec::new(),
        )
        .unwrap();
        assert_eq!(
            String::from_utf8(out).unwrap().matches(": added").count(),
            1
        );
        let apps = lookup("peek", "example", &launch, &b, true, &mut Vec::new()).unwrap();
        assert!(
            apps.iter()
                .any(|a| a.id == "cursor" && a.state == "configured")
        );
        let reg = registered("peek", &b, true, &mut Vec::new()).unwrap();
        assert_eq!(reg.iter().filter(|a| a.id.ends_with("cursor")).count(), 2);
        assert!(
            registered("wbs", &b, true, &mut Vec::new())
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn print_without_clients() {
        let mut out = Vec::new();
        run(
            "peek",
            "/bin/peek",
            &args(&["mcp"]),
            &args(&["--print"]),
            crate::CATALOG,
            &mut &b""[..],
            &mut out,
            &mut Vec::new(),
        )
        .unwrap();
        let v: serde_json::Value = serde_json::from_slice(&out).unwrap();
        assert_eq!(v["mcpServers"]["peek"]["args"][0], "mcp");
    }
}
