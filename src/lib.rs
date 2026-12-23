pub mod classify;
pub mod config;
pub mod engine;
pub mod hosts;
pub mod metrics;
pub mod rules;
pub mod runner;
pub mod spill;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
