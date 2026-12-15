use crate::protocol::{Command, ControlError, Event, Reply};

/// What a host (GUI or headless engine) implements. One command in, one reply out.
/// The transport serializes calls (one at a time) so a GUI implementation may forward each call to its UI thread
/// and block on the answer. Permissions (per-tab agent write switch), the path sandbox and the strict-save refusal
/// are the host's duty: the agent never sees a command that changes permissions.
pub trait Controller: Send {
    fn execute(&mut self, cmd: Command) -> Result<Reply, ControlError>;
    /// Events since the last call (edits made by the agent, tabs opened...). Default: none.
    fn drain_events(&mut self) -> Vec<Event> { Vec::new() }
    /// A control client authenticated (GUI: show the 'Agent connected' badge).
    fn on_agent_connected(&mut self, _client: &str) {}
    fn on_agent_disconnected(&mut self) {}
}
