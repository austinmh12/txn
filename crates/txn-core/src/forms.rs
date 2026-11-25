//! Editable form state for the Entry and Bills pages.
//!
//! Every UI keeps its text inputs in these structs so validation, rounding and
//! bill auto-fill behave identically in the terminal, desktop and web apps.

use chrono::NaiveDate;

use crate::matching::find_by_name;
use crate::model::{
    Account, Bill, BillDraft, BillId, Transaction, TransactionDraft, ValidationError,
};
use crate::money::{Money, ParseMoneyError};

/// Why a form could not be turned into a draft.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FormError {
    /// The amount text is not a number.
    #[error(transparent)]
    Amount(#[from] ParseMoneyError),
    /// The values break a domain rule.
    #[error(transparent)]
    Validation(#[from] ValidationError),
}

/// A field of the entry or bill form, used to report what is still missing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FormField {
    /// Bill memo.
    Memo,
    /// Amount; missing when blank, not a number, or not positive.
    Amount,
    /// Source account.
    From,
    /// Destination account.
    To,
}

impl FormField {
    /// Lower-case name used in hints.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Memo => "memo",
            Self::Amount => "amount",
            Self::From => "from account",
            Self::To => "to account",
        }
    }
}

/// `"Fill in amount, from account and to account to save"`, or `None`
/// when nothing is missing.
fn save_hint(missing: &[FormField]) -> Option<String> {
    let (last, rest) = missing.split_last()?;
    let fields = if rest.is_empty() {
        last.label().to_owned()
    } else {
        let rest: Vec<&str> = rest.iter().map(|f| f.label()).collect();
        format!("{} and {}", rest.join(", "), last.label())
    };
    Some(format!("Fill in {fields} to save"))
}

fn is_blank(text: &str) -> bool {
    text.trim().is_empty()
}

/// Text input state of the transaction entry form.
///
/// # Examples
///
/// ```
/// # use chrono::NaiveDate;
/// # use txn_core::EntryForm;
/// let mut form = EntryForm::new(NaiveDate::from_ymd_opt(2026, 11, 24).unwrap());
/// form.amount = "200.817".into();
/// form.from_account = "Empower Checking".into();
/// form.to_account = "Nat Grid".into();
/// assert!(form.can_save());
///
/// form.round_amount();
/// assert_eq!(form.amount, "200.82");
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntryForm {
    /// Selected date.
    pub date: NaiveDate,
    /// Free-form memo. Change it with [`EntryForm::set_memo`] to trigger bill auto-fill.
    pub memo: String,
    /// Raw amount text as typed.
    pub amount: String,
    /// Category name as typed; blank saves as "Other", and an unknown name
    /// creates the category on save.
    pub category: String,
    /// Source account name as typed.
    pub from_account: String,
    /// Destination account name as typed.
    pub to_account: String,
    applied_bill: Option<BillId>,
}

impl EntryForm {
    /// An empty form dated `date`.
    #[must_use]
    pub fn new(date: NaiveDate) -> Self {
        Self {
            date,
            memo: String::new(),
            amount: String::new(),
            category: String::new(),
            from_account: String::new(),
            to_account: String::new(),
            applied_bill: None,
        }
    }

    /// A form pre-filled from an existing transaction, for editing.
    #[must_use]
    pub fn from_transaction(txn: &Transaction) -> Self {
        Self {
            date: txn.date,
            memo: txn.memo.clone(),
            amount: txn.amount.to_input_string(),
            category: txn.category.name.clone(),
            from_account: txn.from.name.clone(),
            to_account: txn.to.name.clone(),
            applied_bill: None,
        }
    }

    /// The parsed, rounded amount, or `None` if the text is not a number.
    #[must_use]
    pub fn parsed_amount(&self) -> Option<Money> {
        Money::parse(&self.amount).ok()
    }

    /// Whether the Save button should be enabled: the amount is a positive
    /// number and both account names are filled in.
    #[must_use]
    pub fn can_save(&self) -> bool {
        self.missing_fields().is_empty()
    }

    /// Required fields that still block saving, in form order. Empty exactly
    /// when [`EntryForm::can_save`] is `true`.
    #[must_use]
    pub fn missing_fields(&self) -> Vec<FormField> {
        let amount_ok = self.parsed_amount().is_some_and(Money::is_positive);
        [
            (!amount_ok, FormField::Amount),
            (is_blank(&self.from_account), FormField::From),
            (is_blank(&self.to_account), FormField::To),
        ]
        .into_iter()
        .filter_map(|(missing, field)| missing.then_some(field))
        .collect()
    }

    /// Hint shown next to a disabled Save button, e.g.
    /// `"Fill in amount and to account to save"`.
    #[must_use]
    pub fn save_hint(&self) -> Option<String> {
        save_hint(&self.missing_fields())
    }

    /// Replaces the memo. If it now matches a bill's memo (ignoring case) the
    /// bill's values are filled in via [`EntryForm::apply_bill`].
    ///
    /// A bill is applied once per match, so the user can override its values
    /// without them being overwritten on the next keystroke.
    ///
    /// Returns the bill that was applied, if any.
    pub fn set_memo<'a>(&mut self, memo: impl Into<String>, bills: &'a [Bill]) -> Option<&'a Bill> {
        self.memo = memo.into();
        let Some(bill) = find_by_name(bills, &self.memo) else {
            self.applied_bill = None;
            return None;
        };
        if self.applied_bill == Some(bill.id) {
            return None;
        }
        self.apply_bill(bill);
        Some(bill)
    }

    /// Copies a bill's memo, amount and category, plus whichever accounts the
    /// bill defines. Accounts the bill leaves unset keep their current text.
    pub fn apply_bill(&mut self, bill: &Bill) {
        self.memo.clone_from(&bill.memo);
        self.amount = bill.amount.to_input_string();
        self.category.clone_from(&bill.category.name);
        if let Some(from) = &bill.from {
            self.from_account.clone_from(&from.name);
        }
        if let Some(to) = &bill.to {
            self.to_account.clone_from(&to.name);
        }
        self.applied_bill = Some(bill.id);
    }

    /// Rewrites the amount text rounded to two decimals, e.g. after the input
    /// loses focus. Unparseable text is left unchanged.
    pub fn round_amount(&mut self) {
        round_amount_text(&mut self.amount);
    }

    /// Clears every field except the date, ready for the next entry.
    pub fn clear(&mut self) {
        *self = Self::new(self.date);
    }

    /// Builds a validated draft. A blank category saves as "Other".
    ///
    /// # Errors
    ///
    /// [`FormError::Amount`] if the amount does not parse, or
    /// [`FormError::Validation`] if the draft breaks a rule.
    pub fn to_draft(&self) -> Result<TransactionDraft, FormError> {
        let draft = TransactionDraft {
            date: self.date,
            memo: self.memo.trim().to_owned(),
            amount: Money::parse(&self.amount)?,
            category: self.category.trim().to_owned(),
            from_account: self.from_account.trim().to_owned(),
            to_account: self.to_account.trim().to_owned(),
        };
        draft.validate()?;
        Ok(draft)
    }
}

/// Text input state of the create/edit bill form.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BillForm {
    /// Memo that triggers the bill.
    pub memo: String,
    /// Raw amount text as typed.
    pub amount: String,
    /// Category name as typed; blank saves as "Other", and an unknown name
    /// creates the category on save.
    pub category: String,
    /// Optional source account name.
    pub from_account: String,
    /// Optional destination account name.
    pub to_account: String,
}

impl BillForm {
    /// A form pre-filled from an existing bill, for editing.
    #[must_use]
    pub fn from_bill(bill: &Bill) -> Self {
        let name = |account: Option<&Account>| account.map(|a| a.name.clone()).unwrap_or_default();
        Self {
            memo: bill.memo.clone(),
            amount: bill.amount.to_input_string(),
            category: bill.category.name.clone(),
            from_account: name(bill.from.as_ref()),
            to_account: name(bill.to.as_ref()),
        }
    }

    /// Whether the Save button should be enabled: memo filled in and the
    /// amount is a positive number.
    #[must_use]
    pub fn can_save(&self) -> bool {
        self.missing_fields().is_empty()
    }

    /// Rewrites the amount text rounded to two decimals. Unparseable text is
    /// left unchanged.
    pub fn round_amount(&mut self) {
        round_amount_text(&mut self.amount);
    }

    /// Required fields that still block saving. Empty exactly when
    /// [`BillForm::can_save`] is `true`.
    #[must_use]
    pub fn missing_fields(&self) -> Vec<FormField> {
        let amount_ok = Money::parse(&self.amount).is_ok_and(Money::is_positive);
        [
            (is_blank(&self.memo), FormField::Memo),
            (!amount_ok, FormField::Amount),
        ]
        .into_iter()
        .filter_map(|(missing, field)| missing.then_some(field))
        .collect()
    }

    /// Hint shown next to a disabled Save button.
    #[must_use]
    pub fn save_hint(&self) -> Option<String> {
        save_hint(&self.missing_fields())
    }

    /// Builds a validated draft; blank account names become `None` and a
    /// blank category saves as "Other".
    ///
    /// # Errors
    ///
    /// [`FormError::Amount`] if the amount does not parse, or
    /// [`FormError::Validation`] if the draft breaks a rule.
    pub fn to_draft(&self) -> Result<BillDraft, FormError> {
        let optional = |name: &str| {
            Some(name.trim())
                .filter(|n| !n.is_empty())
                .map(str::to_owned)
        };
        let draft = BillDraft {
            memo: self.memo.trim().to_owned(),
            amount: Money::parse(&self.amount)?,
            category: self.category.trim().to_owned(),
            from_account: optional(&self.from_account),
            to_account: optional(&self.to_account),
        };
        draft.validate()?;
        Ok(draft)
    }
}

fn round_amount_text(text: &mut String) {
    if let Ok(amount) = Money::parse(text) {
        *text = amount.to_input_string();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::fixtures::{account, category, date, transaction};

    fn spotify() -> Bill {
        Bill {
            id: BillId(7),
            memo: "Spotify".into(),
            amount: Money::from_cents(2199),
            category: category(5, "Subscription"),
            from: Some(account(1, "Empower Checking")),
            to: Some(account(9, "Spotify")),
        }
    }

    fn savings() -> Bill {
        Bill {
            id: BillId(8),
            memo: "Savings".into(),
            amount: Money::from_cents(17_977),
            category: category(6, "Paycheck"),
            from: None,
            to: Some(account(2, "Ally Savings")),
        }
    }

    fn filled_entry() -> EntryForm {
        EntryForm {
            amount: "200.82".into(),
            from_account: "Empower Checking".into(),
            to_account: "Nat Grid".into(),
            ..EntryForm::new(date(2026, 11, 24))
        }
    }

    mod entry_new {
        use super::*;

        #[test]
        fn starts_with_blank_fields() {
            let form = EntryForm::new(date(2026, 11, 24));
            assert_eq!(
                (
                    form.memo,
                    form.amount,
                    form.category,
                    form.from_account,
                    form.to_account
                ),
                (
                    String::new(),
                    String::new(),
                    String::new(),
                    String::new(),
                    String::new()
                )
            );
        }

        #[test]
        fn cannot_save() {
            assert!(!EntryForm::new(date(2026, 11, 24)).can_save());
        }
    }

    mod entry_can_save {
        use super::*;

        #[test]
        fn true_when_amount_from_and_to_filled() {
            assert!(filled_entry().can_save());
        }

        #[test]
        fn false_when_amount_blank() {
            let form = EntryForm {
                amount: String::new(),
                ..filled_entry()
            };
            assert!(!form.can_save());
        }

        #[test]
        fn false_when_amount_not_a_number() {
            let form = EntryForm {
                amount: "abc".into(),
                ..filled_entry()
            };
            assert!(!form.can_save());
        }

        #[test]
        fn false_when_amount_zero() {
            let form = EntryForm {
                amount: "0.001".into(),
                ..filled_entry()
            };
            assert!(!form.can_save());
        }

        #[test]
        fn false_when_from_blank() {
            let form = EntryForm {
                from_account: "  ".into(),
                ..filled_entry()
            };
            assert!(!form.can_save());
        }

        #[test]
        fn false_when_to_blank() {
            let form = EntryForm {
                to_account: String::new(),
                ..filled_entry()
            };
            assert!(!form.can_save());
        }
    }

    mod entry_set_memo {
        use super::*;

        #[test]
        fn applies_matching_bill_ignoring_case() {
            let bills = [spotify(), savings()];
            let mut form = EntryForm::new(date(2026, 11, 27));
            form.set_memo("spotify", &bills);
            assert_eq!(form.amount, "21.99");
        }

        #[test]
        fn returns_applied_bill() {
            let bills = [spotify()];
            let mut form = EntryForm::new(date(2026, 11, 27));
            let applied = form.set_memo("Spotify", &bills).map(|b| b.id);
            assert_eq!(applied, Some(BillId(7)));
        }

        #[test]
        fn leaves_fields_alone_when_no_bill_matches() {
            let bills = [spotify()];
            let mut form = filled_entry();
            form.set_memo("Spot", &bills);
            assert_eq!(form.amount, "200.82");
        }

        #[test]
        fn does_not_reapply_same_bill_over_user_edits() {
            let bills = [spotify()];
            let mut form = EntryForm::new(date(2026, 11, 27));
            form.set_memo("Spotify", &bills);
            form.amount = "25.00".into();
            form.set_memo("Spotify ", &bills);
            assert_eq!(form.amount, "25.00");
        }

        #[test]
        fn reapplies_bill_after_memo_stops_matching() {
            let bills = [spotify()];
            let mut form = EntryForm::new(date(2026, 11, 27));
            form.set_memo("Spotify", &bills);
            form.amount = "25.00".into();
            form.set_memo("Spotif", &bills);
            form.set_memo("Spotify", &bills);
            assert_eq!(form.amount, "21.99");
        }
    }

    mod entry_apply_bill {
        use super::*;

        fn applied(bill: &Bill) -> EntryForm {
            let mut form = EntryForm {
                from_account: "Typed From".into(),
                to_account: "Typed To".into(),
                ..EntryForm::new(date(2026, 11, 26))
            };
            form.apply_bill(bill);
            form
        }

        #[test]
        fn copies_canonical_memo() {
            assert_eq!(applied(&spotify()).memo, "Spotify");
        }

        #[test]
        fn copies_category() {
            assert_eq!(applied(&spotify()).category, "Subscription");
        }

        #[test]
        fn copies_from_account() {
            assert_eq!(applied(&spotify()).from_account, "Empower Checking");
        }

        #[test]
        fn copies_to_account() {
            assert_eq!(applied(&savings()).to_account, "Ally Savings");
        }

        #[test]
        fn keeps_typed_account_the_bill_leaves_unset() {
            assert_eq!(applied(&savings()).from_account, "Typed From");
        }

        #[test]
        fn keeps_date() {
            assert_eq!(applied(&spotify()).date, date(2026, 11, 26));
        }
    }

    mod entry_round_amount {
        use super::*;

        #[test]
        fn rounds_to_two_decimals() {
            let mut form = EntryForm {
                amount: "$1,200.555".into(),
                ..filled_entry()
            };
            form.round_amount();
            assert_eq!(form.amount, "1200.56");
        }

        #[test]
        fn leaves_invalid_text_unchanged() {
            let mut form = EntryForm {
                amount: "12x".into(),
                ..filled_entry()
            };
            form.round_amount();
            assert_eq!(form.amount, "12x");
        }

        #[test]
        fn leaves_blank_text_unchanged() {
            let mut form = EntryForm {
                amount: String::new(),
                ..filled_entry()
            };
            form.round_amount();
            assert_eq!(form.amount, "");
        }
    }

    mod entry_clear {
        use super::*;

        #[test]
        fn resets_everything_but_the_date() {
            let mut form = filled_entry();
            form.memo = "Nat Grid".into();
            form.category = "Utilities".into();
            form.clear();
            assert_eq!(form, EntryForm::new(date(2026, 11, 24)));
        }

        #[test]
        fn allows_same_bill_to_apply_again() {
            let bills = [spotify()];
            let mut form = EntryForm::new(date(2026, 11, 27));
            form.set_memo("Spotify", &bills);
            form.clear();
            assert!(form.set_memo("Spotify", &bills).is_some());
        }
    }

    mod entry_from_transaction {
        use super::*;

        #[test]
        fn copies_every_field() {
            let txn = transaction(
                3,
                date(2026, 11, 24),
                "Nat Grid",
                20_082,
                &account(1, "Empower Checking"),
                &account(4, "Nat Grid"),
            );
            let form = EntryForm::from_transaction(&txn);
            assert_eq!(
                form,
                EntryForm {
                    memo: "Nat Grid".into(),
                    category: "Other".into(),
                    ..filled_entry()
                }
            );
        }
    }

    mod entry_to_draft {
        use super::*;

        #[test]
        fn builds_trimmed_rounded_draft() {
            let form = EntryForm {
                memo: " Nat Grid ".into(),
                amount: "200.817".into(),
                category: " Utilities ".into(),
                from_account: " Empower Checking".into(),
                to_account: "Nat Grid ".into(),
                ..EntryForm::new(date(2026, 11, 24))
            };
            assert_eq!(
                form.to_draft(),
                Ok(TransactionDraft {
                    date: date(2026, 11, 24),
                    memo: "Nat Grid".into(),
                    amount: Money::from_cents(20_082),
                    category: "Utilities".into(),
                    from_account: "Empower Checking".into(),
                    to_account: "Nat Grid".into(),
                })
            );
        }

        #[test]
        fn blank_category_saves_as_other() {
            let draft = filled_entry().to_draft().unwrap();
            assert_eq!(draft.category_name(), crate::OTHER_CATEGORY);
        }

        #[test]
        fn keeps_unknown_category_name_for_auto_create() {
            let form = EntryForm {
                category: "Brand New".into(),
                ..filled_entry()
            };
            assert_eq!(form.to_draft().unwrap().category, "Brand New");
        }

        #[test]
        fn reports_unparseable_amount() {
            let form = EntryForm {
                amount: "ten".into(),
                ..filled_entry()
            };
            assert!(matches!(form.to_draft(), Err(FormError::Amount(_))));
        }

        #[test]
        fn reports_same_account() {
            let form = EntryForm {
                to_account: "empower checking".into(),
                ..filled_entry()
            };
            assert_eq!(
                form.to_draft(),
                Err(FormError::Validation(ValidationError::SameAccount))
            );
        }
    }

    fn filled_bill() -> BillForm {
        BillForm {
            memo: "Spotify".into(),
            amount: "21.99".into(),
            category: "Subscription".into(),
            from_account: "Empower Checking".into(),
            to_account: String::new(),
        }
    }

    mod bill_can_save {
        use super::*;

        #[test]
        fn true_with_memo_and_amount_only() {
            let form = BillForm {
                from_account: String::new(),
                ..filled_bill()
            };
            assert!(form.can_save());
        }

        #[test]
        fn false_when_memo_blank() {
            let form = BillForm {
                memo: " ".into(),
                ..filled_bill()
            };
            assert!(!form.can_save());
        }

        #[test]
        fn false_when_amount_invalid() {
            let form = BillForm {
                amount: "-".into(),
                ..filled_bill()
            };
            assert!(!form.can_save());
        }
    }

    mod bill_round_amount {
        use super::*;

        #[test]
        fn rounds_to_two_decimals() {
            let mut form = BillForm {
                amount: "26.9876".into(),
                ..filled_bill()
            };
            form.round_amount();
            assert_eq!(form.amount, "26.99");
        }
    }

    mod bill_from_bill {
        use super::*;

        #[test]
        fn leaves_unset_account_blank() {
            assert_eq!(BillForm::from_bill(&savings()).from_account, "");
        }

        #[test]
        fn copies_every_field() {
            let form = BillForm::from_bill(&spotify());
            assert_eq!(
                form,
                BillForm {
                    to_account: "Spotify".into(),
                    ..filled_bill()
                }
            );
        }
    }

    mod bill_to_draft {
        use super::*;

        #[test]
        fn blank_account_becomes_none() {
            let draft = filled_bill().to_draft().unwrap();
            assert_eq!(draft.to_account, None);
        }

        #[test]
        fn builds_trimmed_draft() {
            let form = BillForm {
                memo: "  Spotify ".into(),
                category: String::new(),
                ..filled_bill()
            };
            assert_eq!(
                form.to_draft(),
                Ok(BillDraft {
                    memo: "Spotify".into(),
                    amount: Money::from_cents(2199),
                    category: String::new(),
                    from_account: Some("Empower Checking".into()),
                    to_account: None,
                })
            );
        }
    }

    mod entry_missing_fields {
        use super::*;

        #[test]
        fn empty_when_saveable() {
            assert_eq!(filled_entry().missing_fields(), []);
        }

        #[test]
        fn lists_every_blank_required_field_in_order() {
            let form = EntryForm::new(date(2026, 11, 24));
            assert_eq!(
                form.missing_fields(),
                [FormField::Amount, FormField::From, FormField::To]
            );
        }

        #[test]
        fn reports_non_positive_amount() {
            let form = EntryForm {
                amount: "0".into(),
                ..filled_entry()
            };
            assert_eq!(form.missing_fields(), [FormField::Amount]);
        }
    }

    mod entry_save_hint {
        use super::*;

        #[test]
        fn none_when_saveable() {
            assert_eq!(filled_entry().save_hint(), None);
        }

        #[test]
        fn single_field() {
            let form = EntryForm {
                to_account: String::new(),
                ..filled_entry()
            };
            assert_eq!(
                form.save_hint().as_deref(),
                Some("Fill in to account to save")
            );
        }

        #[test]
        fn two_fields_joined_with_and() {
            let form = EntryForm {
                amount: String::new(),
                to_account: String::new(),
                ..filled_entry()
            };
            assert_eq!(
                form.save_hint().as_deref(),
                Some("Fill in amount and to account to save")
            );
        }

        #[test]
        fn three_fields_use_commas_then_and() {
            let form = EntryForm::new(date(2026, 11, 24));
            assert_eq!(
                form.save_hint().as_deref(),
                Some("Fill in amount, from account and to account to save")
            );
        }
    }

    mod bill_missing_fields {
        use super::*;

        #[test]
        fn lists_memo_and_amount() {
            assert_eq!(
                BillForm::default().missing_fields(),
                [FormField::Memo, FormField::Amount]
            );
        }

        #[test]
        fn empty_when_saveable() {
            assert_eq!(filled_bill().missing_fields(), []);
        }

        #[test]
        fn hint_names_memo() {
            let form = BillForm {
                memo: String::new(),
                ..filled_bill()
            };
            assert_eq!(form.save_hint().as_deref(), Some("Fill in memo to save"));
        }
    }

    #[test]
    fn find_by_name_is_used_for_bill_lookup() {
        let bills = [spotify(), savings()];
        assert_eq!(
            find_by_name(&bills, "SAVINGS").map(|b| b.id),
            Some(BillId(8))
        );
    }
}
