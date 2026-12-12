//! mcptemplate's own doctor checks and fixes; mcpkit adds MCP registration and runs
//! `mcptemplate doctor`, `mcptemplate setup`, `mcptemplate uninstall` and `mcptemplate update`.

use mcpkit::setup::{Check, INFO, Tool};
use std::sync::Arc;

/// The tool mcpkit runs the shared commands for.
pub fn tool() -> Tool {
    let exe = std::env::current_exe()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|_| "mcptemplate".into());
    let mut t = Tool::new("mcptemplate", &exe, &["mcp"]);
    t.checks = Some(Arc::new(checks));
    t.version = env!("CARGO_PKG_VERSION").into();
    // build.sh sets it for a published build; empty (a local build) leaves update alone.
    t.release = option_env!("MCPKIT_RELEASE_SOURCE").unwrap_or("").into();
    t
}

/// The tool's own checks: what it needs to work, each with the user's next step.
fn checks() -> Vec<Check> {
    vec![Check::new(
        "mcptemplate",
        INFO,
        format!(
            "{} ({}/{})",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS,
            std::env::consts::ARCH
        ),
    )]
}
