//! An in-place rename of a category or account.

/// The row being renamed, its name before editing and the pending text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rename<Id> {
    /// Id of the row being renamed.
    pub id: Id,
    /// Name before the rename, used in the status message.
    pub original: String,
    /// Text of the rename input.
    pub text: String,
}

impl<Id> Rename<Id> {
    /// Starts renaming `id`, with the input pre-filled with `name`.
    pub fn new(id: Id, name: &str) -> Self {
        Self {
            id,
            original: name.to_owned(),
            text: name.to_owned(),
        }
    }

    /// The pending name without surrounding whitespace.
    pub fn trimmed_text(&self) -> &str {
        self.text.trim()
    }
}

#[cfg(test)]
#[path = "tests/rename.rs"]
mod tests;
