pub mod cli;
pub mod config;
pub mod lease;
pub mod mcp;
pub mod out;
pub mod peak;
pub mod policy;
pub mod signals;
pub mod top;
pub mod units;

pub const SKILL: &str = include_str!("../skills/spawnck/SKILL.md");
