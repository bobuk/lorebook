//! Exit codes (decision 9): one fixed table.
//!
//! 0 done · 1 failed · 2 bad arguments · 3 not found · 4 check found problems ·
//! 5 stale base · 6 refused by a rule of the memory · 7 the memory belongs to cm ·
//! 8 done, with new warnings (never an error: a write is saved)

use lorebook_core::Error;

/// The exit code of a command that did its work and has something to look at: similar
/// records or a lesson that never applies.
pub const WARNED: i32 = 8;

/// A failure with its exit code.
#[derive(Debug)]
pub struct Fail {
    pub code: i32,
    pub message: String,
    /// What --json adds to the message.
    pub details: Option<serde_json::Map<String, serde_json::Value>>,
}

impl Fail {
    pub fn new(code: i32, message: impl Into<String>) -> Fail {
        Fail {
            code,
            message: message.into(),
            details: None,
        }
    }

    pub fn with(mut self, key: &str, value: serde_json::Value) -> Fail {
        self.details.get_or_insert_default().insert(key.into(), value);
        self
    }
}

impl std::fmt::Display for Fail {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Fail {}

/// An error as --json prints it.
pub fn json(e: &anyhow::Error) -> serde_json::Value {
    let mut out = serde_json::json!({ "error": format!("{e:#}"), "exit": code(e) });
    if let Some(Error::Budget { budget, minimum }) = e.downcast_ref::<Error>() {
        out["budget"] = (*budget).into();
        out["minimum_budget"] = (*minimum).into();
    }
    if let (Some(all), Some(more)) = (
        out.as_object_mut(),
        e.downcast_ref::<Fail>().and_then(|f| f.details.clone()),
    ) {
        all.extend(more);
    }
    out
}

/// The exit code of an error.
pub fn code(e: &anyhow::Error) -> i32 {
    if let Some(f) = e.downcast_ref::<Fail>() {
        return f.code;
    }
    match e.downcast_ref::<Error>() {
        Some(Error::NotFound(_)) => 3,
        Some(Error::Stale { .. }) => 5,
        Some(Error::Rule(_)) | Some(Error::Budget { .. }) | Some(Error::File { .. }) | Some(Error::Config(_)) => 6,
        _ => 1,
    }
}
