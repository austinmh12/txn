//! What a page wants done after handling a key.

use crate::app::Page;
use crate::command::Command;

/// A destructive command awaiting a yes/no answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Confirm {
    /// Question shown to the user.
    pub message: String,
    /// Command run when the user answers yes.
    pub command: Command,
}

/// Result of handing a key to a page or form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reaction {
    /// The key meant nothing here; global shortcuts (such as `q`) may apply.
    Ignored,
    /// The key was used; nothing else to do.
    Handled,
    /// Run a command against the store.
    Run(Command),
    /// Ask before running a command.
    Confirm(Confirm),
    /// Show an error in the status line.
    Error(String),
    /// Show a success message in the status line.
    Notice(String),
    /// The user cancelled (Esc) the open form or prompt.
    Cancel,
    /// Make this the page shown on launch and save the settings file.
    SetStartPage(Page),
    /// Show this many lines in each Details pie and save the settings.
    SetPieSlices(u32),
    /// Save these words as the ones that need the same amount to match.
    SetAmountWords(Vec<String>),
    /// Save how many days Upcoming Transactions looks ahead (`None`: no
    /// limit).
    SetUpcomingDays(Option<u32>),
}

impl Reaction {
    /// Maps a "consumed" flag to [`Reaction::Handled`] or [`Reaction::Ignored`].
    pub fn handled_if(consumed: bool) -> Self {
        if consumed {
            Self::Handled
        } else {
            Self::Ignored
        }
    }
}
