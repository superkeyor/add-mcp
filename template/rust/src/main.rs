use mcptemplate::cli::{Outcome, run};
use std::io::Write;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut out = std::io::stdout();
    let code = match run(&args) {
        Outcome::Json(v) => {
            let _ = writeln!(
                out,
                "{}",
                serde_json::to_string_pretty(&v).unwrap_or_default()
            );
            0
        }
        Outcome::Text(t) => {
            let _ = write!(out, "{t}");
            0
        }
        Outcome::Fail(msg) => {
            eprintln!("{msg}");
            1
        }
        Outcome::Usage(msg) => {
            eprintln!("{msg}");
            2
        }
        Outcome::Exit(code) => code,
    };
    let _ = out.flush();
    ExitCode::from(code.clamp(0, 255) as u8)
}
