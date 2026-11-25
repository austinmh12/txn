//! Keyboard-driven transaction and bill forms.
//!
//! [`EntryEditor`] backs the Entry page and the Transactions page's edit
//! dialog; [`BillEditor`] backs the Bills page. Both wrap the shared
//! `txn_core` form state and implement [`FormEditor`] so they share key
//! handling and rendering.

use chrono::NaiveDate;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use txn_core::{Bill, BillForm, BillId, EntryForm, Snapshot, Transaction, TransactionId};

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
    /// The Save button.
    Save,
}

impl Field {
    /// Label shown before the value.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Date => "Date",
            Self::Memo => "Description",
            Self::Amount => "Amount",
            Self::Category => "Category",
            Self::From => "From",
            Self::To => "To",
            Self::Save => "Save",
        }
    }

    /// Whether the field is free text with a cursor.
    pub const fn is_text(self) -> bool {
        matches!(
            self,
            Self::Date | Self::Memo | Self::Amount | Self::Category | Self::From | Self::To
        )
    }
}

/// Fields of the transaction form, in Tab order.
pub const ENTRY_FIELDS: [Field; 7] = [
    Field::Date,
    Field::Memo,
    Field::Amount,
    Field::Category,
    Field::From,
    Field::To,
    Field::Save,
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

/// State and behaviour common to the transaction and bill forms.
pub trait FormEditor {
    /// Panel title, e.g. "New Transaction".
    fn title(&self) -> &'static str;
    /// Fields in Tab order.
    fn fields(&self) -> &'static [Field];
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
            field @ (Field::From | Field::To) => {
                name_suggestions(&data.accounts, self.value(field))
            }
            _ => Vec::new(),
        }
    }

    /// Moves to the next (`forward`) or previous field, wrapping around.
    fn move_focus(&mut self, forward: bool) -> Reaction {
        let next = step(self.fields(), self.focus(), forward);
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
        }
    }

    /// A form pre-filled to edit `txn`.
    pub fn edit(txn: &Transaction) -> Self {
        Self {
            form: EntryForm::from_transaction(txn),
            date_input: DateInput::new(txn.date),
            focus: Field::Memo,
            highlighted: 0,
            editing: Some(txn.id),
        }
    }

    /// Clears the form after a successful save, keeping the date, and
    /// focuses the description for the next entry.
    pub fn reset_after_save(&mut self) {
        self.form.clear();
        self.date_input.reset(self.form.date);
        self.focus = Field::Memo;
        self.highlighted = 0;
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
        &ENTRY_FIELDS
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
            Field::Save => "Save",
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
        match self.form.to_draft() {
            Ok(draft) => Reaction::Run(match self.editing {
                Some(id) => Command::UpdateTransaction(id, draft),
                None => Command::CreateTransaction(draft),
            }),
            Err(err) => Reaction::Error(err.to_string()),
        }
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
            Field::Date => "",
            Field::Memo => &self.form.memo,
            Field::Amount => &self.form.amount,
            Field::Category => &self.form.category,
            Field::From => &self.form.from_account,
            Field::To => &self.form.to_account,
            Field::Save => "Save",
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
            Field::Date | Field::Save => false,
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
        fn tab_from_save_wraps_to_date() {
            let mut editor = EntryEditor::new(today());
            editor.focus = Field::Save;
            press(&mut editor, KeyCode::Tab);
            assert_eq!(editor.focus, Field::Date);
        }

        #[test]
        fn back_tab_from_date_wraps_to_save() {
            let mut editor = EntryEditor::new(today());
            editor.focus = Field::Date;
            press(&mut editor, KeyCode::BackTab);
            assert_eq!(editor.focus, Field::Save);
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
}
