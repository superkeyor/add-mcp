//! mcptemplate's MCP server (stdio). Each tool is a CLI command: it builds the command's
//! arguments and runs it through `cli::run`, so both interfaces behave the same.

use crate::cli::{self, Outcome};
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock, Implementation, ServerCapabilities, ServerConfig};
use rmcp::{ErrorData, ServerHandler, ServiceExt, schemars, tool, tool_handler, tool_router};
use serde::Deserialize;

#[derive(Clone)]
pub struct Server;

type Res = Result<CallToolResult, ErrorData>;

#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HelpIn {
    /// "guide [SECTION[,SECTION]]" for the agent guide (default), or a command name.
    #[serde(default)]
    topic: String,
}

#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HelloIn {
    /// Who to greet (default: world).
    #[serde(default)]
    name: String,
}

fn fail(msg: impl std::fmt::Display) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(msg.to_string())])
}

impl Server {
    /// Runs a command and turns its outcome into a tool result.
    fn run(&self, args: Vec<String>) -> CallToolResult {
        match cli::run(&args) {
            Outcome::Json(v) => CallToolResult::success(vec![ContentBlock::text(
                serde_json::to_string_pretty(&v).unwrap_or_default(),
            )]),
            Outcome::Text(t) => CallToolResult::success(vec![ContentBlock::text(t)]),
            Outcome::Fail(t) | Outcome::Usage(t) => fail(t),
            Outcome::Exit(code) => fail(format!("exit status {code}")),
        }
    }
}

#[tool_router]
impl Server {
    #[tool(
        description = "Read the mcptemplate agent guide. Call this first.",
        annotations(read_only_hint = true)
    )]
    async fn help(&self, Parameters(p): Parameters<HelpIn>) -> Res {
        let topic: Vec<String> = if p.topic.trim().is_empty() {
            vec!["guide".into()]
        } else {
            p.topic.split_whitespace().map(str::to_string).collect()
        };
        Ok(self.run([vec!["help".to_string()], topic].concat()))
    }

    #[tool(
        description = "Read-only setup checks with the next step for each problem; `mcptemplate setup` in a terminal fixes what it can.",
        annotations(read_only_hint = true)
    )]
    async fn doctor(&self) -> Res {
        let report = crate::setup::tool().report(&mut std::io::sink());
        Ok(CallToolResult::success(vec![ContentBlock::text(
            serde_json::to_string_pretty(&report).unwrap_or_default(),
        )]))
    }

    #[tool(
        description = "Greet someone: the template's sample tool.",
        annotations(read_only_hint = true)
    )]
    async fn hello(&self, Parameters(p): Parameters<HelloIn>) -> Res {
        let mut a = vec!["hello".to_string()];
        if !p.name.is_empty() {
            a.push(p.name);
        }
        Ok(self.run(a))
    }
}

#[tool_handler]
impl ServerHandler for Server {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new(
                "mcptemplate",
                env!("CARGO_PKG_VERSION"),
            ))
            .with_instructions(crate::guide::instructions().to_string())
    }
}

/// Serves on stdin and stdout until the client closes the connection.
pub fn serve() -> Result<(), String> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    rt.block_on(async {
        let service = Server
            .serve(rmcp::transport::stdio())
            .await
            .map_err(|e| e.to_string())?;
        service.waiting().await.map_err(|e| e.to_string())?;
        Ok(())
    })
}
