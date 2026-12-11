//! The status line showing the outcome of the last action.

use std::fmt::Display;

/// Whether the last action succeeded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusKind {
    /// Shown in green.
    Success,
    /// Shown in red.
    Error,
    /// Progress, shown plainly (e.g. "Signing in…").
    Info,
}

impl StatusKind {
    /// CSS classes of the status line.
    pub const fn css_class(self) -> &'static str {
        match self {
            Self::Success => "status ok",
            Self::Error => "status err",
            Self::Info => "status info",
        }
    }
}

/// A message in the status line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    /// Success or error.
    pub kind: StatusKind,
    /// Message text.
    pub text: String,
}

impl Status {
    /// A success message.
    pub fn success(text: impl Into<String>) -> Self {
        Self {
            kind: StatusKind::Success,
            text: text.into(),
        }
    }

    /// A progress message.
    pub fn info(text: impl Into<String>) -> Self {
        Self {
            kind: StatusKind::Info,
            text: text.into(),
        }
    }

    /// An error message from any displayable error.
    pub fn error(error: &impl Display) -> Self {
        Self {
            kind: StatusKind::Error,
            text: error.to_string(),
        }
    }
}

#[cfg(test)]
#[path = "tests/status.rs"]
mod tests;
