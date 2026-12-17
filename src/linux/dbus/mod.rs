//! Minimal D-Bus client: just what the tray icon, menu, notifications, and theme lookup need.

mod conn;
pub mod wire;

pub use conn::Connection;
pub use wire::{Message, Writer};
