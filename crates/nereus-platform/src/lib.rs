//! macOS integration for NEREUS.
//!
//! Everything that touches the operating system lives here, behind small,
//! testable interfaces:
//!
//! - [`guard`]: decides whether a path may be removed at all.
//! - [`remove`]: moves items to the Trash or deletes them, re-checking the
//!   guard immediately before acting.
//! - [`usage`]: measures disk usage without following symlinks or crossing
//!   volumes.
//! - [`dirs`]: well-known per-user macOS directories.
//! - [`tool`]: locates and runs external programs without a shell.
//! - [`system`]: macOS version and battery information.

pub mod dirs;
pub mod guard;
pub mod remove;
pub mod system;
pub mod tool;
pub mod usage;

pub use dirs::UserDirs;
pub use guard::{GuardError, Protection, SafetyGuard};
pub use remove::{RemoveError, Remover};
pub use usage::{Usage, disk_usage, walk};
