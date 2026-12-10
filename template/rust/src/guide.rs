//! The agent guide (docs/guide.md), shared by `mcptemplate help guide` and the MCP `help`
//! tool. Its first paragraph is the MCP server's instructions; mcpkit parses it.

use mcpkit::guide::Guide;
use std::sync::LazyLock;

/// The embedded guide; a malformed one is a packaging error, caught by the tests.
static GUIDE: LazyLock<Guide> = LazyLock::new(|| {
    Guide::parse(include_str!("../docs/guide.md")).expect("docs/guide.md is malformed")
});

/// The MCP server's instructions.
pub fn instructions() -> &'static str {
    GUIDE.instructions()
}

/// `mcptemplate help guide [SECTION[,SECTION]]`: topics is what follows "guide".
pub fn text(topics: &str) -> Result<String, String> {
    GUIDE.text(topics).map_err(|e| e.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guide() {
        assert!(instructions().starts_with("mcptemplate "));
        assert!(text("").unwrap().contains("## start: "));
        assert!(text("nope").is_err());
    }
}
