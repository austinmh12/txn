//! Suggestion list under an account or category name input.
//!
//! Replaces `<datalist>`, which mobile browsers show badly or not at all: the
//! list opens on focus or typing, the arrow keys move a highlight, Enter picks
//! it and Escape closes the list. The names themselves come from core's
//! `completions`.

/// A key the suggestion list reacts to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// `ArrowDown`: highlight the next suggestion.
    Down,
    /// `ArrowUp`: highlight the previous suggestion.
    Up,
    /// `Enter`: pick the highlighted suggestion.
    Enter,
    /// `Escape`: close the list.
    Escape,
}

impl Key {
    /// The key for a `KeyboardEvent.key` name, if the list uses it.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "ArrowDown" => Some(Self::Down),
            "ArrowUp" => Some(Self::Up),
            "Enter" => Some(Self::Enter),
            "Escape" => Some(Self::Escape),
            _ => None,
        }
    }
}

/// Whether the list is showing and which suggestion is highlighted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Suggest {
    open: bool,
    highlight: Option<usize>,
}

/// What a key press did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyOutcome {
    /// The list afterwards.
    pub state: Suggest,
    /// Index of the suggestion picked with Enter.
    pub picked: Option<usize>,
    /// The list used the key, so the browser's default (submitting the form,
    /// moving the caret) should be prevented.
    pub handled: bool,
}

impl Suggest {
    /// Whether the list is showing.
    #[must_use]
    pub fn is_open(self) -> bool {
        self.open
    }

    /// The highlighted suggestion's index.
    #[must_use]
    pub fn highlight(self) -> Option<usize> {
        self.highlight
    }

    /// The list showing with nothing highlighted: on focus or typing.
    #[must_use]
    pub fn opened() -> Self {
        Self {
            open: true,
            highlight: None,
        }
    }

    /// The list hidden: on blur, or after a pick.
    #[must_use]
    pub fn closed() -> Self {
        Self::default()
    }

    /// Applies `key` to a list of `count` suggestions.
    #[must_use]
    pub fn key(self, key: Key, count: usize) -> KeyOutcome {
        let unhandled = KeyOutcome {
            state: self,
            picked: None,
            handled: false,
        };
        match key {
            Key::Down | Key::Up if count == 0 => unhandled,
            Key::Down | Key::Up => {
                let highlight = match (key, self.highlight.filter(|&i| i < count)) {
                    (Key::Down, Some(i)) => (i + 1) % count,
                    (Key::Down, None) => 0,
                    (_, Some(i)) => (i + count - 1) % count,
                    (_, None) => count - 1,
                };
                KeyOutcome {
                    state: Self {
                        open: true,
                        highlight: Some(highlight),
                    },
                    picked: None,
                    handled: true,
                }
            }
            Key::Enter => match self.highlight.filter(|&i| self.open && i < count) {
                Some(index) => KeyOutcome {
                    state: Self::closed(),
                    picked: Some(index),
                    handled: true,
                },
                None => unhandled,
            },
            Key::Escape if self.open => KeyOutcome {
                state: Self::closed(),
                picked: None,
                handled: true,
            },
            Key::Escape => unhandled,
        }
    }
}

#[cfg(test)]
#[path = "tests/suggest.rs"]
mod tests;
