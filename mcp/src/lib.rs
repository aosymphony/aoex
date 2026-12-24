//! THE MCP SERVER OF AO — `aoex mcp serve` (the binary `ao-mcp`, which
//! the dispatcher runs for `aoex mcp …`): ONE server for every family
//! (MAIN ruling, obsv gap analysis §4.2.6), over stdio and streamable HTTP.
//!
//! * [`catalog`] — the installed families' commands as tools (pure);
//! * [`estate`] — what is read of the estate: specs, MCP files, the
//!   dry-run registry, the settings `aoex.mcp.*`;
//! * [`access`] — who asks (ao-user's answer) and what they see (the rights table);
//! * [`confirm`] — a change runs only after its dry run;
//! * [`exec`] — a tool runs as its command, through the dispatcher;
//! * [`server`] — the MCP handler (rmcp, the official Rust SDK);
//! * [`http`] — the HTTP listener: TLS only, signed-in sessions only;
//! * [`cli`] — the command line.

#![forbid(unsafe_code)]

pub mod access;
pub mod catalog;
pub mod cli;
pub mod confirm;
pub mod estate;
pub mod exec;
pub mod http;
pub mod server;
