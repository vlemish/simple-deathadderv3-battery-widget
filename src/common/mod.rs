//! Platform-independent parts: the mouse protocol, the app state, and the drawing.

pub mod graphics;
pub mod palette;
pub mod protocol;
pub mod state;

/// Battery level changes slowly; clicking the icon reads it on demand.
pub const POLL_INTERVAL_SECS: u64 = 20 * 60;
/// Device-change notifications come in bursts; refresh once they settle.
pub const DEVICE_CHANGE_DELAY_SECS: u64 = 2;
