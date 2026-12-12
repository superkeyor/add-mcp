//! `TOOL doctor`, `TOOL setup` and `TOOL uninstall`: run the tool's (engine) checks plus
//! MCP registration, offer each available fix, check again, and report what passed, what
//! was fixed and what still needs the user; uninstall removes the MCP entries and undoes
//! what setup installed.

use crate::register::{self, different};
use serde::Serialize;
use std::io::{BufRead, Write};
use std::sync::Arc;

pub const OK: &str = "ok";
pub const WARN: &str = "warn";
pub const FAIL: &str = "fail";
pub const INFO: &str = "info";

/// Scopes of setup and uninstall: the tool's own checks, or its MCP registration.
pub const ENGINE: &str = "engine";
pub const MCP: &str = "mcp";
/// The name of the MCP registration check in every report.
const REGISTRATION: &str = "MCP registration";

/// Nothing fails.
pub const EXIT_OK: i32 = 0;
/// doctor: a check fails; setup: a fix failed.
pub const EXIT_FAILED: i32 = 1;
/// Bad arguments.
pub const EXIT_USAGE: i32 = 2;
/// setup: a check still fails, so something needs the user.
pub const EXIT_REMAINING: i32 = 3;

pub type FixFn = Arc<dyn Fn(&mut dyn Write) -> Result<(), String> + Send + Sync>;

/// A change setup makes after the user agrees; run writes its progress to its writer.
#[derive(Clone, Serialize)]
pub struct Fix {
    pub action: String,
    #[serde(skip)]
    pub run: FixFn,
}

impl std::fmt::Debug for Fix {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Fix").field("action", &self.action).finish()
    }
}

/// One line of a report. hint is the user's next step when the check is not ok.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Check {
    pub name: String,
    pub status: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub detail: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub hint: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fix: Option<Fix>,
    /// Machine-readable facts for scripts, such as versions.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<serde_json::Value>,
}

impl Check {
    pub fn new(name: &str, status: &str, detail: impl Into<String>) -> Self {
        Check {
            name: name.into(),
            status: status.into(),
            detail: detail.into(),
            ..Default::default()
        }
    }
    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = hint.into();
        self
    }
}

/// The tool's own checks; setup calls it again after making fixes.
pub type Checks = Arc<dyn Fn() -> Vec<Check> + Send + Sync>;

/// The server the commands set up.
#[derive(Clone)]
pub struct Tool {
    /// Server name in client configs, e.g. desk.
    pub name: String,
    /// How users run the tool, in help and hints; empty means name.
    pub invoke: String,
    /// Executable that clients launch.
    pub command: String,
    /// Its arguments, e.g. ["mcp"].
    pub launch: Vec<String>,
    /// clients.json; None uses [`crate::CATALOG`].
    pub catalog: Option<Vec<u8>>,
    /// The tool's own (engine) checks.
    pub checks: Option<Checks>,
    /// What uninstall can undo of the engine: a check that is not ok has a fix that
    /// removes something setup installed, or a hint for what only the user can undo; ok
    /// means nothing is left.
    pub removals: Option<Checks>,
    /// For update: this build's version.
    pub version: String,
    /// For update: the GitHub `owner/repo` of its releases; empty for a local build, which
    /// update leaves alone.
    pub release: String,
    /// For update: the release files' name (`NAME-<os>-<arch>`); empty means name.
    pub asset: String,
}

/// What doctor and setup print, as text or with --json.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Report {
    pub checks: Vec<Check>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub planned: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub fixed: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub declined: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub failed: Vec<String>,
    pub exit: i32,
}

#[derive(Default, Clone)]
struct Options {
    dry_run: bool,
    yes: bool,
    json: bool,
    offline: bool,
    list: bool,
    print: bool,
    /// "" for both, ENGINE or MCP.
    scope: String,
    clients: Vec<String>,
}

impl Options {
    fn engine(&self) -> bool {
        self.scope != MCP
    }
    fn mcp(&self) -> bool {
        self.scope != ENGINE
    }
}

impl Tool {
    pub fn new(name: &str, command: &str, launch: &[&str]) -> Self {
        Tool {
            name: name.into(),
            invoke: String::new(),
            command: command.into(),
            launch: launch.iter().map(|s| s.to_string()).collect(),
            catalog: None,
            checks: None,
            removals: None,
            version: String::new(),
            release: String::new(),
            asset: String::new(),
        }
    }

    fn invoke(&self) -> &str {
        if self.invoke.is_empty() {
            &self.name
        } else {
            &self.invoke
        }
    }

    fn catalog(&self) -> &[u8] {
        self.catalog.as_deref().unwrap_or(crate::CATALOG)
    }

    /// The options of doctor, setup or uninstall (cmd), or the exit status when there is
    /// nothing more to do.
    fn parse(
        &self,
        args: &[String],
        cmd: &str,
        out: &mut dyn Write,
        errw: &mut dyn Write,
    ) -> Result<Options, i32> {
        let tool = self.invoke();
        let usage = match cmd {
            // Rust tools take no SCOPE (vba's APP is Python-only).
            "doctor" => crate::DOCTOR_USAGE
                .replace("SCOPELINE\n", "")
                .replace("SCOPE ", ""),
            "uninstall" => crate::UNINSTALL_USAGE.to_string(),
            _ => crate::SETUP_USAGE.to_string(),
        };
        let bad = |errw: &mut dyn Write, msg: String| {
            let _ = writeln!(errw, "{tool}: {msg}; see {tool} {cmd} --help");
            Err(EXIT_USAGE)
        };
        let (setup, change) = (cmd == "setup", cmd != "doctor");
        let mut opt = Options::default();
        for (i, a) in args.iter().enumerate() {
            match a.as_str() {
                "-h" | "--help" | "help" => {
                    let _ = write!(out, "{}", usage.replace("TOOL", tool));
                    return Err(EXIT_OK);
                }
                "--json" if cmd != "uninstall" => opt.json = true,
                "--dry-run" if change => opt.dry_run = true,
                "-y" | "--yes" if change => opt.yes = true,
                "--offline" if change => opt.offline = true,
                "--list" if setup => opt.list = true,
                "--print" if setup => opt.print = true,
                s if change && i == 0 && (s == ENGINE || s == MCP) => opt.scope = s.into(),
                s if change && !s.starts_with('-') => opt.clients.push(s.into()),
                s => return bad(errw, format!("unknown argument \"{s}\"")),
            }
        }
        if !opt.mcp() && (!opt.clients.is_empty() || opt.list || opt.print) {
            return bad(
                errw,
                "CLIENT, --list and --print are for the MCP apps, not engine".into(),
            );
        }
        if opt.list && (opt.print || !opt.clients.is_empty() || opt.yes || opt.dry_run) {
            return bad(
                errw,
                "--list takes no CLIENT, --print, --yes or --dry-run".into(),
            );
        }
        if opt.print && (opt.yes || opt.dry_run) {
            return bad(errw, "--print takes no --yes or --dry-run".into());
        }
        Ok(opt)
    }

    /// The tool's checks plus MCP registration, as the scope selects. Only the first
    /// registration lookup may use the network; later ones use the refreshed cache.
    fn run_checks(&self, opt: &Options, first: bool, notice: &mut dyn Write) -> Vec<Check> {
        let mut list = match &self.checks {
            Some(c) if opt.engine() => c(),
            _ => vec![],
        };
        if opt.mcp() {
            list.push(self.registration(&opt.clients, opt.offline && first || !first, notice));
        }
        list
    }

    /// Runs the commands every tool shares when args name one of them: doctor, setup
    /// (alias install), uninstall and update, and their help (`help doctor` is `doctor --help`).
    /// The retired `mcp add` and `mcp remove` end with a usage error that names their
    /// replacement. Returns the exit status, or None for any other args, which the tool
    /// handles itself; `mcp` alone, which serves MCP, is the tool's own. input None reads
    /// questions from stdin, locked only when a shared command runs: a tool's MCP server
    /// reads stdin meanwhile, and its tools may call this for every command.
    pub fn handle(
        &self,
        args: &[String],
        input: Option<&mut dyn BufRead>,
        out: &mut dyn Write,
        errw: &mut dyn Write,
    ) -> Option<i32> {
        let shared = |w: &str| matches!(w, "doctor" | "setup" | "install" | "uninstall" | "update");
        let canonical = |w: &str| if w == "install" { "setup" } else { w }.to_string();
        let words: Vec<&str> = args.iter().map(String::as_str).collect();
        let args: Vec<String> = match words.as_slice() {
            ["help", cmd] if shared(cmd) => vec![canonical(cmd), "--help".into()],
            ["help", "mcp", sub @ ("add" | "remove")] => vec!["mcp".into(), sub.to_string()],
            ["help", _, ..] => return None,
            [cmd, rest @ ..] if shared(cmd) => std::iter::once(canonical(cmd))
                .chain(rest.iter().map(|s| s.to_string()))
                .collect(),
            ["mcp", sub @ ("add" | "remove"), ..] => vec!["mcp".into(), sub.to_string()],
            _ => return None,
        };
        let inv = self.invoke();
        match args[0].as_str() {
            "doctor" => return Some(self.doctor(&args[1..], out, errw)),
            "mcp" => {
                let new = if args[1] == "add" {
                    "setup mcp"
                } else {
                    "uninstall mcp"
                };
                let _ = writeln!(
                    errw,
                    "{inv}: mcp {} is now {inv} {new}; see {inv} {new} --help",
                    args[1]
                );
                return Some(EXIT_USAGE);
            }
            _ => {}
        }
        let mut locked;
        let input: &mut dyn BufRead = match input {
            Some(i) => i,
            None => {
                locked = std::io::stdin().lock();
                &mut locked
            }
        };
        Some(match args[0].as_str() {
            "setup" => self.setup(&args[1..], input, out, errw),
            "update" => self.update(&args[1..], input, out, errw),
            _ => self.uninstall(&args[1..], input, out, errw),
        })
    }

    /// The doctor checks without printing, for a tool's MCP doctor tool.
    pub fn report(&self, notice: &mut dyn Write) -> Report {
        let opt = Options {
            offline: true,
            ..Default::default()
        };
        let checks = self.run_checks(&opt, true, notice);
        let exit = if checks.iter().any(|c| c.status == FAIL) {
            EXIT_FAILED
        } else {
            EXIT_OK
        };
        Report {
            checks,
            exit,
            ..Default::default()
        }
    }

    /// `TOOL doctor ARGS`; returns the exit status.
    pub fn doctor(&self, args: &[String], out: &mut dyn Write, errw: &mut dyn Write) -> i32 {
        let opt = match self.parse(args, "doctor", out, errw) {
            Ok(o) => o,
            Err(code) => return code,
        };
        let rep = self.report(errw);
        self.print(out, &rep, opt.json, "doctor");
        rep.exit
    }

    /// `TOOL setup ARGS`; returns the exit status: the engine's fixes, then the MCP apps.
    /// Without --yes it asks before each fix and lets the user choose among the detected
    /// apps. Questions go to errw and are answered from input: an empty line accepts, end
    /// of input declines.
    pub fn setup(
        &self,
        args: &[String],
        input: &mut dyn BufRead,
        out: &mut dyn Write,
        errw: &mut dyn Write,
    ) -> i32 {
        let opt = match self.parse(args, "setup", out, errw) {
            Ok(o) => o,
            Err(code) => return code,
        };
        if opt.list || opt.print {
            let mut flags = opt.clients.clone();
            for (on, flag) in [
                (opt.list, "--list"),
                (opt.print, "--print"),
                (opt.offline, "--offline"),
            ] {
                if on {
                    flags.push(flag.into());
                }
            }
            return self.register_run(&flags, input, out, errw);
        }
        let mut rep = Report {
            checks: self.run_checks(&opt, true, errw),
            ..Default::default()
        };
        // The wizard lets the user choose among the detected apps instead of offering one fix for all.
        let choose = opt.mcp() && !opt.yes && !opt.dry_run && opt.clients.is_empty();
        let skip = if choose { REGISTRATION } else { "" };
        let mut ran = apply(&mut rep, &opt, input, errw, skip);
        let before = detail(&rep.checks, REGISTRATION);
        if choose {
            let _ = writeln!(errw);
            // The app list and its question go to errw as they are written, like progress.
            let both = Both(std::cell::RefCell::new(&mut *errw));
            let (mut list, mut notes) = (&both, &both);
            if self.register_run(&["--offline".into()], input, &mut list, &mut notes) != EXIT_OK {
                rep.failed
                    .push(format!("Register {}: registration failed", self.name));
            }
            ran = true;
        }
        if ran {
            let _ = writeln!(errw, "Checking again…");
            rep.checks = self.run_checks(&opt, false, errw);
        }
        let after = detail(&rep.checks, REGISTRATION);
        if choose && after != before {
            rep.fixed.push(format!("Register {}: {after}", self.name));
        }
        self.finish(out, &mut rep, &opt, "setup");
        rep.exit
    }

    /// `TOOL uninstall ARGS`; returns the exit status: the MCP apps first, then what setup
    /// installed for the engine (removals).
    pub fn uninstall(
        &self,
        args: &[String],
        input: &mut dyn BufRead,
        out: &mut dyn Write,
        errw: &mut dyn Write,
    ) -> i32 {
        let opt = match self.parse(args, "uninstall", out, errw) {
            Ok(o) => o,
            Err(code) => return code,
        };
        let mut failed = false;
        if opt.mcp() {
            let mut flags = opt.clients.clone();
            if (opt.yes || opt.dry_run) && flags.is_empty() {
                flags.push("--all".into());
            }
            for (on, flag) in [(opt.dry_run, "--dry-run"), (opt.offline, "--offline")] {
                if on {
                    flags.push(flag.into());
                }
            }
            if let Err(e) = register::remove(&self.name, &flags, self.catalog(), input, out, errw) {
                let _ = writeln!(errw, "{}: {e}", self.invoke());
                failed = true;
            }
        }
        if let Some(removals) = self.removals.as_ref().filter(|_| opt.engine()) {
            if opt.mcp() {
                let _ = writeln!(out);
            }
            let mut rep = Report {
                checks: removals(),
                ..Default::default()
            };
            if apply(&mut rep, &opt, input, errw, "") {
                let _ = writeln!(errw, "Checking again…");
                rep.checks = removals();
            }
            self.finish(out, &mut rep, &opt, "uninstall");
            if rep.exit != EXIT_OK && !failed {
                return rep.exit;
            }
        }
        if failed { EXIT_FAILED } else { EXIT_OK }
    }

    /// `TOOL update ARGS`; returns the exit status. Moves the executable to the newest
    /// release of `release`, then runs the new executable's `setup engine --yes`. A local
    /// build (no release) is left alone.
    pub fn update(
        &self,
        args: &[String],
        input: &mut dyn BufRead,
        out: &mut dyn Write,
        errw: &mut dyn Write,
    ) -> i32 {
        let inv = self.invoke().to_string();
        let (mut dry_run, mut yes, mut json) = (false, false, false);
        for a in args {
            match a.as_str() {
                "-h" | "--help" | "help" => {
                    let _ = write!(out, "{}", crate::UPDATE_USAGE.replace("TOOL", &inv));
                    return EXIT_OK;
                }
                "--dry-run" => dry_run = true,
                "-y" | "--yes" => yes = true,
                "--json" => json = true,
                a => {
                    let _ = writeln!(
                        errw,
                        "{inv}: unknown argument \"{a}\"; see {inv} update --help"
                    );
                    return EXIT_USAGE;
                }
            }
        }
        let mut rep = serde_json::json!({"current": self.version, "updated": false});
        let (name, version) = (&self.name, &self.version);
        if self.release.is_empty() {
            let note = format!(
                "{name} {version} is a local build with no published releases; update it by rebuilding (./build.sh)"
            );
            return update_done(out, errw, json, &inv, EXIT_OK, note, &mut rep);
        }
        let src = crate::update::Source {
            repo: self.release.clone(),
            token: crate::update::token_from_env(),
            api: String::new(),
        };
        let rel = match src.latest() {
            Ok(r) => r,
            Err(e) => return update_done(out, errw, json, &inv, EXIT_FAILED, e.0, &mut rep),
        };
        let latest = rel.version().to_string();
        rep["latest"] = latest.clone().into();
        rep["url"] = rel.page.clone().into();
        if !crate::update::newer(&latest, version) {
            let note = format!("{name} {version} is up to date (newest release {latest})");
            return update_done(out, errw, json, &inv, EXIT_OK, note, &mut rep);
        }
        let change = format!("{name} {version} → {latest} ({})", rel.page);
        if dry_run {
            return update_done(out, errw, json, &inv, EXIT_REMAINING, change, &mut rep);
        }
        if !yes && !ask(input, errw, &format!("Update {change}")) {
            return update_done(
                out,
                errw,
                json,
                &inv,
                EXIT_OK,
                format!("{name} {version} kept"),
                &mut rep,
            );
        }
        let file = crate::update::asset_name(if self.asset.is_empty() {
            name
        } else {
            &self.asset
        });
        let result = rel.asset(&file).and_then(|a| {
            let _ = writeln!(errw, "Downloading {} {}…", a.name, rel.tag);
            let data = src.download(&rel, a)?;
            let exe = crate::update::executable()?;
            crate::update::replace(&exe, &data)?;
            Ok(exe)
        });
        let exe = match result {
            Ok(exe) => exe,
            Err(e) => return update_done(out, errw, json, &inv, EXIT_FAILED, e.0, &mut rep),
        };
        rep["updated"] = true.into();
        let _ = writeln!(
            errw,
            "Updated {name} to {latest} ({}). Running MCP servers keep the old version until their app restarts them.",
            exe.display()
        );
        // The new executable brings its engine in line; the words after the name in
        // invoke select the same channel.
        let words: Vec<&str> = inv.split_whitespace().skip(1).collect();
        let ran = std::process::Command::new(&exe)
            .args(&words)
            .args(["setup", "engine", "--yes"])
            .output();
        match ran {
            Err(e) => update_done(
                out,
                errw,
                json,
                &inv,
                EXIT_FAILED,
                format!("updated, but {inv} setup engine did not run: {e}"),
                &mut rep,
            ),
            Ok(o) => {
                // Progress (stderr) came before the report (stdout).
                let _ = errw.write_all(&o.stderr);
                let _ = errw.write_all(&o.stdout);
                match o.status.code().unwrap_or(EXIT_FAILED) {
                    EXIT_OK => update_done(
                        out,
                        errw,
                        json,
                        &inv,
                        EXIT_OK,
                        format!("{name} updated to {latest}"),
                        &mut rep,
                    ),
                    code => update_done(
                        out,
                        errw,
                        json,
                        &inv,
                        code,
                        format!(
                            "{name} updated to {latest}; {inv} setup engine still needs you (exit {code})"
                        ),
                        &mut rep,
                    ),
                }
            }
        }
    }

    /// register::run with this tool's server; prints any error, returns the exit status.
    fn register_run(
        &self,
        flags: &[String],
        input: &mut dyn BufRead,
        out: &mut dyn Write,
        errw: &mut dyn Write,
    ) -> i32 {
        match register::run(
            &self.name,
            &self.command,
            &self.launch,
            flags,
            self.catalog(),
            input,
            out,
            errw,
        ) {
            Ok(()) => EXIT_OK,
            Err(e) => {
                let _ = writeln!(errw, "{}: {e}", self.invoke());
                EXIT_FAILED
            }
        }
    }

    /// Sets rep.exit and prints the report.
    fn finish(&self, out: &mut dyn Write, rep: &mut Report, opt: &Options, mode: &str) {
        rep.exit = EXIT_OK;
        if rep
            .checks
            .iter()
            .any(|c| c.status == FAIL || (opt.dry_run && c.fix.is_some() && c.status == WARN))
        {
            rep.exit = EXIT_REMAINING;
        }
        if !rep.failed.is_empty() {
            rep.exit = EXIT_FAILED;
        }
        self.print(out, rep, opt.json, mode);
    }

    fn print(&self, w: &mut dyn Write, rep: &Report, as_json: bool, mode: &str) {
        if as_json {
            let _ = writeln!(
                w,
                "{}",
                serde_json::to_string_pretty(rep).expect("report JSON")
            );
            return;
        }
        let mut shown = std::collections::HashSet::new();
        let (mut passed, mut needs, mut fixable) = (0, 0, 0);
        for c in &rep.checks {
            let _ = write!(w, "[{:<4}] {}", c.status, c.name);
            if !c.detail.is_empty() {
                let _ = write!(w, ": {}", c.detail);
            }
            let _ = writeln!(w);
            if c.status == OK || c.status == INFO {
                passed += 1;
                continue;
            }
            if let Some(fix) = &c.fix {
                fixable += 1;
                let verb = if rep.planned.contains(&fix.action) {
                    "would:"
                } else {
                    "fix: "
                };
                let _ = writeln!(w, "       {verb} {}", fix.action);
            }
            if !c.hint.is_empty() {
                if shown.insert(c.hint.clone()) {
                    let _ = writeln!(w, "       next: {}", c.hint);
                } else {
                    let _ = writeln!(w, "       next: (as above)");
                }
            }
            if c.status == FAIL {
                needs += 1;
            }
        }
        let done = if mode == "uninstall" {
            "Removed"
        } else {
            "Fixed"
        };
        for (label, items) in [
            (done, &rep.fixed),
            ("Declined", &rep.declined),
            ("Failed", &rep.failed),
        ] {
            for item in items {
                let _ = writeln!(w, "{label}: {item}");
            }
        }
        if mode == "doctor" {
            if fixable > 0 {
                let _ = writeln!(w, "\n{} setup can fix {fixable} of these.", self.invoke());
            }
        } else if !rep.planned.is_empty() {
            let _ = writeln!(
                w,
                "\nDry run: {} change(s) planned, nothing changed.",
                rep.planned.len()
            );
        } else if mode == "uninstall" {
            let _ = writeln!(w, "\n{} removed, {needs} need(s) you.", rep.fixed.len());
        } else {
            let _ = writeln!(
                w,
                "\n{passed} passed, {} fixed, {needs} need(s) you.",
                rep.fixed.len()
            );
        }
    }

    /// The tool's entry in the given apps, or in every detected supported app, with a fix
    /// that adds the missing ones. Entries that launch something else are never replaced here.
    fn registration(&self, clients: &[String], offline: bool, notice: &mut dyn Write) -> Check {
        let inv = self.invoke().to_string();
        let mut c = Check {
            name: REGISTRATION.into(),
            ..Default::default()
        };
        let apps = match register::lookup(
            &self.name,
            &self.command,
            &self.launch,
            self.catalog(),
            offline,
            notice,
        ) {
            Ok(a) => a,
            Err(e) => {
                c.status = FAIL.into();
                c.detail = e.0;
                c.hint = format!("{inv} setup mcp --print shows the entry to add by hand");
                return c;
            }
        };
        let mut want: Vec<&register::App> = if clients.is_empty() {
            apps.iter().filter(|a| !a.detected.is_empty()).collect()
        } else {
            vec![]
        };
        let mut unknown = vec![];
        for id in clients {
            match apps.iter().find(|a| &a.id == id) {
                Some(a) => want.push(a),
                None => unknown.push(id.clone()),
            }
        }
        if want.is_empty() && unknown.is_empty() {
            c.status = WARN.into();
            c.detail = "no supported app detected".into();
            c.hint = format!(
                "{inv} setup mcp --list shows the supported apps; {inv} setup mcp --print the entry to add by hand"
            );
            return c;
        }
        let (mut configured, mut missing, mut diff, mut unreadable, mut hints) =
            (vec![], vec![], vec![], vec![], vec![]);
        for a in want {
            match a.state.as_str() {
                "configured" => configured.push(a.id.clone()),
                "available" => missing.push(a.id.clone()),
                s if different(s) => {
                    diff.push(a.id.clone());
                    hints.push(format!("{inv} setup mcp lets you choose {}, shows its existing entry ({s}) and asks before replacing it", a.id));
                }
                _ => {
                    unreadable.push(a.id.clone());
                    hints.push(format!("fix or check {}, then run setup again", a.path));
                }
            }
        }
        if !unknown.is_empty() {
            hints.push(format!("{inv} setup mcp --list shows the app names"));
        }
        let parts: Vec<String> = [
            ("registered in", &configured),
            ("not registered in", &missing),
            ("different entry in", &diff),
            ("can't read the config of", &unreadable),
            ("unknown app", &unknown),
        ]
        .iter()
        .filter(|(_, ids)| !ids.is_empty())
        .map(|(label, ids)| format!("{label} {}", ids.join(", ")))
        .collect();
        c.detail = parts.join("; ");
        c.hint = hints.join("; ");
        let failing = missing.len() + diff.len() + unreadable.len() + unknown.len() > 0;
        c.status = if failing { FAIL } else { OK }.into();
        if !missing.is_empty() {
            let tool = self.clone();
            let ids = missing.clone();
            c.fix = Some(Fix {
                action: format!("Register {} in {}", self.name, missing.join(", ")),
                run: Arc::new(move |w: &mut dyn Write| {
                    let mut args = ids.clone();
                    args.push("--offline".into());
                    let (mut out, mut note) = (Vec::new(), Vec::new());
                    let r = register::run(
                        &tool.name,
                        &tool.command,
                        &tool.launch,
                        &args,
                        tool.catalog(),
                        &mut &b""[..],
                        &mut out,
                        &mut note,
                    );
                    let _ = w.write_all(&note);
                    let _ = w.write_all(&out);
                    r.map_err(|e| e.0)
                }),
            });
        }
        c
    }
}

/// Offers the fix of every check that is not ok (but the one named skip): planned on a
/// dry run, asked unless --yes, the outcome recorded in rep. Returns whether any fix ran,
/// so the caller checks again.
fn apply(
    rep: &mut Report,
    opt: &Options,
    input: &mut dyn BufRead,
    errw: &mut dyn Write,
    skip: &str,
) -> bool {
    let mut ran = false;
    for c in rep.checks.clone() {
        let Some(fix) = c
            .fix
            .filter(|_| c.status != OK && c.status != INFO && c.name != skip)
        else {
            continue;
        };
        if opt.dry_run {
            rep.planned.push(fix.action);
            continue;
        }
        if !opt.yes && !ask(input, errw, &fix.action) {
            rep.declined.push(fix.action);
            continue;
        }
        ran = true;
        let _ = writeln!(errw, "{}…", fix.action);
        match (fix.run)(errw) {
            Ok(()) => rep.fixed.push(fix.action),
            Err(e) => rep.failed.push(format!("{}: {e}", fix.action)),
        }
    }
    ran
}

/// Prints update's result (JSON with --json; a failure on errw) and returns code.
fn update_done(
    out: &mut dyn Write,
    errw: &mut dyn Write,
    json: bool,
    inv: &str,
    code: i32,
    note: String,
    rep: &mut serde_json::Value,
) -> i32 {
    rep["exit"] = code.into();
    rep["note"] = note.clone().into();
    if json {
        let _ = writeln!(out, "{}", serde_json::to_string_pretty(rep).expect("JSON"));
    } else if code == EXIT_FAILED {
        let _ = writeln!(errw, "{inv}: {note}");
    } else {
        let _ = writeln!(out, "{note}");
    }
    code
}

/// One writer shared as both the output and the notice stream of a call.
struct Both<'a>(std::cell::RefCell<&'a mut dyn Write>);

impl Write for &Both<'_> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.borrow_mut().write(buf)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.0.borrow_mut().flush()
    }
}

/// The detail of the named check, or "" when the report has none.
fn detail(checks: &[Check], name: &str) -> String {
    checks
        .iter()
        .find(|c| c.name == name)
        .map(|c| c.detail.clone())
        .unwrap_or_default()
}

fn ask(input: &mut dyn BufRead, w: &mut dyn Write, action: &str) -> bool {
    let _ = write!(w, "{action}? [Y/n] ");
    let _ = w.flush();
    let mut line = String::new();
    match input.read_line(&mut line) {
        Ok(0) | Err(_) => {
            let _ = writeln!(w);
            false
        }
        Ok(_) => matches!(line.trim().to_lowercase().as_str(), "" | "y" | "yes"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::register::tests::fixture;

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    fn handled(tool: &Tool, a: &[&str]) -> (Option<i32>, String, String) {
        let (mut out, mut errw) = (Vec::new(), Vec::new());
        let code = tool.handle(&args(a), Some(&mut &b""[..]), &mut out, &mut errw);
        (
            code,
            String::from_utf8(out).unwrap(),
            String::from_utf8(errw).unwrap(),
        )
    }

    #[test]
    fn handle_shared_commands() {
        let (home, _g) = fixture();
        std::fs::create_dir(home.path().join(".cursor")).unwrap();
        let tool = Tool::new("demo", "/opt/demo", &["mcp"]);
        for a in [
            &[][..],
            &["mcp"],
            &["help"],
            &["help", "run"],
            &["run", "doctor"],
            &["help", "mcp"],
            &["help", "doctor", "x"],
        ] {
            assert_eq!(handled(&tool, a).0, None, "{a:?}");
        }
        for (a, want) in [
            (&["help", "doctor"][..], "demo doctor"),
            (&["setup", "--help"], "demo setup [engine | mcp]"),
            (&["help", "install"], "demo setup [engine | mcp]"),
            (&["install", "-h"], "demo install ..."),
            (&["help", "uninstall"], "demo uninstall [engine | mcp]"),
            (&["help", "update"], "demo update [options]"),
        ] {
            let (code, out, _) = handled(&tool, a);
            assert!(code == Some(EXIT_OK) && out.contains(want), "{a:?}: {out}");
        }
        let (code, _, errw) = handled(&tool, &["install", "mcp", "cursor", "-y", "--offline"]);
        assert_eq!(code, Some(EXIT_OK), "{errw}");
        let config = std::fs::read_to_string(home.path().join(".cursor/mcp.json")).unwrap();
        assert!(config.contains("\"demo\""), "{config}");
        assert_eq!(
            handled(&tool, &["uninstall", "mcp", "cursor", "--offline"]).0,
            Some(EXIT_OK)
        );
        let config = std::fs::read_to_string(home.path().join(".cursor/mcp.json")).unwrap();
        assert!(!config.contains("\"demo\""), "{config}");
        for (a, want) in [
            (&["mcp", "add", "cursor"][..], "demo setup mcp"),
            (&["mcp", "remove"], "demo uninstall mcp"),
            (&["help", "mcp", "add"], "demo setup mcp"),
            (&["setup", "--no-mcp"], "unknown argument"),
            (&["setup", "engine", "x"], "not engine"),
            (&["setup", "--list", "-y"], "--list takes"),
            (&["uninstall", "--list"], "unknown argument"),
            (&["uninstall", "--json"], "unknown argument"),
            (&["setup", "--print", "-y"], "--print takes"),
        ] {
            let (code, _, errw) = handled(&tool, a);
            assert!(
                code == Some(EXIT_USAGE) && errw.contains(want),
                "{a:?}: {code:?} {errw}"
            );
        }
    }

    #[test]
    fn setup_registers_then_doctor_passes() {
        let (home, _g) = fixture();
        std::fs::create_dir(home.path().join(".cursor")).unwrap();
        let mut tool = Tool::new("peek", "/bin/peek", &["mcp"]);
        tool.checks = Some(Arc::new(|| vec![Check::new("backend", OK, "found")]));
        let (mut out, mut errw) = (Vec::new(), Vec::new());
        assert_eq!(tool.doctor(&[], &mut out, &mut errw), EXIT_FAILED);
        let text = String::from_utf8(out).unwrap();
        assert!(
            text.contains("not registered in cursor") && text.contains("setup can fix 1"),
            "{text}"
        );

        let mut out = Vec::new();
        assert_eq!(
            tool.setup(
                &args(&["--dry-run", "--offline"]),
                &mut &b""[..],
                &mut out,
                &mut Vec::new()
            ),
            EXIT_REMAINING
        );
        assert!(
            String::from_utf8(out)
                .unwrap()
                .contains("Dry run: 1 change(s) planned")
        );

        // The wizard lists the detected apps; 1 picks cursor.
        let (mut out, mut errw) = (Vec::new(), Vec::new());
        let code = tool.setup(&args(&["--offline"]), &mut &b"1\n"[..], &mut out, &mut errw);
        let text = String::from_utf8(out).unwrap();
        let progress = String::from_utf8(errw).unwrap();
        assert_eq!(code, EXIT_OK, "{text}");
        assert!(
            progress.contains("1. cursor (Available)")
                && text.contains("Fixed: Register peek: registered in cursor")
                && text.contains("2 passed, 1 fixed"),
            "{text}{progress}"
        );

        let mut out = Vec::new();
        assert_eq!(
            tool.doctor(&args(&["--json"]), &mut out, &mut Vec::new()),
            EXIT_OK
        );
        let v: serde_json::Value = serde_json::from_slice(&out).unwrap();
        assert_eq!(v["checks"][1]["status"], "ok");
    }

    #[test]
    fn usage_and_bad_arguments() {
        let tool = Tool::new("desk", "/bin/desk", &["mcp"]);
        let mut out = Vec::new();
        assert_eq!(
            tool.doctor(&args(&["--help"]), &mut out, &mut Vec::new()),
            EXIT_OK
        );
        let text = String::from_utf8(out).unwrap();
        assert!(
            text.contains("desk doctor [--json]") && !text.contains("SCOPE"),
            "{text}"
        );
        assert_eq!(
            tool.setup(
                &args(&["--bogus"]),
                &mut &b""[..],
                &mut Vec::new(),
                &mut Vec::new()
            ),
            EXIT_USAGE
        );
        assert_eq!(
            tool.setup(
                &args(&["engine", "cursor"]),
                &mut &b""[..],
                &mut Vec::new(),
                &mut Vec::new()
            ),
            EXIT_USAGE
        );
    }

    #[test]
    fn update_checks() {
        let mut tool = Tool::new("demo", "/bin/demo", &["mcp"]);
        tool.version = "1.0.0".into();
        let run = |tool: &Tool, a: &[&str]| {
            let (mut out, mut errw) = (Vec::new(), Vec::new());
            let code = tool.update(&args(a), &mut &b""[..], &mut out, &mut errw);
            out.extend(errw);
            (code, String::from_utf8(out).unwrap())
        };
        let (code, text) = run(&tool, &[]);
        assert!(code == EXIT_OK && text.contains("local build"), "{text}");
        tool.release = "o/r".into();
        let api = crate::update::tests::serve("v1.0.0", vec![], true);
        // SAFETY: tests that read MCPKIT_RELEASE_API run in this one test.
        unsafe { std::env::set_var("MCPKIT_RELEASE_API", &api) };
        let (code, text) = run(&tool, &["--dry-run"]);
        assert!(code == EXIT_OK && text.contains("up to date"), "{text}");
        let api = crate::update::tests::serve("v1.2.0", vec![], true);
        unsafe { std::env::set_var("MCPKIT_RELEASE_API", &api) };
        let (code, text) = run(&tool, &["--dry-run", "--json"]);
        let v: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert!(code == EXIT_REMAINING && v["latest"] == "1.2.0", "{text}");
        let (code, text) = run(&tool, &[]);
        assert!(code == EXIT_OK && text.contains("kept"), "{text}");
        let (code, text) = run(&tool, &["-y"]);
        assert!(
            code == EXIT_FAILED && text.contains("has no demo-"),
            "{text}"
        );
        unsafe { std::env::remove_var("MCPKIT_RELEASE_API") };
    }

    #[test]
    fn scopes_and_uninstall() {
        use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
        let (home, _g) = fixture();
        std::fs::create_dir(home.path().join(".cursor")).unwrap();
        static INSTALLED: AtomicBool = AtomicBool::new(false);
        let mut tool = Tool::new("peek", "/bin/peek", &["mcp"]);
        tool.checks = Some(Arc::new(|| {
            let mut c = Check::new("backend", OK, "found");
            if !INSTALLED.load(SeqCst) {
                c = Check::new("backend", FAIL, "missing");
                c.fix = Some(Fix {
                    action: "Install the backend".into(),
                    run: Arc::new(|_: &mut dyn Write| {
                        INSTALLED.store(true, SeqCst);
                        Ok(())
                    }),
                });
            }
            vec![c]
        }));
        tool.removals = Some(Arc::new(|| {
            if !INSTALLED.load(SeqCst) {
                return vec![Check::new("backend", OK, "not installed")];
            }
            let mut c = Check::new("backend", WARN, "installed");
            c.fix = Some(Fix {
                action: "Remove the backend".into(),
                run: Arc::new(|_: &mut dyn Write| {
                    INSTALLED.store(false, SeqCst);
                    Ok(())
                }),
            });
            vec![c]
        }));
        let run = |cmd: &str, a: &[&str]| {
            let (mut out, mut errw) = (Vec::new(), Vec::new());
            let a = args(a);
            let code = if cmd == "setup" {
                tool.setup(&a, &mut &b""[..], &mut out, &mut errw)
            } else {
                tool.uninstall(&a, &mut &b""[..], &mut out, &mut errw)
            };
            out.extend(errw);
            (code, String::from_utf8(out).unwrap())
        };
        let config = home.path().join(".cursor/mcp.json");
        let (code, text) = run("setup", &["engine", "-y"]);
        assert!(
            code == EXIT_OK && INSTALLED.load(SeqCst) && !config.exists(),
            "{text}"
        );
        let (code, text) = run("setup", &["mcp", "-y", "--offline"]);
        assert!(code == EXIT_OK && config.exists(), "{text}");
        let (code, text) = run("uninstall", &["--dry-run", "--offline"]);
        assert!(
            code == EXIT_REMAINING
                && text.contains("cursor: would be removed")
                && text.contains("would: Remove the backend"),
            "{text}"
        );
        let (code, text) = run("uninstall", &["-y", "--offline"]);
        assert!(
            code == EXIT_OK
                && !INSTALLED.load(SeqCst)
                && text.contains("Removed: Remove the backend"),
            "{text}"
        );
        assert!(
            !std::fs::read_to_string(&config)
                .unwrap()
                .contains("\"peek\"")
        );
        let (code, text) = run("uninstall", &["-y", "--offline"]);
        assert!(
            code == EXIT_OK && text.contains("not registered in any"),
            "{text}"
        );
    }
}
