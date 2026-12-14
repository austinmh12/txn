//! Editable form state for the Entry page, the repeat editor and the edit
//! dialogs.
//!
//! Every UI keeps its text inputs in these structs so validation and rounding
//! behave identically in the terminal, desktop and web apps.

use chrono::NaiveDate;

use crate::balances::balance_on;
use crate::dates::{format_date, parse_date};
use crate::matching::find_by_name;
use crate::model::{Account, Repeat, RepeatDraft, Transaction, TransactionDraft, ValidationError};
use crate::money::{Money, ParseMoneyError};
use crate::schedule::{Interval, Schedule, ScheduleError, horizon};

/// Why a form could not be turned into a draft.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FormError {
    /// The amount text is not a number.
    #[error(transparent)]
    Amount(#[from] ParseMoneyError),
    /// The values break a domain rule.
    #[error(transparent)]
    Validation(#[from] ValidationError),
    /// The repeat options are not usable.
    #[error(transparent)]
    Schedule(#[from] ScheduleError),
}

/// A field of the entry form, used to report what is still missing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FormField {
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
    /// Free-form memo.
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
    /// How the transaction repeats; `None` saves it once.
    pub repeat: Option<Interval>,
    /// Repeat period as typed: how many intervals apart occurrences are.
    pub repeat_every: String,
    /// Last repeat date as typed; blank means no end.
    pub repeat_until: String,
    /// Cleared on the From account (edit dialog checkbox
    /// [`messages::cleared_on`](crate::messages::cleared_on)). Carried from
    /// the transaction being edited so saving keeps it.
    pub from_cleared: bool,
    /// Cleared on the To account, as [`EntryForm::from_cleared`].
    pub to_cleared: bool,
}

/// What saving the entry form creates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EntrySave {
    /// One transaction.
    One(TransactionDraft),
    /// A repeat: saved with `create_repeat`, which generates its
    /// transactions.
    Repeat(RepeatDraft),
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
            repeat: None,
            repeat_every: "1".to_owned(),
            repeat_until: String::new(),
            from_cleared: false,
            to_cleared: false,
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
            from_cleared: txn.from_cleared,
            to_cleared: txn.to_cleared,
            ..Self::new(txn.date)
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
            from_cleared: self.from_cleared,
            to_cleared: self.to_cleared,
        };
        draft.validate()?;
        Ok(draft)
    }

    /// The repeat options, or `None` when the transaction is saved once.
    ///
    /// # Errors
    ///
    /// [`ScheduleError::BadPeriod`] or [`ScheduleError::BadEndDate`] for
    /// unreadable text.
    pub fn schedule(&self) -> Result<Option<Schedule>, ScheduleError> {
        self.repeat
            .map(|interval| parse_schedule(interval, &self.repeat_every, &self.repeat_until))
            .transpose()
    }

    /// Note shown under the repeat options on `today`, e.g. `Repeats every
    /// month from 12/10/2026, no end: saves 13 transactions through
    /// 12/10/2027 now and adds more as time passes`, or why they can't be
    /// used; `None` when the transaction doesn't repeat.
    #[must_use]
    pub fn repeat_note(&self, today: NaiveDate) -> Option<Result<String, String>> {
        let schedule = match self.schedule() {
            Ok(schedule) => schedule?,
            Err(e) => return Some(Err(crate::messages::capitalise(&e.to_string()))),
        };
        Some(schedule_note(&schedule, self.date, today))
    }

    /// Builds what Save creates: one draft, or a repeat. A repeat whose end
    /// date leaves room for only its first date saves just that one.
    ///
    /// # Errors
    ///
    /// As [`EntryForm::to_draft`], plus [`FormError::Schedule`] for unusable
    /// repeat options.
    pub fn to_save(&self) -> Result<EntrySave, FormError> {
        let draft = self.to_draft()?;
        let Some(rule) = self.schedule()? else {
            return Ok(EntrySave::One(draft));
        };
        rule.validate(draft.date)?;
        if rule.occurrences(draft.date).nth(1).is_none() {
            return Ok(EntrySave::One(draft));
        }
        Ok(EntrySave::Repeat(RepeatDraft {
            transaction: draft,
            rule,
        }))
    }
}

/// Reads the repeat options' text: `every` must be a whole number of at
/// least 1, and a blank `until` means no end.
fn parse_schedule(interval: Interval, every: &str, until: &str) -> Result<Schedule, ScheduleError> {
    let every = every
        .trim()
        .parse::<u32>()
        .ok()
        .filter(|n| *n > 0)
        .ok_or(ScheduleError::BadPeriod)?;
    let until = match until.trim() {
        "" => None,
        text => Some(parse_date(text).ok_or_else(|| ScheduleError::BadEndDate(text.to_owned()))?),
    };
    Ok(Schedule {
        every,
        interval,
        until,
    })
}

/// [`messages::repeat_note`](crate::messages::repeat_note) for `rule` from
/// `start` saved on `today`, or the capitalised reason it can't be saved.
fn schedule_note(rule: &Schedule, start: NaiveDate, today: NaiveDate) -> Result<String, String> {
    let through = horizon(today);
    let dates = rule
        .dates_in(start, None, through)
        .map_err(|e| crate::messages::capitalise(&e.to_string()))?;
    let more_later = rule.until.is_none_or(|until| until > through);
    Ok(crate::messages::repeat_note(
        rule, start, &dates, more_later,
    ))
}

/// Text input state of the repeat editor (Repeats page → Edit).
/// Saving replaces the repeat's upcoming transactions; past ones and ones
/// edited on their own stay.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepeatForm {
    /// First occurrence; later ones are counted from it.
    pub start: NaiveDate,
    /// Free-form memo.
    pub memo: String,
    /// Raw amount text as typed.
    pub amount: String,
    /// Category name as typed; blank saves as "Other".
    pub category: String,
    /// Source account name as typed.
    pub from_account: String,
    /// Destination account name as typed.
    pub to_account: String,
    /// Repeat period as typed.
    pub every: String,
    /// The unit; [`Interval::label`] gives its text.
    pub unit: Interval,
    /// Last date as typed; blank means no end.
    pub until: String,
}

impl RepeatForm {
    /// A form pre-filled from an existing repeat.
    #[must_use]
    pub fn from_repeat(repeat: &Repeat) -> Self {
        Self {
            start: repeat.start,
            memo: repeat.memo.clone(),
            amount: repeat.amount.to_input_string(),
            category: repeat.category.name.clone(),
            from_account: repeat.from.name.clone(),
            to_account: repeat.to.name.clone(),
            every: repeat.rule.every.to_string(),
            unit: repeat.rule.interval,
            until: repeat.rule.until.map(format_date).unwrap_or_default(),
        }
    }

    /// Required fields that still block saving, in form order.
    #[must_use]
    pub fn missing_fields(&self) -> Vec<FormField> {
        let amount_ok = Money::parse(&self.amount).is_ok_and(Money::is_positive);
        [
            (!amount_ok, FormField::Amount),
            (is_blank(&self.from_account), FormField::From),
            (is_blank(&self.to_account), FormField::To),
        ]
        .into_iter()
        .filter_map(|(missing, field)| missing.then_some(field))
        .collect()
    }

    /// Whether the Save button should be enabled.
    #[must_use]
    pub fn can_save(&self) -> bool {
        self.missing_fields().is_empty()
    }

    /// Hint shown next to a disabled Save button.
    #[must_use]
    pub fn save_hint(&self) -> Option<String> {
        save_hint(&self.missing_fields())
    }

    /// Rewrites the amount text rounded to two decimals; unreadable text is
    /// left unchanged.
    pub fn round_amount(&mut self) {
        round_amount_text(&mut self.amount);
    }

    /// The repeat options.
    ///
    /// # Errors
    ///
    /// [`ScheduleError::BadPeriod`] or [`ScheduleError::BadEndDate`] for
    /// unreadable text.
    pub fn schedule(&self) -> Result<Schedule, ScheduleError> {
        parse_schedule(self.unit, &self.every, &self.until)
    }

    /// Note under the repeat options on `today`, worded as on the Entry
    /// page, or why they can't be used.
    ///
    /// # Errors
    ///
    /// The capitalised reason the options can't be used.
    pub fn note(&self, today: NaiveDate) -> Result<String, String> {
        let rule = self
            .schedule()
            .map_err(|e| crate::messages::capitalise(&e.to_string()))?;
        schedule_note(&rule, self.start, today)
    }

    /// Builds a validated draft for `update_repeat`.
    ///
    /// # Errors
    ///
    /// [`FormError::Amount`], [`FormError::Schedule`] or
    /// [`FormError::Validation`].
    pub fn to_draft(&self) -> Result<RepeatDraft, FormError> {
        let transaction = TransactionDraft {
            date: self.start,
            memo: self.memo.trim().to_owned(),
            amount: Money::parse(&self.amount)?,
            category: self.category.trim().to_owned(),
            from_account: self.from_account.trim().to_owned(),
            to_account: self.to_account.trim().to_owned(),
            // Generated occurrences always start uncleared.
            from_cleared: false,
            to_cleared: false,
        };
        transaction.validate()?;
        let rule = self.schedule()?;
        rule.validate(self.start)?;
        Ok(RepeatDraft { transaction, rule })
    }
}

/// The Entry page's balance check: an account and the amount the user
/// expects it to hold, e.g. from a bank statement.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BalanceCheck {
    /// Account name as typed or chosen.
    pub account: String,
    /// Expected balance as typed.
    pub amount: String,
}

/// The outcome of a [`BalanceCheck`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BalanceComparison {
    /// The account checked.
    pub account: Account,
    /// Day the balance is taken at the end of.
    pub date: NaiveDate,
    /// The account's balance from its transactions.
    pub balance: Money,
    /// The amount typed.
    pub entered: Money,
    /// `entered - balance`: positive when the typed amount is higher.
    pub difference: Money,
}

impl BalanceComparison {
    /// e.g. `$66.00 more than the balance of $1,234.00 on 11/25/2026`, or
    /// `Matches the balance on 11/25/2026`.
    #[must_use]
    pub fn note(&self) -> String {
        let on = format_date(self.date);
        if self.difference == Money::ZERO {
            return format!("Matches the balance on {on}");
        }
        let (amount, word) = if self.difference.is_negative() {
            (-self.difference, "less")
        } else {
            (self.difference, "more")
        };
        format!(
            "{amount} {word} than the balance of {} on {on}",
            self.balance
        )
    }
}

impl BalanceCheck {
    /// Compares the typed amount with the account's balance at the end of
    /// `date`. `None` until a known account and a readable amount are given.
    #[must_use]
    pub fn compare(
        &self,
        accounts: &[Account],
        transactions: &[Transaction],
        date: NaiveDate,
    ) -> Option<BalanceComparison> {
        let account = find_by_name(accounts, &self.account)?;
        let entered = Money::parse(&self.amount).ok()?;
        let balance = balance_on(transactions, account.id, date);
        Some(BalanceComparison {
            account: account.clone(),
            date,
            balance,
            entered,
            difference: entered - balance,
        })
    }

    /// Rewrites the amount rounded to two decimals; unreadable text is left.
    pub fn round_amount(&mut self) {
        round_amount_text(&mut self.amount);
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
    use crate::model::fixtures::{account, date, transaction};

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
    }

    mod entry_repeat {
        use super::*;

        fn weekly() -> EntryForm {
            EntryForm {
                repeat: Some(Interval::Week),
                date: date(2026, 12, 10),
                ..filled_entry()
            }
        }

        fn repeat_draft(form: &EntryForm) -> RepeatDraft {
            match form.to_save().unwrap() {
                EntrySave::Repeat(draft) => draft,
                EntrySave::One(_) => panic!("not repeating"),
            }
        }

        #[test]
        fn new_form_saves_once_every_1() {
            let form = EntryForm::new(date(2026, 11, 24));
            assert_eq!((form.repeat, form.repeat_every.as_str()), (None, "1"));
        }

        #[test]
        fn without_repeat_saves_one() {
            assert!(matches!(filled_entry().to_save(), Ok(EntrySave::One(_))));
        }

        #[test]
        fn weekly_saves_a_repeat_with_no_end() {
            assert_eq!(
                repeat_draft(&weekly()).rule,
                Schedule {
                    every: 1,
                    interval: Interval::Week,
                    until: None
                }
            );
        }

        #[test]
        fn repeat_starts_on_the_form_date() {
            assert_eq!(repeat_draft(&weekly()).start(), date(2026, 12, 10));
        }

        #[test]
        fn repeat_carries_the_transaction() {
            assert_eq!(repeat_draft(&weekly()).transaction.to_account, "Nat Grid");
        }

        #[test]
        fn typed_end_date_is_used() {
            let form = EntryForm {
                repeat_until: "12/20/2026".into(),
                ..weekly()
            };
            assert_eq!(repeat_draft(&form).rule.until, Some(date(2026, 12, 20)));
        }

        #[test]
        fn single_repeat_date_saves_one() {
            let form = EntryForm {
                repeat_until: "12/12/2026".into(),
                ..weekly()
            };
            assert!(matches!(form.to_save(), Ok(EntrySave::One(_))));
        }

        #[test]
        fn period_must_be_a_positive_number() {
            let form = EntryForm {
                repeat_every: "0".into(),
                ..weekly()
            };
            assert_eq!(
                form.to_save(),
                Err(FormError::Schedule(ScheduleError::BadPeriod))
            );
        }

        #[test]
        fn unreadable_end_date_is_reported() {
            let form = EntryForm {
                repeat_until: "soon".into(),
                ..weekly()
            };
            assert_eq!(
                form.to_save(),
                Err(FormError::Schedule(ScheduleError::BadEndDate(
                    "soon".into()
                )))
            );
        }

        #[test]
        fn end_before_the_date_is_refused() {
            let form = EntryForm {
                repeat_until: "12/1/2026".into(),
                ..weekly()
            };
            assert!(matches!(
                form.to_save(),
                Err(FormError::Schedule(ScheduleError::EndBeforeStart { .. }))
            ));
        }

        #[test]
        fn note_without_end_counts_to_the_horizon() {
            let form = EntryForm {
                repeat: Some(Interval::Month),
                ..weekly()
            };
            assert_eq!(
                form.repeat_note(date(2026, 12, 10)),
                Some(Ok("Repeats every month from 12/10/2026, no end: saves 13 \
                         transactions through 12/10/2027 now and adds more as time passes"
                    .into()))
            );
        }

        #[test]
        fn note_with_end() {
            let form = EntryForm {
                repeat: Some(Interval::Month),
                repeat_until: "3/10/2027".into(),
                ..weekly()
            };
            assert_eq!(
                form.repeat_note(date(2026, 12, 10)),
                Some(Ok(
                    "Repeats every month from 12/10/2026 until 3/10/2027: saves 4 transactions"
                        .into()
                ))
            );
        }

        #[test]
        fn note_explains_bad_options() {
            let form = EntryForm {
                repeat_every: "x".into(),
                ..weekly()
            };
            assert_eq!(
                form.repeat_note(date(2026, 12, 10)),
                Some(Err(
                    "Repeat every must be a whole number of at least 1".into()
                ))
            );
        }

        #[test]
        fn note_explains_too_many() {
            let form = EntryForm {
                repeat: Some(Interval::Day),
                date: date(2020, 1, 1),
                ..weekly()
            };
            assert!(matches!(
                form.repeat_note(date(2026, 12, 10)),
                Some(Err(text)) if text.starts_with("The repeat would create more than")
            ));
        }

        #[test]
        fn no_note_without_repeat() {
            assert_eq!(filled_entry().repeat_note(date(2026, 12, 10)), None);
        }

        #[test]
        fn clear_turns_repeat_off() {
            let mut form = weekly();
            form.clear();
            assert_eq!(form.repeat, None);
        }
    }

    mod repeat_form {
        use super::*;
        use crate::model::fixtures::repeat;

        fn rent() -> Repeat {
            let mut rent = repeat(1, "Rent", 120_000, date(2026, 1, 10));
            rent.rule.every = 2;
            rent.rule.until = Some(date(2027, 1, 10));
            rent
        }

        #[test]
        fn from_repeat_copies_every_field() {
            assert_eq!(
                RepeatForm::from_repeat(&rent()),
                RepeatForm {
                    start: date(2026, 1, 10),
                    memo: "Rent".into(),
                    amount: "1200.00".into(),
                    category: "Other".into(),
                    from_account: "Checking".into(),
                    to_account: "Landlord".into(),
                    every: "2".into(),
                    unit: Interval::Month,
                    until: "1/10/2027".into(),
                }
            );
        }

        #[test]
        fn to_draft_round_trips() {
            let draft = RepeatForm::from_repeat(&rent()).to_draft().unwrap();
            assert_eq!(
                (draft.start(), draft.rule, draft.transaction.amount),
                (date(2026, 1, 10), rent().rule, Money::from_cents(120_000))
            );
        }

        #[test]
        fn blank_until_means_no_end() {
            let form = RepeatForm {
                until: " ".into(),
                ..RepeatForm::from_repeat(&rent())
            };
            assert_eq!(form.to_draft().unwrap().rule.until, None);
        }

        #[test]
        fn bad_period_is_reported() {
            let form = RepeatForm {
                every: "0".into(),
                ..RepeatForm::from_repeat(&rent())
            };
            assert_eq!(
                form.to_draft(),
                Err(FormError::Schedule(ScheduleError::BadPeriod))
            );
        }

        #[test]
        fn same_accounts_are_refused() {
            let form = RepeatForm {
                to_account: "checking".into(),
                ..RepeatForm::from_repeat(&rent())
            };
            assert_eq!(
                form.to_draft(),
                Err(FormError::Validation(ValidationError::SameAccount))
            );
        }

        #[test]
        fn missing_fields_in_form_order() {
            let form = RepeatForm {
                amount: String::new(),
                to_account: String::new(),
                ..RepeatForm::from_repeat(&rent())
            };
            assert_eq!(form.missing_fields(), [FormField::Amount, FormField::To]);
        }

        #[test]
        fn note_uses_the_entry_wording() {
            assert_eq!(
                RepeatForm::from_repeat(&rent()).note(date(2026, 12, 14)),
                Ok(
                    "Repeats every 2 months from 1/10/2026 until 1/10/2027: saves 7 transactions"
                        .into()
                )
            );
        }
    }

    mod balance_check {
        use super::*;

        fn checking() -> Account {
            account(1, "Empower Checking")
        }

        fn transactions() -> Vec<Transaction> {
            let grid = account(2, "Nat Grid");
            let employer = account(3, "Employer");
            vec![
                transaction(
                    1,
                    date(2026, 11, 20),
                    "Pay",
                    100_000,
                    &employer,
                    &checking(),
                ),
                transaction(2, date(2026, 11, 22), "Grid", 20_000, &checking(), &grid),
                transaction(3, date(2026, 11, 30), "Later", 5_000, &checking(), &grid),
            ]
        }

        fn compare(account_name: &str, amount: &str) -> Option<BalanceComparison> {
            let check = BalanceCheck {
                account: account_name.into(),
                amount: amount.into(),
            };
            check.compare(
                &[checking(), account(2, "Nat Grid")],
                &transactions(),
                date(2026, 11, 25),
            )
        }

        #[test]
        fn difference_is_entered_minus_balance_on_the_date() {
            let found = compare("empower checking", "850").unwrap();
            assert_eq!(
                (found.balance, found.difference),
                (Money::from_cents(80_000), Money::from_cents(5_000))
            );
        }

        #[test]
        fn none_for_an_unknown_account() {
            assert_eq!(compare("Nowhere", "1"), None);
        }

        #[test]
        fn none_for_an_unreadable_amount() {
            assert_eq!(compare("Empower Checking", "lots"), None);
        }

        #[test]
        fn note_for_a_higher_amount() {
            assert_eq!(
                compare("Empower Checking", "850").unwrap().note(),
                "$50.00 more than the balance of $800.00 on 11/25/2026"
            );
        }

        #[test]
        fn note_for_a_lower_amount() {
            assert_eq!(
                compare("Empower Checking", "799.5").unwrap().note(),
                "$0.50 less than the balance of $800.00 on 11/25/2026"
            );
        }

        #[test]
        fn note_for_a_match() {
            assert_eq!(
                compare("Empower Checking", "800").unwrap().note(),
                "Matches the balance on 11/25/2026"
            );
        }

        #[test]
        fn untracked_accounts_can_be_checked() {
            assert_eq!(
                compare("Nat Grid", "0").map(|c| c.balance),
                Some(Money::from_cents(20_000))
            );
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
                    from_cleared: false,
                    to_cleared: false,
                })
            );
        }

        #[test]
        fn edit_keeps_the_cleared_marks() {
            let mut txn = transaction(
                9,
                date(2026, 11, 24),
                "Nat Grid",
                20_082,
                &account(1, "Empower Checking"),
                &account(4, "Nat Grid"),
            );
            txn.from_cleared = true;
            let draft = EntryForm::from_transaction(&txn).to_draft().unwrap();
            assert_eq!((draft.from_cleared, draft.to_cleared), (true, false));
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
}
