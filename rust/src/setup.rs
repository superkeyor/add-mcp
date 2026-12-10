//! `TOOL doctor` and `TOOL setup`: run the tool's checks plus MCP registration, offer
//! each available fix, check again, and report what passed, what was fixed and what
//! still needs the user.

use crate::register::{self, different};
use serde::Serialize;
use std::io::{BufRead, Write};
use std::sync::Arc;

pub const OK: &str = "ok";
pub const WARN: &str = "warn";
pub const FAIL: &str = "fail";
pub const INFO: &str = "info";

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
    pub checks: Option<Checks>,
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
    no_mcp: bool,
    offline: bool,
    clients: Vec<String>,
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

    fn parse(
        &self,
        args: &[String],
        doctor: bool,
        out: &mut dyn Write,
        errw: &mut dyn Write,
    ) -> Result<Options, i32> {
        let tool = self.invoke();
        let usage = if doctor {
            // Rust tools take no SCOPE (vba's APP is Python-only).
            crate::DOCTOR_USAGE
                .replace("SCOPELINE\n", "")
                .replace("SCOPE ", "")
        } else {
            crate::SETUP_USAGE.to_string()
        };
        let mut opt = Options::default();
        for a in args {
            match a.as_str() {
                "-h" | "--help" | "help" => {
                    let _ = write!(out, "{}", usage.replace("TOOL", tool));
                    return Err(EXIT_OK);
                }
                "--json" => opt.json = true,
                "--dry-run" if !doctor => opt.dry_run = true,
                "-y" | "--yes" if !doctor => opt.yes = true,
                "--no-mcp" if !doctor => opt.no_mcp = true,
                "--offline" if !doctor => opt.offline = true,
                a if !doctor && !a.starts_with('-') => opt.clients.push(a.into()),
                a => {
                    let cmd = if doctor { "doctor" } else { "setup" };
                    let _ = writeln!(
                        errw,
                        "{tool}: unknown argument \"{a}\"; see {tool} {cmd} --help"
                    );
                    return Err(EXIT_USAGE);
                }
            }
        }
        if opt.no_mcp && !opt.clients.is_empty() {
            let _ = writeln!(errw, "{tool}: choose CLIENT or --no-mcp");
            return Err(EXIT_USAGE);
        }
        Ok(opt)
    }

    /// The tool's checks plus MCP registration. Only the first registration lookup may
    /// use the network; later ones use the refreshed cache.
    fn run_checks(&self, opt: &Options, first: bool, notice: &mut dyn Write) -> Vec<Check> {
        let mut list = self.checks.as_ref().map(|c| c()).unwrap_or_default();
        if !opt.no_mcp {
            list.push(self.registration(&opt.clients, opt.offline && first || !first, notice));
        }
        list
    }

    /// Runs the commands every tool shares when args name one of them: doctor, setup,
    /// mcp add and mcp remove, and their help (`help doctor` is `doctor --help`, `help mcp
    /// add` is `mcp add --help`). Returns the exit status, or None for any other args,
    /// which the tool handles itself; `mcp` alone, which serves MCP, is the tool's own.
    /// input None reads questions from stdin, locked only when a shared command runs: a
    /// tool's MCP server reads stdin meanwhile, and its tools may call this for every command.
    pub fn handle(
        &self,
        args: &[String],
        input: Option<&mut dyn BufRead>,
        out: &mut dyn Write,
        errw: &mut dyn Write,
    ) -> Option<i32> {
        let words: Vec<&str> = args.iter().map(String::as_str).collect();
        let owned;
        let args: &[String] = match words.as_slice() {
            ["help", cmd @ ("doctor" | "setup")] => {
                owned = vec![cmd.to_string(), "--help".to_string()];
                &owned
            }
            ["help", "mcp", cmd @ ("add" | "remove")] => {
                owned = vec!["mcp".to_string(), cmd.to_string(), "--help".to_string()];
                &owned
            }
            ["help", _, ..] => return None,
            _ => args,
        };
        if args.first().map(String::as_str) == Some("doctor") {
            return Some(self.doctor(&args[1..], out, errw));
        }
        let setup = args.first().map(String::as_str) == Some("setup");
        let sub = match args {
            _ if setup => "",
            [mcp, sub, ..] if mcp == "mcp" && (sub == "add" || sub == "remove") => sub.as_str(),
            _ => return None,
        };
        let mut locked;
        let input: &mut dyn BufRead = match input {
            Some(i) => i,
            None => {
                locked = std::io::stdin().lock();
                &mut locked
            }
        };
        if setup {
            return Some(self.setup(&args[1..], input, out, errw));
        }
        let result = if sub == "add" {
            crate::register::run(
                &self.name,
                &self.command,
                &self.launch,
                &args[2..],
                self.catalog(),
                input,
                out,
                errw,
            )
        } else {
            crate::register::remove(&self.name, &args[2..], self.catalog(), input, out, errw)
        };
        match result {
            Ok(()) => Some(EXIT_OK),
            Err(e) => {
                let _ = writeln!(errw, "{}: {e}", self.invoke());
                Some(EXIT_FAILED)
            }
        }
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
        let opt = match self.parse(args, true, out, errw) {
            Ok(o) => o,
            Err(code) => return code,
        };
        let rep = self.report(errw);
        self.print(out, &rep, opt.json, false);
        rep.exit
    }

    /// `TOOL setup ARGS`; returns the exit status. Questions go to errw and are answered
    /// from input: an empty line accepts, end of input declines.
    pub fn setup(
        &self,
        args: &[String],
        input: &mut dyn BufRead,
        out: &mut dyn Write,
        errw: &mut dyn Write,
    ) -> i32 {
        let opt = match self.parse(args, false, out, errw) {
            Ok(o) => o,
            Err(code) => return code,
        };
        let mut rep = Report {
            checks: self.run_checks(&opt, true, errw),
            ..Default::default()
        };
        let mut ran = false;
        for c in rep.checks.clone() {
            let Some(fix) = c.fix.filter(|_| c.status != OK && c.status != INFO) else {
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
        if ran {
            let _ = writeln!(errw, "Checking again…");
            rep.checks = self.run_checks(&opt, false, errw);
        }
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
        self.print(out, &rep, opt.json, true);
        rep.exit
    }

    fn print(&self, w: &mut dyn Write, rep: &Report, as_json: bool, setup: bool) {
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
        for (label, items) in [
            ("Fixed", &rep.fixed),
            ("Declined", &rep.declined),
            ("Failed", &rep.failed),
        ] {
            for item in items {
                let _ = writeln!(w, "{label}: {item}");
            }
        }
        if !setup && fixable > 0 {
            let _ = writeln!(w, "\n{} setup can fix {fixable} of these.", self.invoke());
        } else if setup && !rep.planned.is_empty() {
            let _ = writeln!(
                w,
                "\nDry run: {} fix(es) planned, nothing changed.",
                rep.planned.len()
            );
        } else if setup {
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
            name: "MCP registration".into(),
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
                c.hint = format!("{inv} mcp add --print shows the entry to add by hand");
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
                "{inv} mcp add --list shows the supported apps; {inv} mcp add --print the entry to add by hand"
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
                    hints.push(format!("{inv} mcp add {} shows the existing entry ({s}) and asks before replacing it", a.id));
                }
                _ => {
                    unreadable.push(a.id.clone());
                    hints.push(format!("fix or check {}, then run setup again", a.path));
                }
            }
        }
        if !unknown.is_empty() {
            hints.push(format!("{inv} mcp add --list shows the app names"));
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
            (&["setup", "--help"], "demo setup"),
            (&["help", "mcp", "add"], "Set up this MCP server"),
            (&["help", "mcp", "remove"], "Remove this MCP server"),
        ] {
            let (code, out, _) = handled(&tool, a);
            assert!(code == Some(EXIT_OK) && out.contains(want), "{a:?}: {out}");
        }
        let (code, _, errw) = handled(&tool, &["mcp", "add", "cursor", "--offline"]);
        assert_eq!(code, Some(EXIT_OK), "{errw}");
        let config = std::fs::read_to_string(home.path().join(".cursor/mcp.json")).unwrap();
        assert!(config.contains("\"demo\""), "{config}");
        assert_eq!(
            handled(&tool, &["mcp", "remove", "cursor", "--offline"]).0,
            Some(EXIT_OK)
        );
        let (code, _, errw) = handled(&tool, &["mcp", "add", "--bogus"]);
        assert!(
            code == Some(EXIT_FAILED) && errw.starts_with("demo: "),
            "{errw}"
        );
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
                .contains("Dry run: 1 fix(es) planned")
        );

        let mut out = Vec::new();
        let code = tool.setup(
            &args(&["--offline"]),
            &mut &b"\n"[..],
            &mut out,
            &mut Vec::new(),
        );
        let text = String::from_utf8(out).unwrap();
        assert_eq!(code, EXIT_OK, "{text}");
        assert!(
            text.contains("Fixed: Register peek in cursor") && text.contains("2 passed, 1 fixed"),
            "{text}"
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
                &args(&["--no-mcp", "cursor"]),
                &mut &b""[..],
                &mut Vec::new(),
                &mut Vec::new()
            ),
            EXIT_USAGE
        );
    }
}
