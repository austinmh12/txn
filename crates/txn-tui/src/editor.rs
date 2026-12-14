//! Keyboard-driven transaction, bill and repeat forms.
//!
//! [`EntryEditor`] backs the Entry page and the Transactions page's edit
//! dialog; [`BillEditor`] and [`RepeatEditor`] back the Bills page. All wrap
//! the shared `txn_core` form state and implement [`FormEditor`] so they
//! share key handling and rendering.

use chrono::NaiveDate;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use txn_core::schedule::Interval;
use txn_core::{
    BalanceCheck, Bill, BillForm, BillId, EntryForm, EntrySave, Repeat, RepeatForm, RepeatId,
    Snapshot, Transaction, TransactionId, messages,
};

use crate::command::Command;
use crate::fields::{handle_autocomplete_key, name_suggestions};
use crate::reaction::Reaction;
use crate::text::{DateInput, edit_text};

/// A focusable row of a form.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    /// Transaction date.
    Date,
    /// Description / memo.
    Memo,
    /// Dollar amount.
    Amount,
    /// Category name with autocomplete; blank saves as "Other".
    Category,
    /// Source account.
    From,
    /// Destination account.
    To,
    /// How a new entry repeats: Never, Day, Week, Month or Year.
    Repeat,
    /// Repeat period: how many days/weeks/months/years apart.
    Every,
    /// Last repeat date; blank means no end.
    Until,
    /// Checkbox: the transaction is cleared on its From account (edit only).
    ClearedFrom,
    /// Checkbox: the transaction is cleared on its To account (edit only).
    ClearedTo,
    /// The Save button.
    Save,
    /// Account of the Entry page's balance check.
    CheckAccount,
    /// Expected balance of the balance check.
    CheckAmount,
}

impl Field {
    /// Label shown before the value.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Date => "Date",
            Self::Memo => "Description",
            Self::Amount | Self::CheckAmount => "Amount",
            Self::Category => "Category",
            Self::From => "From",
            Self::To => "To",
            Self::Repeat => "Repeat",
            Self::Every => "Every",
            Self::Until => "Until",
            Self::Save => "Save",
            Self::CheckAccount => "Account",
            Self::ClearedFrom => "Cleared from",
            Self::ClearedTo => "Cleared to",
        }
    }

    /// Whether the field is free text with a cursor.
    pub const fn is_text(self) -> bool {
        !matches!(
            self,
            Self::Repeat | Self::Save | Self::ClearedFrom | Self::ClearedTo
        )
    }
}

/// Fields of the transaction edit form, in Tab order.
pub const ENTRY_FIELDS: [Field; 9] = [
    Field::Date,
    Field::Memo,
    Field::Amount,
    Field::Category,
    Field::From,
    Field::To,
    Field::ClearedFrom,
    Field::ClearedTo,
    Field::Save,
];

/// Fields of a new entry that is saved once.
pub const NEW_ENTRY_FIELDS: [Field; 8] = [
    Field::Date,
    Field::Memo,
    Field::Amount,
    Field::Category,
    Field::From,
    Field::To,
    Field::Repeat,
    Field::Save,
];

/// Fields of a new entry that repeats.
pub const REPEAT_ENTRY_FIELDS: [Field; 10] = [
    Field::Date,
    Field::Memo,
    Field::Amount,
    Field::Category,
    Field::From,
    Field::To,
    Field::Repeat,
    Field::Every,
    Field::Until,
    Field::Save,
];

/// Fields of the Entry page's balance check, after the form in Tab order.
pub const CHECK_FIELDS: [Field; 2] = [Field::CheckAccount, Field::CheckAmount];

/// Choices of the Repeat field, in the order ←/→ cycle through them.
const REPEAT_CHOICES: [Option<Interval>; 5] = [
    None,
    Some(Interval::Day),
    Some(Interval::Week),
    Some(Interval::Month),
    Some(Interval::Year),
];

/// Fields of the bill form, in Tab order.
pub const BILL_FIELDS: [Field; 6] = [
    Field::Memo,
    Field::Amount,
    Field::Category,
    Field::From,
    Field::To,
    Field::Save,
];

/// Fields of the repeat form, in Tab order. The first date is fixed; the
/// Repeat field is the unit (Day to Year) and can't be Never.
pub const REPEAT_FIELDS: [Field; 9] = [
    Field::Memo,
    Field::Amount,
    Field::Category,
    Field::From,
    Field::To,
    Field::Repeat,
    Field::Every,
    Field::Until,
    Field::Save,
];

/// State and behaviour common to the transaction, bill and repeat forms.
pub trait FormEditor {
    /// Panel title, e.g. "New Transaction".
    fn title(&self) -> &'static str;
    /// Fields of the form panel, in order.
    fn fields(&self) -> &'static [Field];
    /// Every focusable field in Tab order; the form's fields unless the
    /// editor has more outside its panel.
    fn focus_order(&self) -> Vec<Field> {
        self.fields().to_vec()
    }
    /// Grey text shown in place of a blank `field`.
    fn placeholder(&self, _field: Field) -> Option<String> {
        None
    }
    /// For a checkbox `field`: its label and whether it is ticked.
    fn checkbox(&self, _field: Field) -> Option<(String, bool)> {
        None
    }
    /// Grey text shown after `field`'s value, e.g. the repeat unit.
    fn suffix(&self, _field: Field) -> Option<String> {
        None
    }
    /// A note under `field` and whether it reports a problem; `today` dates
    /// the repeat note.
    fn note_after(&self, _field: Field, _today: NaiveDate) -> Option<(String, bool)> {
        None
    }
    /// Whether the form offers Clear (Ctrl+L), shown beside the Save button.
    fn can_clear(&self) -> bool {
        false
    }
    /// The focused field.
    fn focus(&self) -> Field;
    /// Index of the highlighted suggestion.
    fn highlighted(&self) -> usize;
    /// Text shown for `field`.
    fn value(&self, field: Field) -> &str;
    /// Why the Save button is disabled, e.g. "Fill in amount to save";
    /// `None` when the form can be saved.
    fn save_hint(&self) -> Option<String>;
    /// Moves focus, applying "on leave" effects (amount rounding, date parsing).
    ///
    /// # Errors
    ///
    /// A user-facing message if the field being left held invalid input.
    fn set_focus(&mut self, field: Field) -> Result<(), String>;
    /// Handles a key aimed at the focused field. Returns `true` if consumed.
    fn handle_field_key(&mut self, key: &KeyEvent, data: &Snapshot) -> bool;
    /// Validates the form and returns the save command or an error.
    fn submit(&mut self) -> Reaction;

    /// Name suggestions for the focused Category, From or To field.
    fn suggestions<'a>(&self, data: &'a Snapshot) -> Vec<&'a str> {
        match self.focus() {
            Field::Category => name_suggestions(&data.categories, self.value(Field::Category)),
            field @ (Field::From | Field::To | Field::CheckAccount) => {
                name_suggestions(&data.accounts, self.value(field))
            }
            _ => Vec::new(),
        }
    }

    /// Moves to the next (`forward`) or previous field, wrapping around.
    fn move_focus(&mut self, forward: bool) -> Reaction {
        let next = step(&self.focus_order(), self.focus(), forward);
        match self.set_focus(next) {
            Ok(()) => Reaction::Handled,
            Err(message) => Reaction::Error(message),
        }
    }

    /// Handles a key: Tab/Shift-Tab move, Ctrl+S or Enter on Save submits,
    /// Esc cancels, Enter elsewhere moves to the next field.
    fn handle_key(&mut self, key: &KeyEvent, data: &Snapshot) -> Reaction {
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('s') {
            return self.submit();
        }
        match key.code {
            KeyCode::Tab => return self.move_focus(true),
            KeyCode::BackTab => return self.move_focus(false),
            KeyCode::Esc => return Reaction::Cancel,
            KeyCode::Enter | KeyCode::Char(' ') if self.focus() == Field::Save => {
                return self.submit();
            }
            _ => {}
        }
        if self.handle_field_key(key, data) {
            Reaction::Handled
        } else if key.code == KeyCode::Enter {
            self.move_focus(true)
        } else {
            Reaction::Ignored
        }
    }
}

/// The unit after the Every box: ` week` or ` weeks`.
fn every_suffix(interval: Interval, every: &str) -> String {
    let unit = interval.label().to_lowercase();
    let plural = if every.trim() == "1" { "" } else { "s" };
    format!(" {unit}{plural}")
}

/// The field after (or before) `current` in `fields`, wrapping around.
fn step(fields: &[Field], current: Field, forward: bool) -> Field {
    let len = fields.len();
    let index = fields.iter().position(|f| *f == current).unwrap_or(0);
    let next = if forward {
        (index + 1) % len
    } else {
        (index + len - 1) % len
    };
    fields[next]
}

/// The transaction form: new entries on the Entry page, edits on the
/// Transactions page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntryEditor {
    /// Field values.
    pub form: EntryForm,
    /// Editable text of the date field.
    pub date_input: DateInput,
    /// Focused field.
    pub focus: Field,
    /// Highlighted suggestion.
    pub highlighted: usize,
    /// The transaction being edited, or `None` for a new one.
    pub editing: Option<TransactionId>,
    /// The Entry page's balance check (unused when editing).
    pub check: BalanceCheck,
    /// When editing an occurrence of a repeat, the note saying so.
    pub part_of: Option<String>,
}

impl EntryEditor {
    /// A blank form dated `date`, focused on the description.
    pub fn new(date: NaiveDate) -> Self {
        Self {
            form: EntryForm::new(date),
            date_input: DateInput::new(date),
            focus: Field::Memo,
            highlighted: 0,
            editing: None,
            check: BalanceCheck::default(),
            part_of: None,
        }
    }

    /// A form pre-filled to edit `txn`.
    pub fn edit(txn: &Transaction) -> Self {
        Self {
            form: EntryForm::from_transaction(txn),
            date_input: DateInput::new(txn.date),
            editing: Some(txn.id),
            ..Self::new(txn.date)
        }
    }

    /// Adds the "Part of the repeat …" note when the transaction being
    /// edited belongs to `repeat`.
    #[must_use]
    pub fn part_of_repeat(mut self, repeat: Option<&Repeat>) -> Self {
        self.part_of = repeat.map(messages::part_of_repeat);
        self
    }

    /// Steps the Repeat field through Never, Day, Week, Month and Year.
    fn cycle_repeat(&mut self, forward: bool) {
        let len = REPEAT_CHOICES.len();
        let at = REPEAT_CHOICES
            .iter()
            .position(|c| *c == self.form.repeat)
            .unwrap_or(0);
        let next = if forward {
            (at + 1) % len
        } else {
            (at + len - 1) % len
        };
        self.form.repeat = REPEAT_CHOICES[next];
    }

    /// Clears the form after a successful save, keeping the date, and
    /// focuses the description for the next entry.
    pub fn reset_after_save(&mut self) {
        self.form.clear();
        self.date_input.reset(self.form.date);
        self.focus = Field::Memo;
        self.highlighted = 0;
    }

    /// Resets the form to how the Entry page first opens: every field and
    /// the balance check blank, repeat off, dated `today` and focused on the
    /// description. Unlike [`Self::reset_after_save`] the date is not kept,
    /// and an edit becomes a new entry.
    pub fn clear(&mut self, today: NaiveDate) {
        *self = Self::new(today);
    }
}

impl FormEditor for EntryEditor {
    fn title(&self) -> &'static str {
        if self.editing.is_some() {
            "Edit Transaction"
        } else {
            "New Transaction"
        }
    }

    fn fields(&self) -> &'static [Field] {
        match (self.editing, self.form.repeat) {
            (Some(_), _) => &ENTRY_FIELDS,
            (None, None) => &NEW_ENTRY_FIELDS,
            (None, Some(_)) => &REPEAT_ENTRY_FIELDS,
        }
    }

    fn focus_order(&self) -> Vec<Field> {
        let mut order = self.fields().to_vec();
        if self.editing.is_none() {
            order.extend(CHECK_FIELDS);
        }
        order
    }

    /// Only new entries: the Entry page binds Ctrl+L, the edit dialog does not.
    fn can_clear(&self) -> bool {
        self.editing.is_none()
    }

    fn focus(&self) -> Field {
        self.focus
    }

    fn highlighted(&self) -> usize {
        self.highlighted
    }

    fn value(&self, field: Field) -> &str {
        match field {
            Field::Date => self.date_input.text(),
            Field::Memo => &self.form.memo,
            Field::Amount => &self.form.amount,
            Field::Category => &self.form.category,
            Field::From => &self.form.from_account,
            Field::To => &self.form.to_account,
            Field::Repeat => self.form.repeat.map_or("Never", Interval::label),
            Field::Every => &self.form.repeat_every,
            Field::Until => &self.form.repeat_until,
            Field::Save => "Save",
            Field::CheckAccount => &self.check.account,
            Field::CheckAmount => &self.check.amount,
            Field::ClearedFrom | Field::ClearedTo => "",
        }
    }

    fn placeholder(&self, field: Field) -> Option<String> {
        match field {
            Field::Until => Some(messages::REPEAT_UNTIL_HINT.to_owned()),
            _ => None,
        }
    }

    fn checkbox(&self, field: Field) -> Option<(String, bool)> {
        match field {
            Field::ClearedFrom => Some((
                messages::cleared_on(&self.form.from_account),
                self.form.from_cleared,
            )),
            Field::ClearedTo => Some((
                messages::cleared_on(&self.form.to_account),
                self.form.to_cleared,
            )),
            _ => None,
        }
    }

    fn suffix(&self, field: Field) -> Option<String> {
        match field {
            Field::Repeat if self.focus == Field::Repeat => Some("  ◂ ▸".to_owned()),
            Field::Every => self
                .form
                .repeat
                .map(|interval| every_suffix(interval, &self.form.repeat_every)),
            _ => None,
        }
    }

    fn note_after(&self, field: Field, today: NaiveDate) -> Option<(String, bool)> {
        match field {
            Field::Date => self.part_of.clone().map(|note| (note, false)),
            Field::Until => match self.form.repeat_note(today)? {
                Ok(note) => Some((note, false)),
                Err(problem) => Some((problem, true)),
            },
            _ => None,
        }
    }

    fn save_hint(&self) -> Option<String> {
        self.form.save_hint()
    }

    fn set_focus(&mut self, field: Field) -> Result<(), String> {
        let left = std::mem::replace(&mut self.focus, field);
        self.highlighted = 0;
        match left {
            Field::Date => self.date_input.commit(&mut self.form.date),
            Field::Amount => {
                self.form.round_amount();
                Ok(())
            }
            Field::CheckAmount => {
                self.check.round_amount();
                Ok(())
            }
            _ => Ok(()),
        }
    }

    fn handle_field_key(&mut self, key: &KeyEvent, data: &Snapshot) -> bool {
        match self.focus {
            Field::Date => self.date_input.handle_key(&mut self.form.date, key),
            Field::Memo => {
                let mut memo = self.form.memo.clone();
                let consumed = edit_text(&mut memo, key);
                if consumed {
                    self.form.set_memo(memo, &data.bills);
                }
                consumed
            }
            Field::Amount => edit_text(&mut self.form.amount, key),
            Field::Category => handle_autocomplete_key(
                &mut self.form.category,
                &mut self.highlighted,
                &data.categories,
                key,
            ),
            Field::From => handle_autocomplete_key(
                &mut self.form.from_account,
                &mut self.highlighted,
                &data.accounts,
                key,
            ),
            Field::To => handle_autocomplete_key(
                &mut self.form.to_account,
                &mut self.highlighted,
                &data.accounts,
                key,
            ),
            Field::Repeat => match key.code {
                KeyCode::Right | KeyCode::Char(' ') => {
                    self.cycle_repeat(true);
                    true
                }
                KeyCode::Left => {
                    self.cycle_repeat(false);
                    true
                }
                KeyCode::Backspace | KeyCode::Delete => {
                    self.form.repeat = None;
                    true
                }
                _ => false,
            },
            Field::Every => edit_text(&mut self.form.repeat_every, key),
            Field::Until => edit_text(&mut self.form.repeat_until, key),
            Field::CheckAccount => handle_autocomplete_key(
                &mut self.check.account,
                &mut self.highlighted,
                &data.accounts,
                key,
            ),
            Field::CheckAmount => edit_text(&mut self.check.amount, key),
            Field::ClearedFrom | Field::ClearedTo => {
                if key.code != KeyCode::Char(' ') {
                    return false;
                }
                let mark = if self.focus == Field::ClearedFrom {
                    &mut self.form.from_cleared
                } else {
                    &mut self.form.to_cleared
                };
                *mark = !*mark;
                true
            }
            Field::Save => false,
        }
    }

    fn submit(&mut self) -> Reaction {
        if let Err(message) = self.date_input.commit(&mut self.form.date) {
            return Reaction::Error(message);
        }
        self.form.round_amount();
        if let Some(hint) = self.form.save_hint() {
            return Reaction::Error(hint);
        }
        let save = match self.form.to_save() {
            Ok(save) => save,
            Err(err) => return Reaction::Error(err.to_string()),
        };
        Reaction::Run(match (self.editing, save) {
            (Some(id), EntrySave::One(draft)) => Command::UpdateTransaction(id, draft),
            (None, EntrySave::One(draft)) => Command::CreateTransaction(draft),
            (_, EntrySave::Repeat(draft)) => Command::CreateRepeat(draft),
        })
    }
}

/// The create/edit form of the Bills page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BillEditor {
    /// Field values.
    pub form: BillForm,
    /// Focused field.
    pub focus: Field,
    /// Highlighted suggestion.
    pub highlighted: usize,
    /// The bill being edited, or `None` for a new one.
    pub editing: Option<BillId>,
}

impl BillEditor {
    /// A blank form for a new bill.
    pub fn new() -> Self {
        Self {
            form: BillForm::default(),
            focus: Field::Memo,
            highlighted: 0,
            editing: None,
        }
    }

    /// A form pre-filled to edit `bill`.
    pub fn edit(bill: &Bill) -> Self {
        Self {
            form: BillForm::from_bill(bill),
            editing: Some(bill.id),
            ..Self::new()
        }
    }
}

impl FormEditor for BillEditor {
    fn title(&self) -> &'static str {
        if self.editing.is_some() {
            "Edit Bill"
        } else {
            "New Bill"
        }
    }

    fn fields(&self) -> &'static [Field] {
        &BILL_FIELDS
    }

    fn focus(&self) -> Field {
        self.focus
    }

    fn highlighted(&self) -> usize {
        self.highlighted
    }

    fn value(&self, field: Field) -> &str {
        match field {
            Field::Memo => &self.form.memo,
            Field::Amount => &self.form.amount,
            Field::Category => &self.form.category,
            Field::From => &self.form.from_account,
            Field::To => &self.form.to_account,
            Field::Save => "Save",
            Field::Date
            | Field::Repeat
            | Field::Every
            | Field::Until
            | Field::CheckAccount
            | Field::CheckAmount
            | Field::ClearedFrom
            | Field::ClearedTo => "",
        }
    }

    fn save_hint(&self) -> Option<String> {
        self.form.save_hint()
    }

    fn set_focus(&mut self, field: Field) -> Result<(), String> {
        if std::mem::replace(&mut self.focus, field) == Field::Amount {
            self.form.round_amount();
        }
        self.highlighted = 0;
        Ok(())
    }

    fn handle_field_key(&mut self, key: &KeyEvent, data: &Snapshot) -> bool {
        match self.focus {
            Field::Memo => edit_text(&mut self.form.memo, key),
            Field::Amount => edit_text(&mut self.form.amount, key),
            Field::Category => handle_autocomplete_key(
                &mut self.form.category,
                &mut self.highlighted,
                &data.categories,
                key,
            ),
            Field::From => handle_autocomplete_key(
                &mut self.form.from_account,
                &mut self.highlighted,
                &data.accounts,
                key,
            ),
            Field::To => handle_autocomplete_key(
                &mut self.form.to_account,
                &mut self.highlighted,
                &data.accounts,
                key,
            ),
            Field::Date
            | Field::Save
            | Field::Repeat
            | Field::Every
            | Field::Until
            | Field::CheckAccount
            | Field::CheckAmount
            | Field::ClearedFrom
            | Field::ClearedTo => false,
        }
    }

    fn submit(&mut self) -> Reaction {
        self.form.round_amount();
        if let Some(hint) = self.form.save_hint() {
            return Reaction::Error(hint);
        }
        match self.form.to_draft() {
            Ok(draft) => Reaction::Run(match self.editing {
                Some(id) => Command::UpdateBill(id, draft),
                None => Command::CreateBill(draft),
            }),
            Err(err) => Reaction::Error(err.to_string()),
        }
    }
}

/// The edit form of a repeat on the Bills page. Saving replaces the repeat's
/// upcoming transactions; past ones and ones edited on their own stay.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepeatEditor {
    /// Field values.
    pub form: RepeatForm,
    /// Focused field.
    pub focus: Field,
    /// Highlighted suggestion.
    pub highlighted: usize,
    /// The repeat being edited.
    pub editing: RepeatId,
}

impl RepeatEditor {
    /// A form pre-filled to edit `repeat`.
    pub fn edit(repeat: &Repeat) -> Self {
        Self {
            form: RepeatForm::from_repeat(repeat),
            focus: Field::Memo,
            highlighted: 0,
            editing: repeat.id,
        }
    }

    /// Steps the unit through Day, Week, Month and Year.
    fn cycle_unit(&mut self, forward: bool) {
        let all = Interval::ALL;
        let at = all.iter().position(|u| *u == self.form.unit).unwrap_or(0);
        let next = if forward {
            (at + 1) % all.len()
        } else {
            (at + all.len() - 1) % all.len()
        };
        self.form.unit = all[next];
    }
}

impl FormEditor for RepeatEditor {
    fn title(&self) -> &'static str {
        "Edit Repeat"
    }

    fn fields(&self) -> &'static [Field] {
        &REPEAT_FIELDS
    }

    fn focus(&self) -> Field {
        self.focus
    }

    fn highlighted(&self) -> usize {
        self.highlighted
    }

    fn value(&self, field: Field) -> &str {
        match field {
            Field::Memo => &self.form.memo,
            Field::Amount => &self.form.amount,
            Field::Category => &self.form.category,
            Field::From => &self.form.from_account,
            Field::To => &self.form.to_account,
            Field::Repeat => self.form.unit.label(),
            Field::Every => &self.form.every,
            Field::Until => &self.form.until,
            Field::Save => "Save",
            Field::Date
            | Field::CheckAccount
            | Field::CheckAmount
            | Field::ClearedFrom
            | Field::ClearedTo => "",
        }
    }

    fn placeholder(&self, field: Field) -> Option<String> {
        (field == Field::Until).then(|| messages::REPEAT_UNTIL_HINT.to_owned())
    }

    fn suffix(&self, field: Field) -> Option<String> {
        match field {
            Field::Repeat if self.focus == Field::Repeat => Some("  ◂ ▸".to_owned()),
            Field::Every => Some(every_suffix(self.form.unit, &self.form.every)),
            _ => None,
        }
    }

    fn note_after(&self, field: Field, today: NaiveDate) -> Option<(String, bool)> {
        if field != Field::Until {
            return None;
        }
        Some(match self.form.note(today) {
            Ok(note) => (note, false),
            Err(problem) => (problem, true),
        })
    }

    fn save_hint(&self) -> Option<String> {
        self.form.save_hint()
    }

    fn set_focus(&mut self, field: Field) -> Result<(), String> {
        if std::mem::replace(&mut self.focus, field) == Field::Amount {
            self.form.round_amount();
        }
        self.highlighted = 0;
        Ok(())
    }

    fn handle_field_key(&mut self, key: &KeyEvent, data: &Snapshot) -> bool {
        match self.focus {
            Field::Memo => edit_text(&mut self.form.memo, key),
            Field::Amount => edit_text(&mut self.form.amount, key),
            Field::Category => handle_autocomplete_key(
                &mut self.form.category,
                &mut self.highlighted,
                &data.categories,
                key,
            ),
            Field::From => handle_autocomplete_key(
                &mut self.form.from_account,
                &mut self.highlighted,
                &data.accounts,
                key,
            ),
            Field::To => handle_autocomplete_key(
                &mut self.form.to_account,
                &mut self.highlighted,
                &data.accounts,
                key,
            ),
            Field::Repeat => match key.code {
                KeyCode::Right | KeyCode::Char(' ') => {
                    self.cycle_unit(true);
                    true
                }
                KeyCode::Left => {
                    self.cycle_unit(false);
                    true
                }
                _ => false,
            },
            Field::Every => edit_text(&mut self.form.every, key),
            Field::Until => edit_text(&mut self.form.until, key),
            Field::Date
            | Field::Save
            | Field::CheckAccount
            | Field::CheckAmount
            | Field::ClearedFrom
            | Field::ClearedTo => false,
        }
    }

    fn submit(&mut self) -> Reaction {
        self.form.round_amount();
        if let Some(hint) = self.form.save_hint() {
            return Reaction::Error(hint);
        }
        match self.form.to_draft() {
            Ok(draft) => Reaction::Run(Command::UpdateRepeat(self.editing, draft)),
            Err(err) => Reaction::Error(err.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use txn_core::{BillDraft, Money, TransactionDraft};

    use super::*;
    use crate::test_support::{ch, ctrl, data, date, key, today};

    fn type_text(editor: &mut impl FormEditor, text: &str) {
        let data = data();
        for c in text.chars() {
            editor.handle_key(&ch(c), &data);
        }
    }

    fn press(editor: &mut impl FormEditor, code: KeyCode) -> Reaction {
        editor.handle_key(&key(code), &data())
    }

    /// A new entry with every required field filled in.
    fn filled_entry() -> EntryEditor {
        let mut editor = EntryEditor::new(today());
        editor.form.memo = "Groceries".into();
        editor.form.amount = "45.5".into();
        editor.form.from_account = "Empower Checking".into();
        editor.form.to_account = "Stop & Shop".into();
        editor
    }

    mod entry_navigation {
        use super::*;

        #[test]
        fn starts_on_description() {
            assert_eq!(EntryEditor::new(today()).focus, Field::Memo);
        }

        #[test]
        fn tab_moves_to_next_field() {
            let mut editor = EntryEditor::new(today());
            press(&mut editor, KeyCode::Tab);
            assert_eq!(editor.focus, Field::Amount);
        }

        #[test]
        fn tab_from_save_moves_to_the_balance_check() {
            let mut editor = EntryEditor::new(today());
            editor.focus = Field::Save;
            press(&mut editor, KeyCode::Tab);
            assert_eq!(editor.focus, Field::CheckAccount);
        }

        #[test]
        fn tab_from_check_amount_wraps_to_date() {
            let mut editor = EntryEditor::new(today());
            editor.focus = Field::CheckAmount;
            press(&mut editor, KeyCode::Tab);
            assert_eq!(editor.focus, Field::Date);
        }

        #[test]
        fn back_tab_from_date_wraps_to_check_amount() {
            let mut editor = EntryEditor::new(today());
            editor.focus = Field::Date;
            press(&mut editor, KeyCode::BackTab);
            assert_eq!(editor.focus, Field::CheckAmount);
        }

        #[test]
        fn edit_dialog_has_no_repeat_or_check_fields_and_ends_in_the_edit_fields() {
            let editor = EntryEditor::edit(&data().transactions[1]);
            assert_eq!(editor.focus_order(), ENTRY_FIELDS);
        }

        #[test]
        fn tab_from_to_goes_to_repeat() {
            let mut editor = EntryEditor::new(today());
            editor.focus = Field::To;
            press(&mut editor, KeyCode::Tab);
            assert_eq!(editor.focus, Field::Repeat);
        }

        #[test]
        fn enter_in_text_field_moves_to_next_field() {
            let mut editor = EntryEditor::new(today());
            press(&mut editor, KeyCode::Enter);
            assert_eq!(editor.focus, Field::Amount);
        }

        #[test]
        fn esc_cancels() {
            let mut editor = EntryEditor::new(today());
            assert_eq!(press(&mut editor, KeyCode::Esc), Reaction::Cancel);
        }

        #[test]
        fn q_in_description_is_typed() {
            let mut editor = EntryEditor::new(today());
            type_text(&mut editor, "q");
            assert_eq!(editor.form.memo, "q");
        }

        #[test]
        fn q_on_save_button_is_ignored() {
            let mut editor = EntryEditor::new(today());
            editor.focus = Field::Save;
            assert_eq!(press(&mut editor, KeyCode::Char('q')), Reaction::Ignored);
        }
    }

    mod entry_fields {
        use super::*;

        #[test]
        fn typing_bill_memo_fills_amount() {
            let mut editor = EntryEditor::new(today());
            type_text(&mut editor, "spotify");
            assert_eq!(editor.form.amount, "21.99");
        }

        #[test]
        fn typing_bill_memo_fills_from_account() {
            let mut editor = EntryEditor::new(today());
            type_text(&mut editor, "spotify");
            assert_eq!(editor.form.from_account, "Empower Checking");
        }

        #[test]
        fn leaving_amount_rounds_it() {
            let mut editor = EntryEditor::new(today());
            editor.focus = Field::Amount;
            type_text(&mut editor, "12.345");
            press(&mut editor, KeyCode::Tab);
            assert_eq!(editor.form.amount, "12.35");
        }

        #[test]
        fn plus_on_date_steps_forward() {
            let mut editor = EntryEditor::new(today());
            editor.focus = Field::Date;
            type_text(&mut editor, "+");
            assert_eq!(editor.form.date, date(2026, 11, 25));
        }

        #[test]
        fn leaving_date_applies_typed_date() {
            let mut editor = EntryEditor::new(today());
            editor.focus = Field::Date;
            type_text(&mut editor, "12/01/2026");
            press(&mut editor, KeyCode::Tab);
            assert_eq!(editor.form.date, date(2026, 12, 1));
        }

        #[test]
        fn leaving_invalid_date_reports_error() {
            let mut editor = EntryEditor::new(today());
            editor.focus = Field::Date;
            type_text(&mut editor, "99");
            assert!(matches!(
                press(&mut editor, KeyCode::Tab),
                Reaction::Error(_)
            ));
        }

        #[test]
        fn leaving_invalid_date_keeps_date() {
            let mut editor = EntryEditor::new(today());
            editor.focus = Field::Date;
            type_text(&mut editor, "99");
            press(&mut editor, KeyCode::Tab);
            assert_eq!(editor.form.date, today());
        }

        #[test]
        fn typing_bill_memo_fills_category_text() {
            let mut editor = EntryEditor::new(today());
            type_text(&mut editor, "spotify");
            assert_eq!(editor.form.category, "Subscription");
        }

        #[test]
        fn typing_on_category_edits_text() {
            let mut editor = EntryEditor::new(today());
            editor.focus = Field::Category;
            type_text(&mut editor, "Gas");
            assert_eq!(editor.form.category, "Gas");
        }

        #[test]
        fn enter_on_category_accepts_suggestion() {
            let mut editor = EntryEditor::new(today());
            editor.focus = Field::Category;
            type_text(&mut editor, "gro");
            press(&mut editor, KeyCode::Enter);
            assert_eq!(editor.form.category, "Groceries");
        }

        #[test]
        fn enter_on_unknown_category_moves_to_from() {
            let mut editor = EntryEditor::new(today());
            editor.focus = Field::Category;
            type_text(&mut editor, "Brand New");
            press(&mut editor, KeyCode::Enter);
            assert_eq!(editor.focus, Field::From);
        }

        #[test]
        fn tab_on_category_keeps_typed_text() {
            let mut editor = EntryEditor::new(today());
            editor.focus = Field::Category;
            type_text(&mut editor, "gro");
            press(&mut editor, KeyCode::Tab);
            assert_eq!(editor.form.category, "gro");
        }

        #[test]
        fn suggestions_list_matches_for_category_field() {
            let mut editor = EntryEditor::new(today());
            editor.focus = Field::Category;
            type_text(&mut editor, "sub");
            assert_eq!(editor.suggestions(&data()), vec!["Subscription"]);
        }

        #[test]
        fn editing_transaction_fills_category_text() {
            let editor = EntryEditor::edit(&data().transactions[1]);
            assert_eq!(editor.form.category, "Groceries");
        }

        #[test]
        fn enter_on_from_accepts_suggestion() {
            let mut editor = EntryEditor::new(today());
            editor.focus = Field::From;
            type_text(&mut editor, "emp");
            press(&mut editor, KeyCode::Enter);
            assert_eq!(editor.form.from_account, "Empower Checking");
        }

        #[test]
        fn enter_on_to_accepts_highlighted_suggestion() {
            let mut editor = EntryEditor::new(today());
            editor.focus = Field::To;
            type_text(&mut editor, "a");
            press(&mut editor, KeyCode::Down);
            press(&mut editor, KeyCode::Enter);
            assert_eq!(editor.form.to_account, "Nat Grid");
        }

        #[test]
        fn suggestions_list_matches_for_focused_account_field() {
            let mut editor = EntryEditor::new(today());
            editor.focus = Field::To;
            type_text(&mut editor, "grid");
            assert_eq!(editor.suggestions(&data()), vec!["Nat Grid"]);
        }
    }

    mod entry_submit {
        use super::*;

        #[test]
        fn enter_on_disabled_save_reports_error() {
            let mut editor = EntryEditor::new(today());
            editor.focus = Field::Save;
            assert_eq!(
                press(&mut editor, KeyCode::Enter),
                Reaction::Error("Fill in amount, from account and to account to save".into())
            );
        }

        #[test]
        fn ctrl_s_creates_transaction_in_other_by_default() {
            let mut editor = filled_entry();
            assert_eq!(
                editor.handle_key(&ctrl('s'), &data()),
                Reaction::Run(Command::CreateTransaction(TransactionDraft {
                    date: today(),
                    memo: "Groceries".into(),
                    amount: Money::from_cents(4550),
                    category: String::new(),
                    from_account: "Empower Checking".into(),
                    to_account: "Stop & Shop".into(),
                    from_cleared: false,
                    to_cleared: false,
                }))
            );
        }

        #[test]
        fn new_category_name_is_saved_in_draft() {
            let mut editor = filled_entry();
            editor.focus = Field::Category;
            type_text(&mut editor, " Brand New ");
            assert!(matches!(
                editor.handle_key(&ctrl('s'), &data()),
                Reaction::Run(Command::CreateTransaction(draft)) if draft.category == "Brand New"
            ));
        }

        #[test]
        fn editing_existing_transaction_updates_it() {
            let txn = &data().transactions[1];
            let mut editor = EntryEditor::edit(txn);
            assert!(matches!(
                editor.handle_key(&ctrl('s'), &data()),
                Reaction::Run(Command::UpdateTransaction(id, _)) if id == txn.id
            ));
        }

        #[test]
        fn same_from_and_to_reports_validation_error() {
            let mut editor = filled_entry();
            editor.form.to_account = "empower checking".into();
            assert_eq!(
                editor.handle_key(&ctrl('s'), &data()),
                Reaction::Error("from and to must be different accounts".into())
            );
        }
    }

    mod cleared_checkboxes {
        use super::*;

        /// The edit dialog for a transaction cleared on its From side only.
        fn editing() -> EntryEditor {
            let mut txn = data().transactions[1].clone();
            txn.from_cleared = true;
            EntryEditor::edit(&txn)
        }

        #[test]
        fn edit_dialog_shows_both_boxes_before_save() {
            let order = editing().focus_order();
            assert_eq!(
                order[order.len() - 3..],
                [Field::ClearedFrom, Field::ClearedTo, Field::Save]
            );
        }

        #[test]
        fn new_entries_have_no_boxes() {
            assert!(
                !EntryEditor::new(today())
                    .focus_order()
                    .contains(&Field::ClearedFrom)
            );
        }

        #[test]
        fn boxes_are_labelled_with_the_accounts_and_start_as_the_transaction_is() {
            let editor = editing();
            assert_eq!(
                (
                    editor.checkbox(Field::ClearedFrom),
                    editor.checkbox(Field::ClearedTo)
                ),
                (
                    Some(("Cleared on Empower Checking".into(), true)),
                    Some(("Cleared on Nat Grid".into(), false))
                )
            );
        }

        #[test]
        fn space_toggles_the_focused_box() {
            let mut editor = editing();
            editor.focus = Field::ClearedTo;
            press(&mut editor, KeyCode::Char(' '));
            assert!(editor.form.to_cleared && editor.form.from_cleared);
        }

        #[test]
        fn space_twice_restores_it() {
            let mut editor = editing();
            editor.focus = Field::ClearedFrom;
            press(&mut editor, KeyCode::Char(' '));
            press(&mut editor, KeyCode::Char(' '));
            assert!(editor.form.from_cleared);
        }

        #[test]
        fn typing_letters_does_not_toggle() {
            let mut editor = editing();
            editor.focus = Field::ClearedFrom;
            assert_eq!(press(&mut editor, KeyCode::Char('x')), Reaction::Ignored);
        }

        #[test]
        fn enter_moves_on_without_toggling() {
            let mut editor = editing();
            editor.focus = Field::ClearedFrom;
            press(&mut editor, KeyCode::Enter);
            assert_eq!(
                (editor.focus, editor.form.from_cleared),
                (Field::ClearedTo, true)
            );
        }

        #[test]
        fn saving_sends_the_marks() {
            let mut editor = editing();
            editor.focus = Field::ClearedTo;
            press(&mut editor, KeyCode::Char(' '));
            assert!(matches!(
                editor.handle_key(&ctrl('s'), &data()),
                Reaction::Run(Command::UpdateTransaction(_, draft))
                    if draft.from_cleared && draft.to_cleared
            ));
        }
    }

    mod entry_repeat {
        use super::*;

        fn on_repeat() -> EntryEditor {
            let mut editor = filled_entry();
            editor.focus = Field::Repeat;
            editor
        }

        #[test]
        fn right_on_repeat_chooses_day() {
            let mut editor = on_repeat();
            press(&mut editor, KeyCode::Right);
            assert_eq!(editor.form.repeat, Some(Interval::Day));
        }

        #[test]
        fn left_on_repeat_wraps_to_year() {
            let mut editor = on_repeat();
            press(&mut editor, KeyCode::Left);
            assert_eq!(editor.form.repeat, Some(Interval::Year));
        }

        #[test]
        fn repeating_shows_every_and_until() {
            let mut editor = on_repeat();
            press(&mut editor, KeyCode::Right);
            press(&mut editor, KeyCode::Tab);
            assert_eq!(editor.focus, Field::Every);
        }

        #[test]
        fn weekly_save_creates_a_repeat() {
            let mut editor = on_repeat();
            editor.form.date = date(2026, 12, 10);
            editor.date_input.reset(editor.form.date);
            editor.form.repeat = Some(Interval::Week);
            let Reaction::Run(Command::CreateRepeat(draft)) =
                editor.handle_key(&ctrl('s'), &data())
            else {
                panic!("not a repeating save");
            };
            assert_eq!(draft.rule.interval, Interval::Week);
        }

        #[test]
        fn bad_period_is_an_error() {
            let mut editor = on_repeat();
            editor.form.repeat = Some(Interval::Week);
            editor.form.repeat_every = "0".into();
            assert_eq!(
                editor.handle_key(&ctrl('s'), &data()),
                Reaction::Error("repeat every must be a whole number of at least 1".into())
            );
        }

        #[test]
        fn note_after_until_counts_the_transactions() {
            let mut editor = on_repeat();
            editor.form.date = date(2026, 12, 10);
            editor.form.repeat = Some(Interval::Week);
            let (note, problem) = editor.note_after(Field::Until, today()).unwrap();
            assert!(
                !problem && note.starts_with("Repeats every week from 12/10/2026, no end: saves"),
                "{note}"
            );
        }

        #[test]
        fn every_suffix_names_the_unit() {
            let mut editor = on_repeat();
            editor.form.repeat = Some(Interval::Month);
            editor.form.repeat_every = "3".into();
            assert_eq!(editor.suffix(Field::Every), Some(" months".into()));
        }

        #[test]
        fn until_placeholder_says_blank_is_no_end() {
            assert_eq!(
                filled_entry().placeholder(Field::Until),
                Some(messages::REPEAT_UNTIL_HINT.into())
            );
        }

        #[test]
        fn saving_turns_repeat_off() {
            let mut editor = on_repeat();
            editor.form.repeat = Some(Interval::Week);
            editor.reset_after_save();
            assert_eq!(editor.form.repeat, None);
        }
    }

    mod balance_check {
        use super::*;

        #[test]
        fn typing_on_check_account_suggests_accounts() {
            let mut editor = EntryEditor::new(today());
            editor.focus = Field::CheckAccount;
            type_text(&mut editor, "emp");
            assert_eq!(editor.suggestions(&data()), vec!["Empower Checking"]);
        }

        #[test]
        fn leaving_check_amount_rounds_it() {
            let mut editor = EntryEditor::new(today());
            editor.focus = Field::CheckAmount;
            type_text(&mut editor, "12.345");
            press(&mut editor, KeyCode::Tab);
            assert_eq!(editor.check.amount, "12.35");
        }

        #[test]
        fn saving_keeps_the_check() {
            let mut editor = filled_entry();
            editor.check.account = "Empower Checking".into();
            editor.reset_after_save();
            assert_eq!(editor.check.account, "Empower Checking");
        }
    }

    mod entry_reset_after_save {
        use super::*;

        fn reset() -> EntryEditor {
            let mut editor = filled_entry();
            editor.form.date = date(2026, 12, 1);
            editor.focus = Field::Save;
            editor.reset_after_save();
            editor
        }

        #[test]
        fn keeps_date() {
            assert_eq!(reset().form.date, date(2026, 12, 1));
        }

        #[test]
        fn clears_amount() {
            assert_eq!(reset().form.amount, "");
        }

        #[test]
        fn focuses_description() {
            assert_eq!(reset().focus, Field::Memo);
        }
    }

    mod entry_clear {
        use super::*;

        /// A new entry with every part of its state changed from launch.
        fn cleared() -> EntryEditor {
            let mut editor = filled_entry();
            editor.form.category = "Groceries".into();
            editor.form.date = date(2026, 12, 1);
            editor.date_input = DateInput::new(date(2026, 12, 1));
            editor.form.repeat = Some(Interval::Week);
            editor.form.repeat_every = "2".into();
            editor.form.repeat_until = "12/31/2026".into();
            editor.check.account = "Empower Checking".into();
            editor.check.amount = "800".into();
            editor.focus = Field::CheckAccount;
            editor.highlighted = 1;
            editor.clear(today());
            editor
        }

        #[test]
        fn matches_a_freshly_opened_form() {
            assert_eq!(cleared(), EntryEditor::new(today()));
        }

        #[test]
        fn sets_the_date_to_today() {
            assert_eq!(cleared().form.date, today());
        }

        #[test]
        fn resets_the_date_text_to_today() {
            assert_eq!(cleared().date_input, DateInput::new(today()));
        }

        #[test]
        fn turns_repeat_off() {
            assert_eq!(cleared().form.repeat, None);
        }

        #[test]
        fn empties_the_balance_check() {
            assert_eq!(cleared().check, BalanceCheck::default());
        }

        #[test]
        fn focuses_description() {
            assert_eq!(cleared().focus, Field::Memo);
        }

        #[test]
        fn resets_the_highlighted_suggestion() {
            assert_eq!(cleared().highlighted, 0);
        }

        #[test]
        fn discards_a_half_typed_date() {
            let mut editor = EntryEditor::new(today());
            editor.focus = Field::Date;
            type_text(&mut editor, "12/");
            editor.clear(today());
            assert_eq!(editor, EntryEditor::new(today()));
        }

        #[test]
        fn leaves_edit_mode() {
            let mut editor = EntryEditor::edit(&data().transactions[1]);
            editor.clear(today());
            assert_eq!(editor.editing, None);
        }

        #[test]
        fn ctrl_l_is_not_typed_into_the_description() {
            let mut editor = EntryEditor::new(today());
            assert_eq!(editor.handle_key(&ctrl('l'), &data()), Reaction::Ignored);
        }
    }

    mod bill_editor {
        use super::*;

        #[test]
        fn has_no_date_field() {
            assert!(!BillEditor::new().fields().contains(&Field::Date));
        }

        #[test]
        fn ctrl_s_creates_bill() {
            let mut editor = BillEditor::new();
            type_text(&mut editor, "Netflix");
            editor.form.amount = "15.49".into();
            assert_eq!(
                editor.handle_key(&ctrl('s'), &data()),
                Reaction::Run(Command::CreateBill(BillDraft {
                    memo: "Netflix".into(),
                    amount: Money::from_cents(1549),
                    category: String::new(),
                    from_account: None,
                    to_account: None,
                }))
            );
        }

        #[test]
        fn typed_category_is_saved_in_bill_draft() {
            let mut editor = BillEditor::new();
            type_text(&mut editor, "Netflix");
            editor.form.amount = "15.49".into();
            editor.focus = Field::Category;
            type_text(&mut editor, "Streaming");
            assert!(matches!(
                editor.handle_key(&ctrl('s'), &data()),
                Reaction::Run(Command::CreateBill(draft)) if draft.category == "Streaming"
            ));
        }

        #[test]
        fn enter_on_bill_category_accepts_suggestion() {
            let mut editor = BillEditor::new();
            editor.focus = Field::Category;
            type_text(&mut editor, "sub");
            press(&mut editor, KeyCode::Enter);
            assert_eq!(editor.form.category, "Subscription");
        }

        #[test]
        fn editing_bill_fills_category_text() {
            assert_eq!(
                BillEditor::edit(&data().bills[0]).form.category,
                "Subscription"
            );
        }

        #[test]
        fn editing_existing_bill_updates_it() {
            let bill = &data().bills[0];
            let mut editor = BillEditor::edit(bill);
            assert!(matches!(
                editor.handle_key(&ctrl('s'), &data()),
                Reaction::Run(Command::UpdateBill(id, _)) if id == bill.id
            ));
        }

        #[test]
        fn save_without_amount_reports_error() {
            let mut editor = BillEditor::new();
            type_text(&mut editor, "Netflix");
            assert_eq!(
                editor.handle_key(&ctrl('s'), &data()),
                Reaction::Error("Fill in amount to save".into())
            );
        }

        #[test]
        fn leaving_amount_rounds_it() {
            let mut editor = BillEditor::new();
            editor.focus = Field::Amount;
            type_text(&mut editor, "9.999");
            press(&mut editor, KeyCode::Tab);
            assert_eq!(editor.form.amount, "10.00");
        }

        #[test]
        fn typing_matching_bill_memo_does_not_autofill() {
            let mut editor = BillEditor::new();
            type_text(&mut editor, "Spotify");
            assert_eq!(editor.form.amount, "");
        }
    }

    mod repeat_editor {
        use txn_core::RepeatId;

        use super::*;
        use crate::test_support::rent_repeat;

        #[test]
        fn starts_filled_from_the_repeat() {
            let editor = RepeatEditor::edit(&rent_repeat());
            assert_eq!(
                (editor.form.memo.as_str(), editor.form.amount.as_str()),
                ("Rent", "500.00")
            );
        }

        #[test]
        fn has_every_and_until_but_no_date() {
            let fields = RepeatEditor::edit(&rent_repeat()).fields();
            assert!(fields.contains(&Field::Every) && !fields.contains(&Field::Date));
        }

        #[test]
        fn repeat_field_cycles_the_unit_without_never() {
            let mut editor = RepeatEditor::edit(&rent_repeat());
            editor.focus = Field::Repeat;
            press(&mut editor, KeyCode::Right);
            assert_eq!(editor.value(Field::Repeat), "Year");
        }

        #[test]
        fn repeat_field_wraps_backwards() {
            let mut editor = RepeatEditor::edit(&rent_repeat());
            editor.focus = Field::Repeat;
            editor.form.unit = Interval::Day;
            press(&mut editor, KeyCode::Left);
            assert_eq!(editor.form.unit, Interval::Year);
        }

        #[test]
        fn until_shows_the_no_end_hint_when_blank() {
            let editor = RepeatEditor::edit(&rent_repeat());
            assert_eq!(
                editor.placeholder(Field::Until).as_deref(),
                Some("blank = no end")
            );
        }

        #[test]
        fn note_after_until_describes_the_schedule() {
            let editor = RepeatEditor::edit(&rent_repeat());
            let (note, problem) = editor.note_after(Field::Until, today()).unwrap();
            assert!(
                !problem && note.starts_with("Repeats every month from 12/1/2026, no end"),
                "{note}"
            );
        }

        #[test]
        fn a_bad_period_is_a_problem_note() {
            let mut editor = RepeatEditor::edit(&rent_repeat());
            editor.form.every = "0".into();
            assert!(editor.note_after(Field::Until, today()).unwrap().1);
        }

        #[test]
        fn ctrl_s_updates_the_repeat() {
            let mut editor = RepeatEditor::edit(&rent_repeat());
            type_text(&mut editor, "!");
            let Reaction::Run(Command::UpdateRepeat(id, draft)) =
                editor.handle_key(&ctrl('s'), &data())
            else {
                panic!("expected an update");
            };
            assert_eq!(
                (id, draft.transaction.memo.as_str()),
                (RepeatId(4), "Rent!")
            );
        }

        #[test]
        fn save_without_a_positive_amount_reports_it() {
            let mut editor = RepeatEditor::edit(&rent_repeat());
            editor.form.amount = String::new();
            assert_eq!(
                editor.handle_key(&ctrl('s'), &data()),
                Reaction::Error("Fill in amount to save".into())
            );
        }

        #[test]
        fn esc_cancels() {
            let mut editor = RepeatEditor::edit(&rent_repeat());
            assert_eq!(press(&mut editor, KeyCode::Esc), Reaction::Cancel);
        }
    }

    mod part_of_repeat {
        use super::*;
        use crate::test_support::rent_repeat;

        #[test]
        fn edit_dialog_notes_the_repeat_under_the_date() {
            let repeat = rent_repeat();
            let editor = EntryEditor::edit(&data().transactions[0]).part_of_repeat(Some(&repeat));
            assert_eq!(
                editor.note_after(Field::Date, today()),
                Some((messages::part_of_repeat(&repeat), false))
            );
        }

        #[test]
        fn no_note_without_a_repeat() {
            let editor = EntryEditor::edit(&data().transactions[0]).part_of_repeat(None);
            assert_eq!(editor.note_after(Field::Date, today()), None);
        }
    }
}
