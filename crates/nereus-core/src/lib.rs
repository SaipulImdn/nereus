//! Shared building blocks for NEREUS.
//!
//! `nereus-core` holds the pieces every other NEREUS crate agrees on:
//!
//! - [`config`]: the user configuration file format and how it is located.
//! - [`plan`]: removal plans, the inert description of what a cleanup would do.
//! - [`size`]: human-readable byte sizes.
//! - [`parallel`]: a small scoped-thread `par_map` for file system walks.
//! - [`error`]: structured error types returned by this crate.
//!
//! This crate is deliberately free of terminal, CLI and platform concerns so
//! that feature crates and front ends can depend on it without pulling in
//! presentation or operating-system code.

pub mod config;
pub mod error;
pub mod parallel;
pub mod plan;
pub mod size;

pub use config::{Config, ConfigSource, LogLevel, RemovalMode};
pub use error::ConfigError;
pub use parallel::par_map;
pub use plan::{Plan, PlanItem};
pub use size::format_bytes;
