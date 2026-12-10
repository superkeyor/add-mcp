//! The command line. Each command returns an [`Outcome`]; the MCP tools run the same
//! commands through [`run`], so both interfaces behave the same.

use serde_json::Value;

const USAGE: &str = r#"mcptemplate - SUMMARY.

Usage:
    mcptemplate COMMAND [ARGS]
    hello [NAME]    greet NAME (default: world)
    doctor          check the setup and print the next step for each problem
    setup           fix what doctor finds and register the MCP server in your apps
    mcp             serve MCP on stdio; mcp add | mcp remove [CLIENT ...] registers it
    help            this help; help COMMAND; help guide [SECTION[,SECTION]]
    version         print the version
    -V, --version   print the version
    -h, --help      show this help

Notes:
    1. help COMMAND is the same as COMMAND --help.
    2. Exit status: 0 ok, 1 failure, 2 usage, 3 setup still needs the user.
    3. The agent guide: mcptemplate help guide.

Example:
    mcptemplate hello Ada
"#;

/// Help of each command, by its names.
const COMMAND_HELP: &[(&[&str], &str)] = &[
    (
        &["hello"],
        r#"Greet someone: the template's sample command.

Usage:
    mcptemplate hello [NAME]
    NAME          who to greet (default: world)
    -h, --help    show this help

Notes:
    1. Prints one line.

Example:
    mcptemplate hello Ada
"#,
    ),
    (
        &["mcp"],
        r#"Run mcptemplate's MCP server on stdio, or register it in apps.

Usage:
    mcptemplate mcp
    mcptemplate mcp add [CLIENT ...] [--all | --list | --print] [--offline]
    mcptemplate mcp remove [CLIENT ...] [--all] [--dry-run] [--offline]
    -h, --help    show this help

Notes:
    1. MCP clients start mcptemplate mcp themselves; mcp add writes that entry into their configs.
    2. mcptemplate help mcp add shows the options of add; likewise remove.

Example:
    mcptemplate mcp add --list
"#,
    ),
];

/// What a command produced; main prints it and exits with its status.
pub enum Outcome {
    /// JSON to print; exit 0.
    Json(Value),
    /// Text to print; exit 0.
    Text(String),
    /// A failure message; exit 1.
    Fail(String),
    /// Usage error text; exit 2.
    Usage(String),
    /// An exit status (the shared commands and mcp print themselves).
    Exit(i32),
}

fn command_help(cmd: &str) -> Option<&'static str> {
    COMMAND_HELP
        .iter()
        .find(|(names, _)| names.contains(&cmd))
        .map(|(_, t)| *t)
}

fn version() -> Outcome {
    Outcome::Text(format!("mcptemplate {}\n", env!("CARGO_PKG_VERSION")))
}

fn usage_err(msg: impl std::fmt::Display, cmd: &str) -> Outcome {
    Outcome::Usage(format!(
        "mcptemplate {cmd}: {msg}; see mcptemplate {cmd} --help"
    ))
}

/// Runs mcptemplate with args (without the program name).
pub fn run(args: &[String]) -> Outcome {
    let Some(cmd) = args.first().map(String::as_str) else {
        return Outcome::Text(USAGE.into());
    };
    let rest = &args[1..];
    match cmd {
        "-h" | "--help" => return Outcome::Text(USAGE.into()),
        "-V" | "--version" | "version" => return version(),
        _ => {}
    }
    // doctor, setup, mcp add, mcp remove and their help come from mcpkit.
    if let Some(code) =
        crate::setup::tool().handle(args, None, &mut std::io::stdout(), &mut std::io::stderr())
    {
        return Outcome::Exit(code);
    }
    if rest.iter().any(|a| a == "-h" || a == "--help")
        && let Some(h) = command_help(cmd)
    {
        return Outcome::Text(h.into());
    }
    match cmd {
        "help" => help(rest),
        "hello" => hello(rest),
        "mcp" => mcp(rest),
        c => Outcome::Usage(format!(
            "mcptemplate: unknown command {c:?}; see mcptemplate --help"
        )),
    }
}

fn help(rest: &[String]) -> Outcome {
    match rest.first().map(String::as_str) {
        None => Outcome::Text(USAGE.into()),
        Some("guide") => match crate::guide::text(&rest[1..].join("")) {
            Ok(t) => Outcome::Text(t),
            Err(e) => Outcome::Usage(format!("mcptemplate help guide: {e}")),
        },
        Some(c) => match command_help(c) {
            Some(h) => Outcome::Text(h.into()),
            None => Outcome::Usage(format!(
                "mcptemplate help: unknown command {c:?}; see mcptemplate --help"
            )),
        },
    }
}

fn hello(rest: &[String]) -> Outcome {
    match rest {
        [] => Outcome::Text("hello, world\n".into()),
        [name] if !name.starts_with('-') => Outcome::Text(format!("hello, {name}\n")),
        _ => usage_err("give at most one NAME", "hello"),
    }
}

fn mcp(rest: &[String]) -> Outcome {
    if let Some(a) = rest.first() {
        return usage_err(format!("unknown argument {a:?}"), "mcp");
    }
    match crate::mcp::serve() {
        Ok(()) => Outcome::Exit(0),
        Err(e) => Outcome::Fail(format!("mcptemplate mcp: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn commands() {
        assert!(matches!(run(&args(&["hello", "Ada"])), Outcome::Text(t) if t == "hello, Ada\n"));
        assert!(matches!(
            run(&args(&["hello", "a", "b"])),
            Outcome::Usage(_)
        ));
        assert!(
            matches!(run(&args(&["help", "hello"])), Outcome::Text(t) if t.starts_with("Greet"))
        );
        assert!(
            matches!(run(&args(&["hello", "--help"])), Outcome::Text(t) if t.starts_with("Greet"))
        );
        assert!(
            matches!(run(&args(&["help", "guide", "start"])), Outcome::Text(t) if t.starts_with("## start: "))
        );
        assert!(
            matches!(run(&args(&["version"])), Outcome::Text(t) if t.starts_with("mcptemplate "))
        );
        assert!(matches!(run(&args(&["nope"])), Outcome::Usage(_)));
        assert!(matches!(run(&args(&["mcp", "nope"])), Outcome::Usage(_)));
    }
}
