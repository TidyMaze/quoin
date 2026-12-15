//! quoin-mcp: MCP server (rmcp) over a `quoin_control::Controller`.
//! Headless: the controller is a `CoreController`. Attached: a `RemoteController` talking to a running GUI.
pub mod server;
pub use server::CsvServer;
