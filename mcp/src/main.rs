//! `ao-mcp` — run by the dispatcher for `aoex mcp …` ([`aoex_mcp::cli`]).

fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::ExitCode::from(aoex_mcp::cli::main(&args))
}
