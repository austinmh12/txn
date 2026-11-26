//! Importing transactions from a CSV file, shared by every interface.
//!
//! 1. [`parse_csv`] reads the file. Date, Description (or Memo) and Amount
//!    columns are required; Category, From and To are optional; any other
//!    column is ignored. Every unreadable row is reported and nothing is
//!    imported until the file is fixed.
//! 2. An [`ImportSession`] fills in accounts a row leaves blank: the default
//!    account takes the From side of negative amounts and the To side of
//!    positive ones, and the user is asked for each account still missing,
//!    or can skip one or all of them to use the row's description instead.
//! 3. [`ImportSession::plan`] turns the rows into an [`ImportBatch`] for the
//!    store, leaving out rows identical to existing transactions.

use std::fmt;

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

use crate::bulk::{DescriptionRename, RenameError, RenamePreview, same_description};
use crate::dates::{format_date, parse_date};
use crate::messages::plural;
use crate::model::{Transaction, TransactionDraft, ValidationError, names_match};
use crate::money::Money;

/// Columns a file must have, by their display names.
pub const REQUIRED_COLUMNS: [&str; 3] = ["Date", "Description", "Amount"];

/// A column the importer understands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Column {
    Date,
    Description,
    Amount,
    Category,
    From,
    To,
}

impl Column {
    /// The column a header names, ignoring case and surrounding spaces.
    fn of(header: &str) -> Option<Self> {
        Some(match header.trim().to_lowercase().as_str() {
            "date" | "transaction date" | "posted date" | "posting date" => Self::Date,
            "description" | "memo" => Self::Description,
            "amount" => Self::Amount,
            "category" => Self::Category,
            "from" | "from account" => Self::From,
            "to" | "to account" => Self::To,
            _ => return None,
        })
    }
}

/// One readable row of the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportRow {
    /// Line number in the file (the header is line 1).
    pub line: usize,
    /// Transaction date.
    pub date: NaiveDate,
    /// Description; may be empty.
    pub memo: String,
    /// Signed amount: negative is money leaving the default account,
    /// positive is money arriving in it. Never zero.
    pub amount: Money,
    /// Category name; blank saves as "Other".
    pub category: String,
    /// From account named in the file, if any.
    pub from: Option<String>,
    /// To account named in the file, if any.
    pub to: Option<String>,
}

/// A row that cannot be imported, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowError {
    /// Line number in the file.
    pub line: usize,
    /// What is wrong.
    pub message: String,
}

impl fmt::Display for RowError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Row {}: {}", self.line, self.message)
    }
}

/// Why a file cannot be imported (yet).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ImportError {
    /// The text is not valid CSV.
    #[error("the file is not valid CSV: {0}")]
    Csv(String),
    /// The file is empty or has a blank header row.
    #[error("the file is empty")]
    Empty,
    /// Required columns are missing from the header row.
    #[error(
        "the file is missing the {} {}; it needs Date, Description (or Memo) and Amount",
        .0.join(", "),
        if .0.len() == 1 { "column" } else { "columns" }
    )]
    MissingColumns(Vec<&'static str>),
    /// Some rows cannot be read; see [`ImportError::rows`].
    #[error("{} can't be imported", plural(.0.len(), "row"))]
    BadRows(Vec<RowError>),
    /// The file has a header but no transactions.
    #[error("the file has no transactions")]
    NoRows,
    /// Some accounts still need an answer before importing.
    #[error("{} still {} an account", plural(*.0, "row"), if *.0 == 1 { "needs" } else { "need" })]
    Unanswered(usize),
}

impl ImportError {
    /// The problem rows of [`ImportError::BadRows`]; empty otherwise.
    #[must_use]
    pub fn rows(&self) -> &[RowError] {
        match self {
            Self::BadRows(rows) => rows,
            _ => &[],
        }
    }
}

/// Reads a CSV export into rows.
///
/// # Errors
///
/// - [`ImportError::Csv`] if the text is not CSV.
/// - [`ImportError::Empty`] for an empty file.
/// - [`ImportError::MissingColumns`] if Date, Description/Memo or Amount is
///   missing.
/// - [`ImportError::BadRows`] listing every row with an unreadable date or
///   amount, or a zero amount.
/// - [`ImportError::NoRows`] if there is nothing to import.
pub fn parse_csv(text: &str) -> Result<Vec<ImportRow>, ImportError> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut reader = csv::ReaderBuilder::new()
        .flexible(true)
        .trim(csv::Trim::All)
        .from_reader(text.as_bytes());
    let headers = reader
        .headers()
        .map_err(|e| ImportError::Csv(e.to_string()))?
        .clone();
    if headers.iter().all(str::is_empty) {
        return Err(ImportError::Empty);
    }
    let index = |column: Column| headers.iter().position(|h| Column::of(h) == Some(column));
    let required = [Column::Date, Column::Description, Column::Amount];
    let missing: Vec<&'static str> = required
        .iter()
        .zip(REQUIRED_COLUMNS)
        .filter(|(column, _)| index(**column).is_none())
        .map(|(_, name)| name)
        .collect();
    if !missing.is_empty() {
        return Err(ImportError::MissingColumns(missing));
    }
    let columns = [
        Column::Date,
        Column::Description,
        Column::Amount,
        Column::Category,
        Column::From,
        Column::To,
    ]
    .map(index);

    let mut rows = Vec::new();
    let mut errors = Vec::new();
    for record in reader.records() {
        let record = record.map_err(|e| ImportError::Csv(e.to_string()))?;
        if record.iter().all(str::is_empty) {
            continue;
        }
        let line = record
            .position()
            .map_or(0, |p| usize::try_from(p.line()).unwrap_or(usize::MAX));
        let cell = |i: usize| columns[i].and_then(|c| record.get(c)).unwrap_or("");
        let optional = |i: usize| Some(cell(i).to_owned()).filter(|s| !s.is_empty());

        let date = parse_date(cell(0));
        let amount = parse_amount(cell(2));
        match (date, amount) {
            (Some(date), Ok(amount)) => rows.push(ImportRow {
                line,
                date,
                memo: cell(1).to_owned(),
                amount,
                category: cell(3).to_owned(),
                from: optional(4),
                to: optional(5),
            }),
            (date, amount) => {
                if date.is_none() {
                    errors.push(RowError {
                        line,
                        message: format!("\"{}\" is not a date", cell(0)),
                    });
                }
                if let Err(message) = amount {
                    errors.push(RowError { line, message });
                }
            }
        }
    }
    if !errors.is_empty() {
        return Err(ImportError::BadRows(errors));
    }
    if rows.is_empty() {
        return Err(ImportError::NoRows);
    }
    Ok(rows)
}

/// Reads an amount, accepting `(12.34)` for negative as bank exports do.
fn parse_amount(text: &str) -> Result<Money, String> {
    let (text, negate) = match text.strip_prefix('(').and_then(|t| t.strip_suffix(')')) {
        Some(inner) => (inner, true),
        None => (text, false),
    };
    let amount = Money::parse(text).map_err(|_| format!("\"{text}\" is not an amount"))?;
    if amount == Money::ZERO {
        return Err("the amount is zero".to_owned());
    }
    Ok(if negate { -amount } else { amount })
}

/// The From or To account of a row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Side {
    /// Where the money comes from.
    From,
    /// Where the money goes.
    To,
}

impl Side {
    /// `"From"` or `"To"`.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::From => "From",
            Self::To => "To",
        }
    }

    const fn index(self) -> usize {
        match self {
            Self::From => 0,
            Self::To => 1,
        }
    }
}

/// The user's answer for a missing account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    /// Use this account (created if new).
    Account(String),
    /// Skip: use the row's description as the account.
    Memo,
}

/// Where a row's account comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Filled {
    /// Named in the file.
    File(String),
    /// The default account.
    Default(String),
    /// Typed by the user.
    Typed(String),
    /// The row's description, after the user skipped the row (created
    /// untracked when new).
    Memo(String),
    /// Not known yet: the user must answer.
    Missing,
}

impl Filled {
    /// The account name, unless missing.
    #[must_use]
    pub fn name(&self) -> Option<&str> {
        match self {
            Self::File(name) | Self::Default(name) | Self::Typed(name) | Self::Memo(name) => {
                Some(name)
            }
            Self::Missing => None,
        }
    }
}

/// One import row as editable text, for changing it before importing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RowForm {
    /// Date as typed (`M/D/YYYY` or `YYYY-MM-DD`).
    pub date: String,
    /// Description.
    pub memo: String,
    /// Signed amount: negative leaves the default account.
    pub amount: String,
    /// Category; blank saves as "Other".
    pub category: String,
    /// From account; blank to be asked again.
    pub from: String,
    /// To account; blank to be asked again.
    pub to: String,
}

/// Ready-to-save transactions from a file.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportBatch {
    /// The transactions, in file order.
    pub transactions: Vec<TransactionDraft>,
    /// Account names to create untracked if they do not exist yet (payees
    /// taken from descriptions).
    #[serde(default)]
    pub untracked_accounts: Vec<String>,
}

/// An [`ImportBatch`] plus what was left out of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportPlan {
    /// What to save.
    pub batch: ImportBatch,
    /// Rows left out because an identical transaction already exists.
    pub duplicates: usize,
}

/// Parsed rows plus the user's choices for filling in missing accounts.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportSession {
    rows: Vec<ImportRow>,
    default_account: String,
    answers: Vec<[Option<Answer>; 2]>,
    skip_all: bool,
}

impl ImportSession {
    /// A session over `rows` with no default account and no answers.
    #[must_use]
    pub fn new(rows: Vec<ImportRow>) -> Self {
        let answers = vec![[None, None]; rows.len()];
        Self {
            rows,
            default_account: String::new(),
            answers,
            skip_all: false,
        }
    }

    /// The rows being imported.
    #[must_use]
    pub fn rows(&self) -> &[ImportRow] {
        &self.rows
    }

    /// The default account name; empty when none is chosen.
    #[must_use]
    pub fn default_account(&self) -> &str {
        &self.default_account
    }

    /// Chooses the default account; blank clears it.
    pub fn set_default_account(&mut self, name: &str) {
        name.trim().clone_into(&mut self.default_account);
    }

    /// Where row `index`'s `side` account comes from.
    ///
    /// # Panics
    ///
    /// If `index` is out of range.
    #[must_use]
    pub fn account(&self, index: usize, side: Side) -> Filled {
        let row = &self.rows[index];
        let named = match side {
            Side::From => &row.from,
            Side::To => &row.to,
        };
        if let Some(name) = named {
            return Filled::File(name.clone());
        }
        let default_side = if row.amount.is_negative() {
            Side::From
        } else {
            Side::To
        };
        if side == default_side && !self.default_account.is_empty() {
            return Filled::Default(self.default_account.clone());
        }
        match &self.answers[index][side.index()] {
            Some(Answer::Account(name)) => Filled::Typed(name.clone()),
            Some(Answer::Memo) => Filled::Memo(row.memo.clone()),
            None if self.skip_all => Filled::Memo(row.memo.clone()),
            None => Filled::Missing,
        }
    }

    /// The first missing account to ask about: `(row index, side)`.
    #[must_use]
    pub fn next_question(&self) -> Option<(usize, Side)> {
        self.missing().next()
    }

    /// How many accounts are still missing.
    #[must_use]
    pub fn missing_count(&self) -> usize {
        self.missing().count()
    }

    fn missing(&self) -> impl Iterator<Item = (usize, Side)> + '_ {
        (0..self.rows.len())
            .flat_map(|i| [(i, Side::From), (i, Side::To)])
            .filter(|(i, side)| self.account(*i, *side) == Filled::Missing)
    }

    /// The question for row `index`'s `side`, e.g.
    /// `Row 5 (11/3/2026 · STARBUCKS · -$5.40) has no To account`.
    ///
    /// # Panics
    ///
    /// If `index` is out of range.
    #[must_use]
    pub fn question(&self, index: usize, side: Side) -> String {
        let row = &self.rows[index];
        let memo = if row.memo.is_empty() {
            "no description"
        } else {
            &row.memo
        };
        let question = format!(
            "Row {} ({} · {} · {}) has no {} account",
            row.line,
            format_date(row.date),
            memo,
            row.amount,
            side.label()
        );
        let others = self
            .alike(index)
            .filter(|&i| i != index && self.account(i, side) == Filled::Missing)
            .count();
        if others == 0 {
            question
        } else {
            format!(
                "{question}; the answer also fills {} like it",
                plural(others, "more row")
            )
        }
    }

    /// Rows matching row `index` by [`same_description`] (so `PayPal` rows
    /// also need the same amount); includes `index` itself.
    fn alike(&self, index: usize) -> impl Iterator<Item = usize> + '_ {
        let row = &self.rows[index];
        (0..self.rows.len()).filter(move |&i| {
            let other = &self.rows[i];
            i == index || same_description(&row.memo, row.amount, &other.memo, other.amount)
        })
    }

    /// Records the user's answer for row `index`'s `side`, and for the same
    /// side of every other row with the same description that has no answer
    /// yet.
    ///
    /// # Errors
    ///
    /// [`ValidationError::Blank`] when [`Answer::Account`] names no account.
    ///
    /// # Panics
    ///
    /// If `index` is out of range.
    pub fn answer(
        &mut self,
        index: usize,
        side: Side,
        answer: Answer,
    ) -> Result<(), ValidationError> {
        let answer = match answer {
            Answer::Account(name) => {
                Answer::Account(crate::model::require_name(&name, "account")?.to_owned())
            }
            Answer::Memo => Answer::Memo,
        };
        let others: Vec<usize> = self
            .alike(index)
            .filter(|&i| i != index && self.answers[i][side.index()].is_none())
            .collect();
        for i in others {
            self.answers[i][side.index()] = Some(answer.clone());
        }
        self.answers[index][side.index()] = Some(answer);
        Ok(())
    }

    /// Skips every remaining question: missing accounts use the row's
    /// description.
    pub fn skip_all(&mut self) {
        self.skip_all = true;
    }

    /// What renaming descriptions by `rename`'s pattern would change.
    ///
    /// # Errors
    ///
    /// As [`DescriptionRename::preview_memos`].
    pub fn rename_preview(&self, rename: &DescriptionRename) -> Result<RenamePreview, RenameError> {
        rename.preview_memos(&self.memos())
    }

    /// Gives every row whose whole description matches `rename`'s pattern
    /// (ignoring case) the new description. Accounts that use the
    /// description follow it; typed answers stay. Returns how many rows
    /// changed.
    ///
    /// # Errors
    ///
    /// As [`DescriptionRename::plan_memos`]; nothing changes.
    pub fn rename_memos(&mut self, rename: &DescriptionRename) -> Result<usize, RenameError> {
        let changed = rename.plan_memos(&self.memos())?;
        let new = rename.description.trim();
        for &i in &changed {
            new.clone_into(&mut self.rows[i].memo);
        }
        Ok(changed.len())
    }

    fn memos(&self) -> Vec<&str> {
        self.rows.iter().map(|row| row.memo.as_str()).collect()
    }

    /// Row `index` as editable text: the signed amount as in the file and
    /// the accounts as currently filled in (blank when missing).
    ///
    /// # Panics
    ///
    /// If `index` is out of range.
    #[must_use]
    pub fn row_form(&self, index: usize) -> RowForm {
        let row = &self.rows[index];
        let account = |side| {
            self.account(index, side)
                .name()
                .unwrap_or_default()
                .to_owned()
        };
        RowForm {
            date: format_date(row.date),
            memo: row.memo.clone(),
            amount: row.amount.to_input_string(),
            category: row.category.clone(),
            from: account(Side::From),
            to: account(Side::To),
        }
    }

    /// Replaces row `index` with the edited `form`.
    ///
    /// An account typed differently from what was filled in is used as if
    /// the file named it; a cleared account is asked about again (or filled
    /// by the default account). When the amount changes sign, both accounts
    /// shown are kept on their sides rather than letting the default account
    /// move across.
    ///
    /// # Errors
    ///
    /// A [`RowError`] for an unreadable date, an unreadable or zero amount;
    /// the row is left unchanged.
    ///
    /// # Panics
    ///
    /// If `index` is out of range.
    pub fn edit_row(&mut self, index: usize, form: &RowForm) -> Result<(), RowError> {
        let line = self.rows[index].line;
        let error = |message: String| RowError { line, message };
        let date = parse_date(&form.date)
            .ok_or_else(|| error(format!("\"{}\" is not a date", form.date.trim())))?;
        let amount = parse_amount(form.amount.trim()).map_err(error)?;
        let flipped = amount.is_negative() != self.rows[index].amount.is_negative();
        for side in [Side::From, Side::To] {
            let typed = match side {
                Side::From => form.from.trim(),
                Side::To => form.to.trim(),
            };
            let current = self.account(index, side);
            let named = if typed.is_empty() {
                self.answers[index][side.index()] = None;
                None
            } else if flipped || current.name().is_none_or(|name| !names_match(name, typed)) {
                Some(typed.to_owned())
            } else {
                continue;
            };
            let row = &mut self.rows[index];
            match side {
                Side::From => row.from = named,
                Side::To => row.to = named,
            }
        }
        let row = &mut self.rows[index];
        row.date = date;
        form.memo.trim().clone_into(&mut row.memo);
        row.amount = amount;
        form.category.trim().clone_into(&mut row.category);
        Ok(())
    }

    /// The transactions to save, leaving out rows identical to one in
    /// `existing` (same date, description, amount, From and To).
    ///
    /// # Errors
    ///
    /// - [`ImportError::Unanswered`] while accounts are missing.
    /// - [`ImportError::BadRows`] for rows that would not save, e.g. the same
    ///   account on both sides or a blank description used as an account.
    pub fn plan(&self, existing: &[Transaction]) -> Result<ImportPlan, ImportError> {
        let unanswered = self.missing_count();
        if unanswered > 0 {
            return Err(ImportError::Unanswered(unanswered));
        }
        let mut batch = ImportBatch::default();
        let mut errors = Vec::new();
        let mut duplicates = 0;
        let mut memo_accounts: Vec<String> = Vec::new();
        let mut named_accounts: Vec<String> = Vec::new();
        for (index, row) in self.rows.iter().enumerate() {
            let [from, to] = [Side::From, Side::To].map(|side| self.account(index, side));
            for filled in [&from, &to] {
                match filled {
                    Filled::Memo(name) => memo_accounts.push(name.trim().to_owned()),
                    other => named_accounts.extend(other.name().map(str::to_owned)),
                }
            }
            let draft = TransactionDraft {
                date: row.date,
                memo: row.memo.clone(),
                amount: if row.amount.is_negative() {
                    -row.amount
                } else {
                    row.amount
                },
                category: row.category.clone(),
                from_account: from.name().unwrap_or_default().to_owned(),
                to_account: to.name().unwrap_or_default().to_owned(),
            };
            if let Err(error) = draft.validate() {
                errors.push(RowError {
                    line: row.line,
                    message: error.to_string(),
                });
                continue;
            }
            if existing.iter().any(|txn| same(txn, &draft)) {
                duplicates += 1;
                continue;
            }
            batch.transactions.push(draft);
        }
        if !errors.is_empty() {
            return Err(ImportError::BadRows(errors));
        }
        for name in memo_accounts {
            let named = named_accounts.iter().any(|n| names_match(n, &name));
            let listed = batch
                .untracked_accounts
                .iter()
                .any(|n| names_match(n, &name));
            if !name.is_empty() && !named && !listed {
                batch.untracked_accounts.push(name);
            }
        }
        Ok(ImportPlan { batch, duplicates })
    }
}

/// Whether `draft` would recreate `txn`.
fn same(txn: &Transaction, draft: &TransactionDraft) -> bool {
    txn.date == draft.date
        && txn.amount == draft.amount
        && names_match(&txn.memo, &draft.memo)
        && names_match(&txn.from.name, &draft.from_account)
        && names_match(&txn.to.name, &draft.to_account)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::fixtures::{account, date, transaction};

    fn rows(csv: &str) -> Vec<ImportRow> {
        parse_csv(csv).unwrap()
    }

    fn session(csv: &str) -> ImportSession {
        ImportSession::new(rows(csv))
    }

    /// A bank export: no From/To, an extra Balance column.
    const BANK: &str = "Date,Description,Amount,Balance\n\
        11/3/2026,STARBUCKS,-5.40,100.00\n\
        11/4/2026,PAYROLL,\"1,500.00\",1600.00\n";

    mod parse {
        use super::*;

        #[test]
        fn reads_required_columns_and_ignores_extras() {
            assert_eq!(
                rows(BANK)[0],
                ImportRow {
                    line: 2,
                    date: date(2026, 11, 3),
                    memo: "STARBUCKS".into(),
                    amount: Money::from_cents(-540),
                    category: String::new(),
                    from: None,
                    to: None,
                }
            );
        }

        #[test]
        fn headers_match_ignoring_case_and_memo_alias() {
            let read = rows("DATE, memo ,AMOUNT\n2026-11-03,Coffee,5\n");
            assert_eq!(read[0].memo, "Coffee");
        }

        #[test]
        fn reads_optional_category_from_and_to() {
            let read = rows(
                "Date,Description,Amount,Category,From,To\n\
                11/3/2026,Rent,500,Housing,Checking,Landlord\n",
            );
            assert_eq!(
                (
                    read[0].category.as_str(),
                    read[0].from.as_deref(),
                    read[0].to.as_deref()
                ),
                ("Housing", Some("Checking"), Some("Landlord"))
            );
        }

        #[test]
        fn blank_account_cells_are_none() {
            let read = rows("Date,Description,Amount,From,To\n11/3/2026,Rent,500, ,\n");
            assert_eq!((read[0].from.clone(), read[0].to.clone()), (None, None));
        }

        #[test]
        fn parenthesised_amount_is_negative() {
            assert_eq!(
                rows("Date,Description,Amount\n11/3/2026,Fee,(12.34)\n")[0].amount,
                Money::from_cents(-1_234)
            );
        }

        #[test]
        fn skips_blank_lines() {
            assert_eq!(
                rows("Date,Description,Amount\n\n11/3/2026,A,1\n,,\n").len(),
                1
            );
        }

        #[test]
        fn ignores_byte_order_mark() {
            assert_eq!(
                rows("\u{feff}Date,Description,Amount\n11/3/2026,A,1\n").len(),
                1
            );
        }

        #[test]
        fn missing_columns_are_named() {
            assert_eq!(
                parse_csv("Date,Amount\n11/3/2026,1\n"),
                Err(ImportError::MissingColumns(vec!["Description"]))
            );
        }

        #[test]
        fn missing_columns_message_lists_them() {
            let error = parse_csv("Posted,Payee\n").unwrap_err();
            assert_eq!(
                error.to_string(),
                "the file is missing the Date, Description, Amount columns; \
                 it needs Date, Description (or Memo) and Amount"
            );
        }

        #[test]
        fn every_bad_row_is_reported() {
            let error = parse_csv(
                "Date,Description,Amount\n\
                13/45/2026,A,1\n11/3/2026,B,abc\n11/4/2026,C,0\n",
            )
            .unwrap_err();
            let messages: Vec<String> = error.rows().iter().map(ToString::to_string).collect();
            assert_eq!(
                messages,
                [
                    "Row 2: \"13/45/2026\" is not a date",
                    "Row 3: \"abc\" is not an amount",
                    "Row 4: the amount is zero"
                ]
            );
        }

        #[test]
        fn bad_rows_message_counts_them() {
            let error = parse_csv("Date,Description,Amount\nx,A,1\n").unwrap_err();
            assert_eq!(error.to_string(), "1 row can't be imported");
        }

        #[test]
        fn header_only_has_no_rows() {
            assert_eq!(
                parse_csv("Date,Description,Amount\n"),
                Err(ImportError::NoRows)
            );
        }

        #[test]
        fn empty_file_is_empty() {
            assert_eq!(parse_csv(""), Err(ImportError::Empty));
        }
    }

    mod matching_descriptions {
        use super::*;

        /// Three grid bills (one in other case and spacing), a coffee, and two
        /// rows without a description.
        const BILLS: &str = "Date,Description,Amount\n\
            11/3/2026,NGRID36 BILL PAYMENT - NGRID36WEB,-120.00\n\
            11/4/2026,Coffee,-5.00\n\
            12/3/2026, ngrid36 bill payment - ngrid36web ,-130.00\n\
            1/3/2027,NGRID36 BILL PAYMENT - NGRID36WEB,-125.00\n\
            1/4/2027,,-1.00\n\
            1/5/2027,,-2.00\n";

        fn bills() -> ImportSession {
            let mut s = session(BILLS);
            s.set_default_account("Checking");
            s
        }

        #[test]
        fn typed_answer_fills_every_row_with_the_same_description() {
            let mut s = bills();
            s.answer(0, Side::To, Answer::Account("National Grid".into()))
                .unwrap();
            let filled = [2, 3].map(|i| s.account(i, Side::To));
            assert_eq!(
                filled,
                [
                    Filled::Typed("National Grid".into()),
                    Filled::Typed("National Grid".into())
                ]
            );
        }

        #[test]
        fn other_descriptions_are_still_asked_about() {
            let mut s = bills();
            s.answer(0, Side::To, Answer::Account("National Grid".into()))
                .unwrap();
            assert_eq!(s.next_question(), Some((1, Side::To)));
        }

        #[test]
        fn skip_fills_every_row_with_the_same_description() {
            let mut s = bills();
            s.answer(0, Side::To, Answer::Memo).unwrap();
            assert_eq!(
                s.account(3, Side::To),
                Filled::Memo("NGRID36 BILL PAYMENT - NGRID36WEB".into())
            );
        }

        #[test]
        fn only_the_answered_side_is_filled() {
            let mut s = session(BILLS);
            s.answer(0, Side::To, Answer::Account("National Grid".into()))
                .unwrap();
            assert_eq!(s.account(2, Side::From), Filled::Missing);
        }

        #[test]
        fn answering_the_other_side_fills_it_too() {
            let mut s = session(BILLS);
            s.answer(0, Side::From, Answer::Account("Checking".into()))
                .unwrap();
            s.answer(0, Side::To, Answer::Account("National Grid".into()))
                .unwrap();
            let both = [Side::From, Side::To].map(|side| s.account(3, side));
            assert_eq!(
                both,
                [
                    Filled::Typed("Checking".into()),
                    Filled::Typed("National Grid".into())
                ]
            );
        }

        #[test]
        fn earlier_answers_for_matching_rows_are_kept() {
            let mut s = bills();
            s.answer(3, Side::To, Answer::Account("Grid (old)".into()))
                .unwrap();
            s.answer(0, Side::To, Answer::Account("National Grid".into()))
                .unwrap();
            assert_eq!(s.account(3, Side::To), Filled::Typed("Grid (old)".into()));
        }

        #[test]
        fn blank_descriptions_are_not_matched() {
            let mut s = bills();
            s.answer(4, Side::To, Answer::Account("Cash".into()))
                .unwrap();
            assert_eq!(s.account(5, Side::To), Filled::Missing);
        }

        #[test]
        fn question_says_how_many_other_rows_it_fills() {
            assert_eq!(
                bills().question(0, Side::To),
                "Row 2 (11/3/2026 · NGRID36 BILL PAYMENT - NGRID36WEB · -$120.00) \
                 has no To account; the answer also fills 2 more rows like it"
            );
        }

        /// `PayPal` debits only differ by amount.
        const PAYPAL: &str = "Date,Description,Amount\n\
            11/3/2026,PAYPAL *INST XFER,-15.99\n\
            11/9/2026,PAYPAL *INST XFER,-42.10\n\
            12/3/2026,paypal *inst xfer,-15.99\n\
            12/5/2026,Transfer to PayPal,-20.00\n\
            12/6/2026,Transfer to PayPal,-35.00\n";

        fn paypal() -> ImportSession {
            let mut s = session(PAYPAL);
            s.set_default_account("Checking");
            s.answer(0, Side::To, Answer::Account("Spotify".into()))
                .unwrap();
            s
        }

        #[test]
        fn paypal_answer_fills_rows_with_the_same_amount() {
            assert_eq!(
                paypal().account(2, Side::To),
                Filled::Typed("Spotify".into())
            );
        }

        #[test]
        fn paypal_answer_skips_rows_with_another_amount() {
            assert_eq!(paypal().account(1, Side::To), Filled::Missing);
        }

        #[test]
        fn transfers_to_paypal_also_need_the_same_amount() {
            let mut s = paypal();
            s.answer(3, Side::To, Answer::Account("Gift".into()))
                .unwrap();
            assert_eq!(s.account(4, Side::To), Filled::Missing);
        }

        #[test]
        fn paypal_question_counts_only_same_amount_rows() {
            let mut s = session(PAYPAL);
            s.set_default_account("Checking");
            assert_eq!(
                s.question(0, Side::To),
                "Row 2 (11/3/2026 · PAYPAL *INST XFER · -$15.99) has no To account; \
                 the answer also fills 1 more row like it"
            );
        }

        #[test]
        fn question_for_a_single_row_has_no_note() {
            assert_eq!(
                bills().question(1, Side::To),
                "Row 3 (11/4/2026 · Coffee · -$5.00) has no To account"
            );
        }
    }

    mod accounts {
        use super::*;

        #[test]
        fn without_default_both_sides_are_missing() {
            assert_eq!(session(BANK).missing_count(), 4);
        }

        #[test]
        fn default_fills_from_of_negative_amount() {
            let mut s = session(BANK);
            s.set_default_account(" Checking ");
            assert_eq!(s.account(0, Side::From), Filled::Default("Checking".into()));
        }

        #[test]
        fn default_fills_to_of_positive_amount() {
            let mut s = session(BANK);
            s.set_default_account("Checking");
            assert_eq!(s.account(1, Side::To), Filled::Default("Checking".into()));
        }

        #[test]
        fn default_leaves_other_side_missing() {
            let mut s = session(BANK);
            s.set_default_account("Checking");
            assert_eq!(s.account(0, Side::To), Filled::Missing);
        }

        #[test]
        fn file_account_wins_over_default() {
            let mut s = session("Date,Description,Amount,From\n11/3/2026,A,-1,Card\n");
            s.set_default_account("Checking");
            assert_eq!(s.account(0, Side::From), Filled::File("Card".into()));
        }

        #[test]
        fn next_question_is_first_missing_account() {
            let mut s = session(BANK);
            s.set_default_account("Checking");
            assert_eq!(s.next_question(), Some((0, Side::To)));
        }

        #[test]
        fn question_describes_the_row() {
            assert_eq!(
                session(BANK).question(0, Side::To),
                "Row 2 (11/3/2026 · STARBUCKS · -$5.40) has no To account"
            );
        }

        #[test]
        fn typed_answer_fills_the_account() {
            let mut s = session(BANK);
            s.answer(0, Side::To, Answer::Account(" Starbucks ".into()))
                .unwrap();
            assert_eq!(s.account(0, Side::To), Filled::Typed("Starbucks".into()));
        }

        #[test]
        fn blank_answer_is_rejected() {
            let mut s = session(BANK);
            assert_eq!(
                s.answer(0, Side::To, Answer::Account("  ".into())),
                Err(ValidationError::Blank("account".into()))
            );
        }

        #[test]
        fn skip_uses_the_description() {
            let mut s = session(BANK);
            s.answer(0, Side::To, Answer::Memo).unwrap();
            assert_eq!(s.account(0, Side::To), Filled::Memo("STARBUCKS".into()));
        }

        #[test]
        fn skip_all_fills_every_missing_account() {
            let mut s = session(BANK);
            s.set_default_account("Checking");
            s.skip_all();
            assert_eq!(
                (s.missing_count(), s.account(1, Side::From)),
                (0, Filled::Memo("PAYROLL".into()))
            );
        }

        #[test]
        fn skip_all_keeps_earlier_typed_answers() {
            let mut s = session(BANK);
            s.answer(0, Side::To, Answer::Account("Coffee".into()))
                .unwrap();
            s.skip_all();
            assert_eq!(s.account(0, Side::To), Filled::Typed("Coffee".into()));
        }
    }

    mod rename_memos {
        use super::*;

        const AMAZON: &str = "Date,Description,Amount
            11/3/2026,AMAZON MKTP US*2K4,-5
            11/4/2026,Amazon.com,-6
            11/5/2026,Paid Amazon,-7
            11/6/2026,Amazon,-8
";

        fn rename(pattern: &str, description: &str) -> DescriptionRename {
            DescriptionRename {
                pattern: pattern.into(),
                description: description.into(),
            }
        }

        #[test]
        fn renames_rows_whose_whole_description_matches() {
            let mut s = session(AMAZON);
            let changed = s.rename_memos(&rename("amazon.*", "Amazon")).unwrap();
            let memos: Vec<&str> = s.rows().iter().map(|r| r.memo.as_str()).collect();
            assert_eq!(
                (changed, memos),
                (2, vec!["Amazon", "Amazon", "Paid Amazon", "Amazon"])
            );
        }

        #[test]
        fn preview_counts_rows() {
            let s = session(AMAZON);
            assert_eq!(
                s.rename_preview(&rename("amazon.*", "Amazon"))
                    .unwrap()
                    .note_for("row"),
                "Matches 3 rows: \"AMAZON MKTP US*2K4\", \"Amazon.com\", \"Amazon\""
            );
        }

        #[test]
        fn skipped_accounts_follow_the_new_description() {
            let mut s = session(AMAZON);
            s.set_default_account("Checking");
            s.answer(0, Side::To, Answer::Memo).unwrap();
            s.rename_memos(&rename("amazon mktp.*", "Amazon")).unwrap();
            assert_eq!(s.account(0, Side::To), Filled::Memo("Amazon".into()));
        }

        #[test]
        fn no_match_changes_nothing() {
            let mut s = session(AMAZON);
            assert_eq!(
                s.rename_memos(&rename("netflix", "x")),
                Err(RenameError::NoMatches)
            );
        }

        #[test]
        fn message_counts_rows() {
            assert_eq!(
                crate::bulk::rows_renamed(1, "Amazon"),
                "Changed the description of 1 row to \"Amazon\""
            );
        }
    }

    mod edit_row {
        use super::*;

        fn with_default() -> ImportSession {
            let mut s = session(BANK);
            s.set_default_account("Checking");
            s
        }

        #[test]
        fn form_shows_the_row_as_filled_in() {
            assert_eq!(
                with_default().row_form(0),
                RowForm {
                    date: "11/3/2026".into(),
                    memo: "STARBUCKS".into(),
                    amount: "-5.40".into(),
                    category: String::new(),
                    from: "Checking".into(),
                    to: String::new(),
                }
            );
        }

        #[test]
        fn edits_date_description_amount_and_category() {
            let mut s = with_default();
            let form = RowForm {
                date: "2026-11-05".into(),
                memo: " Starbucks Coffee ".into(),
                amount: "-6.25".into(),
                category: "Coffee".into(),
                ..s.row_form(0)
            };
            s.edit_row(0, &form).unwrap();
            let row = &s.rows()[0];
            assert_eq!(
                (
                    row.date,
                    row.memo.as_str(),
                    row.amount,
                    row.category.as_str()
                ),
                (
                    date(2026, 11, 5),
                    "Starbucks Coffee",
                    Money::from_cents(-625),
                    "Coffee"
                )
            );
        }

        #[test]
        fn typed_account_fills_a_missing_one() {
            let mut s = with_default();
            let form = RowForm {
                to: "Starbucks".into(),
                ..s.row_form(0)
            };
            s.edit_row(0, &form).unwrap();
            assert_eq!(s.account(0, Side::To), Filled::File("Starbucks".into()));
        }

        #[test]
        fn typed_account_replaces_the_default() {
            let mut s = with_default();
            let form = RowForm {
                from: "Card".into(),
                ..s.row_form(0)
            };
            s.edit_row(0, &form).unwrap();
            assert_eq!(s.account(0, Side::From), Filled::File("Card".into()));
        }

        #[test]
        fn unchanged_default_stays_the_default() {
            let mut s = with_default();
            let form = s.row_form(0);
            s.edit_row(0, &form).unwrap();
            assert_eq!(s.account(0, Side::From), Filled::Default("Checking".into()));
        }

        #[test]
        fn unchanged_skipped_account_stays_a_description_account() {
            let mut s = with_default();
            s.answer(0, Side::To, Answer::Memo).unwrap();
            let form = s.row_form(0);
            s.edit_row(0, &form).unwrap();
            assert_eq!(s.account(0, Side::To), Filled::Memo("STARBUCKS".into()));
        }

        #[test]
        fn cleared_account_is_asked_about_again() {
            let mut s = with_default();
            s.answer(0, Side::To, Answer::Account("Cafe".into()))
                .unwrap();
            let form = RowForm {
                to: " ".into(),
                ..s.row_form(0)
            };
            s.edit_row(0, &form).unwrap();
            assert_eq!(s.account(0, Side::To), Filled::Missing);
        }

        #[test]
        fn flipping_the_sign_keeps_accounts_on_their_sides() {
            let mut s = with_default();
            let form = RowForm {
                amount: "5.40".into(),
                to: "Cafe".into(),
                ..s.row_form(0)
            };
            s.edit_row(0, &form).unwrap();
            let both = [Side::From, Side::To].map(|side| s.account(0, side));
            assert_eq!(
                both,
                [Filled::File("Checking".into()), Filled::File("Cafe".into())]
            );
        }

        #[test]
        fn bad_date_is_refused_and_row_kept() {
            let mut s = with_default();
            let form = RowForm {
                date: "soon".into(),
                memo: "Changed".into(),
                ..s.row_form(0)
            };
            assert_eq!(
                (s.edit_row(0, &form), s.rows()[0].memo.as_str()),
                (
                    Err(RowError {
                        line: 2,
                        message: "\"soon\" is not a date".into()
                    }),
                    "STARBUCKS"
                )
            );
        }

        #[test]
        fn zero_amount_is_refused() {
            let mut s = with_default();
            let form = RowForm {
                amount: "0".into(),
                ..s.row_form(0)
            };
            assert_eq!(
                s.edit_row(0, &form).map_err(|e| e.message),
                Err("the amount is zero".into())
            );
        }
    }

    mod plan {
        use super::*;

        fn answered() -> ImportSession {
            let mut s = session(BANK);
            s.set_default_account("Checking");
            s.skip_all();
            s
        }

        #[test]
        fn is_refused_while_accounts_are_missing() {
            assert_eq!(session(BANK).plan(&[]), Err(ImportError::Unanswered(4)));
        }

        #[test]
        fn unanswered_message_counts_rows() {
            assert_eq!(
                ImportError::Unanswered(1).to_string(),
                "1 row still needs an account"
            );
        }

        #[test]
        fn negative_row_moves_money_out_of_default() {
            let plan = answered().plan(&[]).unwrap();
            let first = &plan.batch.transactions[0];
            assert_eq!(
                (
                    first.from_account.as_str(),
                    first.to_account.as_str(),
                    first.amount
                ),
                ("Checking", "STARBUCKS", Money::from_cents(540))
            );
        }

        #[test]
        fn positive_row_moves_money_into_default() {
            let plan = answered().plan(&[]).unwrap();
            let second = &plan.batch.transactions[1];
            assert_eq!(
                (second.from_account.as_str(), second.to_account.as_str()),
                ("PAYROLL", "Checking")
            );
        }

        #[test]
        fn description_accounts_are_created_untracked() {
            let plan = answered().plan(&[]).unwrap();
            assert_eq!(plan.batch.untracked_accounts, ["STARBUCKS", "PAYROLL"]);
        }

        #[test]
        fn typed_and_file_accounts_are_not_untracked() {
            let mut s = session("Date,Description,Amount,To\n11/3/2026,Rent,-500,Landlord\n");
            s.set_default_account("Checking");
            assert_eq!(
                s.plan(&[]).unwrap().batch.untracked_accounts,
                Vec::<String>::new()
            );
        }

        #[test]
        fn description_naming_a_typed_account_stays_tracked() {
            let mut s = session(
                "Date,Description,Amount\n\
                11/3/2026,Savings,-5\n11/4/2026,Other,-6\n",
            );
            s.set_default_account("Checking");
            s.answer(0, Side::To, Answer::Memo).unwrap();
            s.answer(1, Side::To, Answer::Account("savings".into()))
                .unwrap();
            assert_eq!(
                s.plan(&[]).unwrap().batch.untracked_accounts,
                Vec::<String>::new()
            );
        }

        #[test]
        fn untracked_names_are_listed_once() {
            let mut s = session("Date,Description,Amount\n11/3/2026,Cafe,-5\n11/4/2026,CAFE,-6\n");
            s.set_default_account("Checking");
            s.skip_all();
            assert_eq!(s.plan(&[]).unwrap().batch.untracked_accounts, ["Cafe"]);
        }

        #[test]
        fn same_account_on_both_sides_blocks_the_import() {
            let mut s = session("Date,Description,Amount,To\n11/3/2026,Move,-5,checking\n");
            s.set_default_account("Checking");
            assert_eq!(
                s.plan(&[]),
                Err(ImportError::BadRows(vec![RowError {
                    line: 2,
                    message: "from and to must be different accounts".into()
                }]))
            );
        }

        #[test]
        fn skipping_a_row_without_description_blocks_the_import() {
            let mut s = session("Date,Description,Amount\n11/3/2026,,-5\n");
            s.set_default_account("Checking");
            s.skip_all();
            assert!(matches!(s.plan(&[]), Err(ImportError::BadRows(_))));
        }

        #[test]
        fn existing_identical_transaction_is_skipped() {
            let existing = transaction(
                1,
                date(2026, 11, 3),
                "starbucks",
                540,
                &account(1, "Checking"),
                &account(2, "Starbucks"),
            );
            let plan = answered().plan(&[existing]).unwrap();
            assert_eq!((plan.batch.transactions.len(), plan.duplicates), (1, 1));
        }

        #[test]
        fn same_day_and_amount_with_other_description_is_not_a_duplicate() {
            let existing = transaction(
                1,
                date(2026, 11, 3),
                "Coffee",
                540,
                &account(1, "Checking"),
                &account(2, "Starbucks"),
            );
            assert_eq!(answered().plan(&[existing]).unwrap().duplicates, 0);
        }

        #[test]
        fn batch_round_trips_through_json() {
            let batch = answered().plan(&[]).unwrap().batch;
            let json = serde_json::to_string(&batch).unwrap();
            assert_eq!(serde_json::from_str::<ImportBatch>(&json).unwrap(), batch);
        }
    }
}
