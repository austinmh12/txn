//! State of the Import page: the chosen file, its rows, and the answers for
//! missing accounts.

use txn_core::Snapshot;
use txn_core::import::{Answer, ImportError, ImportSession, parse_csv};

use super::api::ApiRequest;
use super::error::UiError;

/// Something the user did on the Import page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportAction {
    /// A file was chosen and read.
    Loaded {
        /// The file's name.
        name: String,
        /// Its contents.
        text: String,
    },
    /// A chosen file could not be read.
    ReadFailed {
        /// The file's name.
        name: String,
        /// Why.
        error: String,
    },
    /// The default account box changed.
    SetDefault(String),
    /// The answer box changed.
    SetAnswer(String),
    /// "Use account": answer the current question with the typed account.
    UseAnswer,
    /// "Skip": use the row's description as the account.
    Skip,
    /// "Skip all": use descriptions for every remaining missing account.
    SkipAll,
    /// The import was saved.
    Imported,
}

/// Import page state.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportState {
    /// Name of the chosen file.
    pub file_name: Option<String>,
    /// Rows and answers of a readable file.
    pub session: Option<ImportSession>,
    /// Why the file cannot be imported: a summary, then one line per row.
    pub problems: Vec<String>,
    /// Default account typed so far.
    pub default_account: String,
    /// Account typed for the current question.
    pub answer: String,
}

impl ImportState {
    /// Applies an action.
    ///
    /// # Errors
    ///
    /// A message for the status line when an answer is blank.
    pub fn apply(&mut self, action: ImportAction) -> Result<(), String> {
        match action {
            ImportAction::Loaded { name, text } => {
                self.file_name = Some(name);
                self.answer.clear();
                match parse_csv(&text) {
                    Ok(rows) => {
                        let mut session = ImportSession::new(rows);
                        session.set_default_account(&self.default_account);
                        self.session = Some(session);
                        self.problems.clear();
                    }
                    Err(error) => {
                        self.session = None;
                        self.problems = problems(&error);
                    }
                }
            }
            ImportAction::ReadFailed { name, error } => {
                self.session = None;
                self.problems = vec![format!("Could not read \"{name}\": {error}")];
                self.file_name = Some(name);
            }
            ImportAction::SetDefault(name) => {
                if let Some(session) = &mut self.session {
                    session.set_default_account(&name);
                }
                self.default_account = name;
            }
            ImportAction::SetAnswer(text) => self.answer = text,
            ImportAction::UseAnswer => {
                self.answer_current(Answer::Account(self.answer.clone()))?;
                self.answer.clear();
            }
            ImportAction::Skip => self.answer_current(Answer::Memo)?,
            ImportAction::SkipAll => {
                if let Some(session) = &mut self.session {
                    session.skip_all();
                }
            }
            ImportAction::Imported => {
                self.session = None;
                self.file_name = None;
                self.problems.clear();
            }
        }
        Ok(())
    }

    fn answer_current(&mut self, answer: Answer) -> Result<(), String> {
        let Some(session) = &mut self.session else {
            return Ok(());
        };
        let Some((index, side)) = session.next_question() else {
            return Ok(());
        };
        session
            .answer(index, side, answer)
            .map_err(|error| capitalise(&error.to_string()))
    }

    /// The request saving the import, and how many rows it leaves out as
    /// duplicates of `data`'s transactions. Problems are recorded for display.
    ///
    /// # Errors
    ///
    /// A message for the status line while accounts are missing or rows
    /// would not save.
    pub fn import_request(
        &mut self,
        data: &Snapshot,
    ) -> Result<(Result<ApiRequest, UiError>, usize), String> {
        let Some(session) = &self.session else {
            return Err("Choose a CSV file first".to_owned());
        };
        match session.plan(&data.transactions) {
            Ok(plan) => {
                self.problems.clear();
                let request = ApiRequest::import_transactions(&plan.batch).map_err(UiError::from);
                Ok((request, plan.duplicates))
            }
            Err(error) => {
                self.problems = problems(&error);
                Err(capitalise(&error.to_string()))
            }
        }
    }
}

/// The error as lines: the summary, then each problem row.
fn problems(error: &ImportError) -> Vec<String> {
    std::iter::once(capitalise(&error.to_string()))
        .chain(error.rows().iter().map(ToString::to_string))
        .collect()
}

fn capitalise(text: &str) -> String {
    let mut chars = text.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

#[cfg(test)]
#[path = "tests/import.rs"]
mod tests;
