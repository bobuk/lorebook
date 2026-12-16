//! Exit codes (decision 9): one fixed table.
//!
//! 0 done · 1 failed · 2 bad arguments · 3 not found · 4 check found problems ·
//! 5 stale base · 6 refused by a rule of the memory · 7 the memory belongs to cm

use lorebook_core::Error;

/// A failure with its exit code.
#[derive(Debug)]
pub struct Fail {
    pub code: i32,
    pub message: String,
}

impl Fail {
    pub fn new(code: i32, message: impl Into<String>) -> Fail {
        Fail {
            code,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for Fail {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Fail {}

/// The exit code of an error.
pub fn code(e: &anyhow::Error) -> i32 {
    if let Some(f) = e.downcast_ref::<Fail>() {
        return f.code;
    }
    match e.downcast_ref::<Error>() {
        Some(Error::NotFound(_)) => 3,
        Some(Error::Stale { .. }) => 5,
        Some(Error::Rule(_)) | Some(Error::File { .. }) | Some(Error::Config(_)) => 6,
        _ => 1,
    }
}
