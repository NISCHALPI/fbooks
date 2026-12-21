//! The terms of service and privacy agreement. Everyone agrees before using anything.

/// Raise this whenever `terms.md` changes in meaning: everyone is then asked to agree again.
pub const VERSION: i32 = 1;

pub const TEXT: &str = include_str!("../terms.md");
