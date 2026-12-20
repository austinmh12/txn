//! State of the Repeats page: its Edit dialog, sort headers, the delete
//! confirmation and the "Suggested repeats" list.

use chrono::NaiveDate;
use txn_core::api::SuggestionAccepted;
use txn_core::schedule::Interval;
use txn_core::suggest::RepeatSuggestion;
use txn_core::{Repeat, RepeatColumn, RepeatForm, RepeatId, RepeatView, Snapshot, messages};

use super::api::ApiRequest;
use super::error::UiError;

/// A change to one field of the repeat form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RepeatAction {
    /// New memo text.
    Memo(String),
    /// New amount text.
    Amount(String),
    /// The amount field lost focus: round to two decimals.
    RoundAmount,
    /// New category text; blank saves as "Other".
    Category(String),
    /// New From account text.
    From(String),
    /// New To account text.
    To(String),
    /// New period text.
    Every(String),
    /// New unit (an [`Interval::label`]; unknown text is ignored).
    Unit(String),
    /// New last date text; blank means no end.
    Until(String),
}

/// The Edit Repeat dialog's form and the repeat it edits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepeatEditor {
    /// Field values.
    pub form: RepeatForm,
    /// The repeat being edited.
    pub id: RepeatId,
}

impl RepeatEditor {
    /// A form pre-filled to edit `repeat`.
    pub fn edit(repeat: &Repeat) -> Self {
        Self {
            form: RepeatForm::from_repeat(repeat),
            id: repeat.id,
        }
    }

    /// Dialog heading.
    pub const fn title() -> &'static str {
        "Edit Repeat"
    }

    /// Applies a field change.
    pub fn apply(&mut self, action: RepeatAction) {
        let form = &mut self.form;
        match action {
            RepeatAction::Memo(memo) => form.memo = memo,
            RepeatAction::Amount(amount) => form.amount = amount,
            RepeatAction::RoundAmount => form.round_amount(),
            RepeatAction::Category(name) => form.category = name,
            RepeatAction::From(name) => form.from_account = name,
            RepeatAction::To(name) => form.to_account = name,
            RepeatAction::Every(every) => form.every = every,
            RepeatAction::Unit(label) => {
                if let Some(unit) = Interval::ALL.into_iter().find(|i| i.label() == label) {
                    form.unit = unit;
                }
            }
            RepeatAction::Until(until) => form.until = until,
        }
    }

    /// The PUT request saving the form.
    ///
    /// # Errors
    ///
    /// [`UiError::Form`] if the form is invalid, [`UiError::Api`] if the
    /// request cannot be encoded.
    pub fn save_request(&self) -> Result<ApiRequest, UiError> {
        let draft = self.form.to_draft()?;
        Ok(ApiRequest::update_repeat(self.id, &draft)?)
    }

    /// The note under the repeat options on `today`: `Ok` describes what
    /// saving does, `Err` why the options can't be used.
    pub fn note(&self, today: NaiveDate) -> Result<String, String> {
        self.form.note(today)
    }
}

/// Header text for `column`, with ▲/▼ on the sorted column.
pub fn repeat_header(view: RepeatView, column: RepeatColumn) -> String {
    if view.sort == column {
        format!("{} {}", column.label(), view.direction.indicator())
    } else {
        column.label().to_owned()
    }
}

/// The confirmation before deleting `repeat`, saying how many of its
/// upcoming transactions go with it.
pub fn delete_prompt(data: &Snapshot, repeat: &Repeat, today: NaiveDate) -> String {
    messages::confirm_delete_repeat(repeat, data.repeat_upcoming(repeat.id, today))
}

/// One line of the "Suggested repeats" list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SuggestionRow {
    /// The suggestion its buttons act on.
    pub suggestion: RepeatSuggestion,
    /// Its description ([`messages::describe_suggestion`]).
    pub text: String,
}

/// The suggested repeats on `today` (dismissed ones left out); empty when
/// the section is hidden.
pub fn suggestion_rows(data: &Snapshot, today: NaiveDate) -> Vec<SuggestionRow> {
    data.repeat_suggestions(today)
        .into_iter()
        .map(|suggestion| SuggestionRow {
            text: messages::describe_suggestion(&suggestion),
            suggestion,
        })
        .collect()
}

/// The request Make repeat sends for `suggestion`.
///
/// # Errors
///
/// [`UiError::Api`] if the request cannot be encoded.
pub fn accept_request(suggestion: &RepeatSuggestion) -> Result<ApiRequest, UiError> {
    Ok(ApiRequest::accept_suggestion(&suggestion.accept())?)
}

/// Status after Make repeat succeeded.
pub fn accepted_status(saved: &SuggestionAccepted) -> String {
    messages::suggestion_accepted(&saved.repeat, saved.attached, saved.created)
}

/// The request Dismiss sends for `suggestion`.
///
/// # Errors
///
/// [`UiError::Api`] if the request cannot be encoded.
pub fn dismiss_request(suggestion: &RepeatSuggestion) -> Result<ApiRequest, UiError> {
    Ok(ApiRequest::dismiss_suggestion(&suggestion.key())?)
}

/// Status after Dismiss succeeded.
pub fn dismissed_status(suggestion: &RepeatSuggestion) -> String {
    messages::suggestion_dismissed(suggestion)
}

#[cfg(test)]
#[path = "tests/repeats.rs"]
mod tests;
