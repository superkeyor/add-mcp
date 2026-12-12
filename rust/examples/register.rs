//! The `setup mcp` (register) adapter that scripts/smoke.py tests, as cmd/register is for Go:
//! register CATALOG SERVER COMMAND [LAUNCH_ARG ...] -- [ADD_OPTIONS]

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 6 {
        eprintln!("Usage: register CATALOG SERVER COMMAND [LAUNCH_ARG ...] -- [ADD_OPTIONS]");
        return ExitCode::from(2);
    }
    let Some(split) = args[4..].iter().position(|a| a == "--").map(|p| p + 4) else {
        eprintln!("missing --");
        return ExitCode::from(2);
    };
    let result = std::fs::read(&args[1])
        .map_err(mcpkit::Error::from)
        .and_then(|bundle| {
            mcpkit::register::run(
                &args[2],
                &args[3],
                &args[4..split],
                &args[split + 1..],
                &bundle,
                &mut std::io::stdin().lock(),
                &mut std::io::stdout(),
                &mut std::io::stderr(),
            )
        });
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
