//! State of the Import page: the chosen file, its rows, and the answers for
//! missing accounts.

use txn_core::Snapshot;
use txn_core::bulk::{DescriptionRename, rows_renamed};
use txn_core::import::{Answer, ImportError, ImportSession, RowForm, parse_csv};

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
    /// Start editing row `index`.
    EditRow(usize),
    /// A field of the row being edited changed.
    RowField(RowField, String),
    /// Save the row being edited.
    SaveRow,
    /// Stop editing without saving.
    CancelRow,
    /// Show or hide the description rename panel.
    ToggleRename,
    /// New rename pattern text.
    RenamePattern(String),
    /// New rename description text.
    RenameDescription(String),
}

/// A field of the row editor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowField {
    /// Date text.
    Date,
    /// Description.
    Memo,
    /// Signed amount.
    Amount,
    /// Category.
    Category,
    /// From account.
    From,
    /// To account.
    To,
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
    /// The row being edited and its values as typed.
    pub editing_row: Option<(usize, RowForm)>,
    /// The open description rename panel's pattern and new description.
    pub renaming: Option<DescriptionRename>,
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
                self.editing_row = None;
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
                self.editing_row = None;
            }
            ImportAction::EditRow(index) => {
                self.editing_row = self
                    .session
                    .as_ref()
                    .filter(|s| index < s.rows().len())
                    .map(|s| (index, s.row_form(index)));
            }
            ImportAction::RowField(field, text) => {
                if let Some((_, form)) = &mut self.editing_row {
                    let slot = match field {
                        RowField::Date => &mut form.date,
                        RowField::Memo => &mut form.memo,
                        RowField::Amount => &mut form.amount,
                        RowField::Category => &mut form.category,
                        RowField::From => &mut form.from,
                        RowField::To => &mut form.to,
                    };
                    *slot = text;
                }
            }
            ImportAction::SaveRow => {
                if let (Some((index, form)), Some(session)) = (&self.editing_row, &mut self.session)
                {
                    session.edit_row(*index, form).map_err(|e| e.to_string())?;
                    self.editing_row = None;
                    self.problems.clear();
                }
            }
            ImportAction::CancelRow => self.editing_row = None,
            ImportAction::ToggleRename => {
                self.renaming = match self.renaming {
                    Some(_) => None,
                    None => Some(DescriptionRename::default()),
                };
            }
            ImportAction::RenamePattern(text) => {
                if let Some(rename) = &mut self.renaming {
                    rename.pattern = text;
                }
            }
            ImportAction::RenameDescription(text) => {
                if let Some(rename) = &mut self.renaming {
                    rename.description = text;
                }
            }
        }
        Ok(())
    }

    /// What the rename panel's pattern matches among the rows (`Ok`) or why
    /// it can't run (`Err`); `None` until a pattern is typed.
    pub fn rename_note(&self) -> Option<Result<String, String>> {
        let rename = self.renaming.as_ref()?;
        let session = self.session.as_ref()?;
        if rename.pattern.trim().is_empty() {
            return None;
        }
        Some(
            session
                .rename_preview(rename)
                .map(|preview| preview.note_for("row"))
                .map_err(|error| capitalise(&error.to_string())),
        )
    }

    /// Gives every row matching the rename panel's pattern its new
    /// description and closes the panel.
    ///
    /// # Errors
    ///
    /// Why the rename can't run, for the status line; nothing changes.
    pub fn rename_rows(&mut self) -> Result<String, String> {
        let (Some(rename), Some(session)) = (&self.renaming, &mut self.session) else {
            return Err("Choose a CSV file first".to_owned());
        };
        let changed = session
            .rename_memos(rename)
            .map_err(|error| capitalise(&error.to_string()))?;
        let message = rows_renamed(changed, &rename.description);
        self.renaming = None;
        Ok(message)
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
