//! Importing transactions from a CSV file, shared by every interface.
//!
//! 1. [`read_csv`] reads the file into a [`CsvTable`] using the user's
//!    [`CsvOptions`]: whether the first record is a header, and how many
//!    records after it to skip (bank preambles). Blank rows are dropped, and
//!    every record keeps its real line number in the file.
//! 2. The user maps file columns to [`Field`]s with a [`ColumnMap`], shown
//!    with [`CsvTable::column_names`] and [`CsvTable::preview`]. With a
//!    header, [`CsvTable::detect_columns`] pre-fills it from the header names.
//!    Date, Description and Amount are required; Category, From and To are
//!    optional; other columns are ignored.
//! 3. [`CsvTable::session`] turns the records into an [`ImportSession`].
//!    Readable records become [`ImportRow`]s; unreadable ones become
//!    [`BadRow`]s holding the text as typed, which the user can fix
//!    ([`ImportSession::fix_bad_row`]) or remove
//!    ([`ImportSession::remove_bad_row`]).
//! 4. The session fills in accounts a row leaves blank: the default
//!    account takes the From side of negative amounts and the To side of
//!    positive ones, and the user is asked for each account still missing,
//!    or can skip one or all of them to use the row's description instead.
//!    Before asking, a side the file and the default account leave blank is
//!    filled from the user's existing transactions: the newest one with the
//!    same description (see [`ImportSession::set_history`]); a blank category
//!    is filled the same way. Filled values are marked [`Filled::History`] or
//!    [`FilledCategory::History`] and can still be edited or answered over.
//! 5. [`ImportSession::plan`] turns the rows into an [`ImportBatch`] for the
//!    store, leaving out rows identical to existing transactions. It is
//!    refused while bad rows or missing accounts remain.
//!
//! An unfinished import can be kept as an [`ImportDraft`] (JSON, for
//! restoring after a restart) or written out with [`ImportSession::to_csv`].
//!
//! [`parse_csv`] is the older one-step reader: default options, detected
//! columns, and an error if any row is unreadable.

use std::collections::HashMap;
use std::fmt;

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

use crate::bulk::{AmountRule, DescriptionRename, RenameError, RenamePreview, description_key};
use crate::dates::{format_date, parse_date};
use crate::messages::plural;
use crate::model::{
    OTHER_CATEGORY, START_CATEGORY, Transaction, TransactionDraft, TransactionId, ValidationError,
    names_match,
};
use crate::money::Money;

mod transfers;

pub use transfers::{
    TRANSFER_MATCH_DAYS, TransferChoice, TransferHalf, TransferKey, TransferLeg, TransferOffer,
};

/// Columns a file must have, by their display names.
pub const REQUIRED_COLUMNS: [&str; 3] = ["Date", "Description", "Amount"];

/// A part of an import row that a file column can fill.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Field {
    /// Transaction date (required).
    Date,
    /// Description, also called Memo (required).
    Description,
    /// Signed amount (required).
    Amount,
    /// Category name.
    Category,
    /// From account.
    From,
    /// To account.
    To,
}

impl Field {
    /// Every field, in display (and export) order.
    pub const ALL: [Self; 6] = [
        Self::Date,
        Self::Description,
        Self::Amount,
        Self::Category,
        Self::From,
        Self::To,
    ];

    /// Display name, e.g. `"Description"`.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Date => "Date",
            Self::Description => "Description",
            Self::Amount => "Amount",
            Self::Category => "Category",
            Self::From => "From",
            Self::To => "To",
        }
    }

    /// Whether a file must map a column to this field.
    #[must_use]
    pub const fn is_required(self) -> bool {
        matches!(self, Self::Date | Self::Description | Self::Amount)
    }

    /// The field a header names, ignoring case and surrounding spaces, e.g.
    /// `"Posted Date"` is [`Field::Date`] and `"Memo"` is
    /// [`Field::Description`].
    #[must_use]
    pub fn from_header(header: &str) -> Option<Self> {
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

/// How to read a CSV file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CsvOptions {
    /// The first record is a header naming the columns.
    pub has_header: bool,
    /// How many non-blank records after the header (or from the start,
    /// without one) to skip before the data.
    pub skip_rows: usize,
}

impl Default for CsvOptions {
    fn default() -> Self {
        Self {
            has_header: true,
            skip_rows: 0,
        }
    }
}

/// Which file column (0-based) fills each [`Field`]. A column fills at most
/// one field.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ColumnMap {
    date: Option<usize>,
    description: Option<usize>,
    amount: Option<usize>,
    category: Option<usize>,
    from: Option<usize>,
    to: Option<usize>,
}

impl ColumnMap {
    /// The column filling `field`, if any.
    #[must_use]
    pub const fn get(&self, field: Field) -> Option<usize> {
        match field {
            Field::Date => self.date,
            Field::Description => self.description,
            Field::Amount => self.amount,
            Field::Category => self.category,
            Field::From => self.from,
            Field::To => self.to,
        }
    }

    /// Makes `column` fill `field` (`None` unmaps it). Any other field that
    /// used `column` is cleared.
    pub fn set(&mut self, field: Field, column: Option<usize>) {
        if let Some(column) = column
            && let Some(other) = self.field_of(column)
        {
            *self.slot(other) = None;
        }
        *self.slot(field) = column;
    }

    const fn slot(&mut self, field: Field) -> &mut Option<usize> {
        match field {
            Field::Date => &mut self.date,
            Field::Description => &mut self.description,
            Field::Amount => &mut self.amount,
            Field::Category => &mut self.category,
            Field::From => &mut self.from,
            Field::To => &mut self.to,
        }
    }

    /// The field `column` fills, if any.
    #[must_use]
    pub fn field_of(&self, column: usize) -> Option<Field> {
        Field::ALL
            .into_iter()
            .find(|&field| self.get(field) == Some(column))
    }

    /// Labels of the required fields with no column, in [`Field::ALL`]
    /// order; empty when the map is ready for [`CsvTable::session`].
    #[must_use]
    pub fn missing_required(&self) -> Vec<&'static str> {
        Field::ALL
            .into_iter()
            .filter(|&field| field.is_required() && self.get(field).is_none())
            .map(Field::label)
            .collect()
    }
}

/// One non-blank record of a CSV file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CsvRecord {
    /// Line number in the file where the record starts (the first line is 1).
    pub line: usize,
    /// The cells, trimmed. Records may be shorter or longer than others.
    pub cells: Vec<String>,
}

impl CsvRecord {
    /// Cell `column`, or `""` past the end of the record.
    #[must_use]
    pub fn cell(&self, column: usize) -> &str {
        self.cells.get(column).map_or("", String::as_str)
    }
}

/// A CSV file read with [`read_csv`], before columns are mapped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CsvTable {
    header: Option<CsvRecord>,
    records: Vec<CsvRecord>,
}

/// Reads CSV `text` with `options`: strips a byte order mark, trims cells,
/// allows records of different lengths, drops blank rows, takes the header
/// (if any), then skips [`CsvOptions::skip_rows`] records.
///
/// # Errors
///
/// - [`ImportError::Csv`] if the text is not CSV.
/// - [`ImportError::Empty`] for a file with no records, or a blank header.
pub fn read_csv(text: &str, options: &CsvOptions) -> Result<CsvTable, ImportError> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut reader = csv::ReaderBuilder::new()
        .has_headers(false)
        .flexible(true)
        .trim(csv::Trim::All)
        .from_reader(text.as_bytes());
    let mut records = Vec::new();
    for (index, record) in reader.records().enumerate() {
        let record = record.map_err(|e| ImportError::Csv(e.to_string()))?;
        let blank = record.iter().all(str::is_empty);
        // A blank header row means the file is empty, as before; blank data
        // rows are simply dropped.
        if blank && !(options.has_header && index == 0) {
            continue;
        }
        records.push(CsvRecord {
            line: record
                .position()
                .map_or(0, |p| usize::try_from(p.line()).unwrap_or(usize::MAX)),
            cells: record.iter().map(str::to_owned).collect(),
        });
    }
    let mut records = records.into_iter();
    let header = match records.next() {
        None => return Err(ImportError::Empty),
        Some(header) if header.cells.iter().all(String::is_empty) => {
            return Err(ImportError::Empty);
        }
        Some(header) if options.has_header => Some(header),
        // Without a header the first record is data: put it back.
        Some(first) => {
            let records = std::iter::once(first)
                .chain(records)
                .skip(options.skip_rows)
                .collect();
            return Ok(CsvTable {
                header: None,
                records,
            });
        }
    };
    let records = records.skip(options.skip_rows).collect();
    Ok(CsvTable { header, records })
}

impl CsvTable {
    /// The header cells, if the file has a header.
    #[must_use]
    pub fn header(&self) -> Option<&[String]> {
        self.header.as_ref().map(|h| h.cells.as_slice())
    }

    /// The data records (after the header and skipped records).
    #[must_use]
    pub fn records(&self) -> &[CsvRecord] {
        &self.records
    }

    /// The first `count` data records, for showing beside the mapping.
    #[must_use]
    pub fn preview(&self, count: usize) -> &[CsvRecord] {
        &self.records[..count.min(self.records.len())]
    }

    /// How many columns the widest record (or the header) has.
    #[must_use]
    pub fn column_count(&self) -> usize {
        self.header
            .iter()
            .chain(&self.records)
            .map(|r| r.cells.len())
            .max()
            .unwrap_or(0)
    }

    /// A name for every column: the header's, or `"Column 3"` for a column
    /// without one.
    #[must_use]
    pub fn column_names(&self) -> Vec<String> {
        (0..self.column_count())
            .map(|i| {
                let named = self.header.as_ref().map_or("", |h| h.cell(i));
                if named.is_empty() {
                    format!("Column {}", i + 1)
                } else {
                    named.to_owned()
                }
            })
            .collect()
    }

    /// The mapping the header names suggest ([`Field::from_header`]; the
    /// first matching column wins). Empty without a header.
    #[must_use]
    pub fn detect_columns(&self) -> ColumnMap {
        let mut map = ColumnMap::default();
        for (column, name) in self.header().unwrap_or_default().iter().enumerate() {
            if let Some(field) = Field::from_header(name)
                && map.get(field).is_none()
            {
                map.set(field, Some(column));
            }
        }
        map
    }

    /// Reads every record through `columns` into a session. Unreadable
    /// records become [`BadRow`]s instead of failing.
    ///
    /// # Errors
    ///
    /// - [`ImportError::MissingColumns`] if a required field has no column.
    /// - [`ImportError::NoRows`] if there are no records at all.
    pub fn session(&self, columns: &ColumnMap) -> Result<ImportSession, ImportError> {
        let missing = columns.missing_required();
        if !missing.is_empty() {
            return Err(ImportError::MissingColumns(missing));
        }
        let mut rows = Vec::new();
        let mut bad_rows = Vec::new();
        for record in &self.records {
            let text = |field| columns.get(field).map_or("", |c| record.cell(c)).to_owned();
            let form = RowForm {
                date: text(Field::Date),
                memo: text(Field::Description),
                amount: text(Field::Amount),
                category: text(Field::Category),
                from: text(Field::From),
                to: text(Field::To),
            };
            match read_row(record.line, &form) {
                Ok(row) => rows.push(row),
                Err(problems) => bad_rows.push(BadRow {
                    line: record.line,
                    form,
                    problems,
                }),
            }
        }
        if rows.is_empty() && bad_rows.is_empty() {
            return Err(ImportError::NoRows);
        }
        let mut session = ImportSession::new(rows);
        session.bad_rows = bad_rows;
        Ok(session)
    }
}

/// One readable row of the file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportRow {
    /// Line number in the file (with a header, the header is line 1).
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

/// What is wrong with one field of a [`BadRow`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RowProblem {
    /// The field to highlight ([`Field::Date`] or [`Field::Amount`]).
    pub field: Field,
    /// What is wrong, e.g. `"abc" is not an amount`.
    pub message: String,
}

/// A record that could not be read, kept as typed so the user can fix it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BadRow {
    /// Line number in the file.
    pub line: usize,
    /// The cells as typed (in the file, or by the user's last fix).
    pub form: RowForm,
    /// Why it cannot be read; never empty.
    pub problems: Vec<RowProblem>,
}

impl BadRow {
    /// Whether `field` has a problem, for highlighting it.
    #[must_use]
    pub fn has_problem(&self, field: Field) -> bool {
        self.problems.iter().any(|p| p.field == field)
    }

    /// One [`RowError`] per problem, as [`ImportError::BadRows`] lists them.
    #[must_use]
    pub fn errors(&self) -> Vec<RowError> {
        distinct_messages(&self.problems)
            .into_iter()
            .map(|message| RowError {
                line: self.line,
                message: message.to_owned(),
            })
            .collect()
    }
}

impl fmt::Display for BadRow {
    /// `Row 3: "soon" is not a date; "abc" is not an amount`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Row {}: ", self.line)?;
        f.write_str(&distinct_messages(&self.problems).join("; "))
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
    /// Required columns are missing from the header row (or the mapping).
    #[error(
        "the file is missing the {} {}; it needs Date, Description (or Memo) and Amount",
        .0.join(", "),
        if .0.len() == 1 { "column" } else { "columns" }
    )]
    MissingColumns(Vec<&'static str>),
    /// Some rows cannot be read; see [`ImportError::rows`].
    #[error("{} can't be imported", plural(distinct_lines(.0), "row"))]
    BadRows(Vec<RowError>),
    /// The file has a header but no transactions.
    #[error("the file has no transactions")]
    NoRows,
    /// Some accounts still need an answer before importing.
    #[error("{} still {} an account", plural(*.0, "row"), if *.0 == 1 { "needs" } else { "need" })]
    Unanswered(usize),
}

/// How many different rows `errors` are about (one row can have several
/// problems, e.g. both its date and amount).
fn distinct_lines(errors: &[RowError]) -> usize {
    errors
        .iter()
        .map(|e| e.line)
        .collect::<std::collections::BTreeSet<_>>()
        .len()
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

/// Reads a CSV export into rows in one step: [`read_csv`] with default
/// options (header on, nothing skipped), [`CsvTable::detect_columns`], then
/// [`CsvTable::session`], refusing the file if any row is unreadable.
/// Interfaces that let the user fix bad rows use those steps directly.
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
    let table = read_csv(text, &CsvOptions::default())?;
    let session = table.session(&table.detect_columns())?;
    if !session.bad_rows.is_empty() {
        return Err(ImportError::BadRows(session.bad_row_errors()));
    }
    Ok(session.rows)
}

/// Reads `form` as the row on `line`, or says which fields are wrong.
fn read_row(line: usize, form: &RowForm) -> Result<ImportRow, Vec<RowProblem>> {
    let date = parse_date(&form.date);
    let amount = parse_amount(form.amount.trim());
    let clash = same_accounts_problems(&form.from, &form.to);
    match (date, amount) {
        (Some(date), Ok(amount)) if clash.is_empty() => {
            let optional = |text: &str| Some(text.trim().to_owned()).filter(|s| !s.is_empty());
            Ok(ImportRow {
                line,
                date,
                memo: form.memo.trim().to_owned(),
                amount,
                category: form.category.trim().to_owned(),
                from: optional(&form.from),
                to: optional(&form.to),
            })
        }
        (date, amount) => {
            let mut problems = Vec::new();
            if date.is_none() {
                problems.push(RowProblem {
                    field: Field::Date,
                    message: format!("\"{}\" is not a date", form.date.trim()),
                });
            }
            if let Err(message) = amount {
                problems.push(RowProblem {
                    field: Field::Amount,
                    message,
                });
            }
            problems.extend(clash);
            Err(problems)
        }
    }
}

/// `From and To are both "Checking"`.
fn same_accounts_message(name: &str) -> String {
    format!("From and To are both \"{}\"", name.trim())
}

/// Whether two account names are both given and name the same account.
fn clash(a: Option<&str>, b: Option<&str>) -> bool {
    matches!((a, b), (Some(a), Some(b)) if !a.trim().is_empty() && names_match(a, b))
}

/// Problems on both the From and To fields when `from` and `to` name the
/// same account (one message; [`BadRow`] shows it once); empty otherwise.
fn same_accounts_problems(from: &str, to: &str) -> Vec<RowProblem> {
    if !clash(Some(from), Some(to)) {
        return Vec::new();
    }
    let message = same_accounts_message(from);
    [Field::From, Field::To]
        .map(|field| RowProblem {
            field,
            message: message.clone(),
        })
        .into()
}

/// `problems`' messages without repeats (the From/To pair shares one).
fn distinct_messages(problems: &[RowProblem]) -> Vec<&str> {
    let mut messages: Vec<&str> = Vec::new();
    for problem in problems {
        if !messages.contains(&problem.message.as_str()) {
            messages.push(&problem.message);
        }
    }
    messages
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

    /// The opposite side.
    const fn other(self) -> Self {
        match self {
            Self::From => Self::To,
            Self::To => Self::From,
        }
    }
}

/// The user's answer for a missing account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
    /// The account of the newest earlier transaction with the same
    /// description (see [`ImportSession::set_history`]); it already exists.
    History(String),
    /// The row's description, after the user skipped the row (created
    /// untracked when new).
    Memo(String),
    /// Not known yet: the user must answer.
    Missing,
}

impl Filled {
    /// Which side keeps its account when both name the same one: the
    /// file beats the user's typing, which beats the default account,
    /// which beats history, which beats a skipped description.
    const fn strength(&self) -> u8 {
        match self {
            Self::File(_) => 5,
            Self::Typed(_) => 4,
            Self::Default(_) => 3,
            Self::History(_) => 2,
            Self::Memo(_) => 1,
            Self::Missing => 0,
        }
    }

    /// The account name, unless missing.
    #[must_use]
    pub fn name(&self) -> Option<&str> {
        match self {
            Self::File(name)
            | Self::Default(name)
            | Self::Typed(name)
            | Self::History(name)
            | Self::Memo(name) => Some(name),
            Self::Missing => None,
        }
    }
}

/// Where a row's category comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FilledCategory {
    /// Named in the file (or typed when editing the row).
    File(String),
    /// The category of the newest earlier transaction with the same
    /// description (never Start; Other counts as blank).
    History(String),
    /// None: the transaction saves as "Other".
    Blank,
}

impl FilledCategory {
    /// The category name; empty when [`FilledCategory::Blank`].
    #[must_use]
    pub fn name(&self) -> &str {
        match self {
            Self::File(name) | Self::History(name) => name,
            Self::Blank => "",
        }
    }

    /// Whether it was filled in from earlier transactions, so the preview
    /// can label it ([`crate::messages::FROM_HISTORY`]).
    #[must_use]
    pub const fn from_history(&self) -> bool {
        matches!(self, Self::History(_))
    }
}

/// One earlier transaction, kept for filling in blank import fields.
#[derive(Debug, Clone)]
struct HistoryEntry {
    /// Positive, as stored on transactions.
    amount: Money,
    category: String,
    from: String,
    to: String,
}

/// Earlier transactions indexed by [`description_key`], newest first, so
/// each import row costs one hash lookup rather than a scan of everything.
///
/// It is derived from the user's saved data, not part of the import, so
/// every `ImportSession` compares equal whatever history it holds (a
/// session restored from a draft equals the one that was saved).
#[derive(Debug, Clone, Default)]
struct History(HashMap<String, Vec<HistoryEntry>>);

impl PartialEq for History {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for History {}

impl History {
    fn new(transactions: &[Transaction]) -> Self {
        let mut newest_first: Vec<&Transaction> = transactions.iter().collect();
        newest_first.sort_by_key(|txn| std::cmp::Reverse((txn.date, txn.id)));
        let mut index: HashMap<String, Vec<HistoryEntry>> = HashMap::new();
        for txn in newest_first {
            let key = description_key(&txn.memo);
            if key.is_empty() {
                continue;
            }
            index.entry(key).or_default().push(HistoryEntry {
                amount: txn.amount,
                category: txn.category.name.clone(),
                from: txn.from.name.clone(),
                to: txn.to.name.clone(),
            });
        }
        Self(index)
    }

    /// Earlier transactions matching `row` the way
    /// [`AmountRule::same_description`] does under `rule`, newest first.
    fn matches<'a>(
        &'a self,
        row: &'a ImportRow,
        rule: &AmountRule,
    ) -> impl Iterator<Item = &'a HistoryEntry> {
        let key = description_key(&row.memo);
        let amount_too = rule.needs_same_amount(&row.memo);
        let amount = if row.amount.is_negative() {
            -row.amount
        } else {
            row.amount
        };
        self.0
            .get(&key)
            .into_iter()
            .flatten()
            .filter(move |entry| !key.is_empty() && (!amount_too || entry.amount == amount))
    }
}

/// The session's [`AmountRule`]. Like [`History`] it comes from the user's
/// settings, not the import, so it never makes two sessions unequal.
#[derive(Debug, Clone, Default)]
struct SessionRule(AmountRule);

impl PartialEq for SessionRule {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for SessionRule {}

/// One import row as editable text, for changing it before importing.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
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
    /// The default account, if any: a bank file lists posted transactions
    /// only, so every side on this account (ignoring case) is saved
    /// cleared.
    #[serde(default)]
    pub cleared_account: Option<String>,
    /// The imported file's name (a path is fine; only its last part is
    /// shown), for the undo label `Imported 120 transactions from
    /// "bank.csv"`. Optional: older apps don't send it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_name: Option<String>,
    /// Saved transactions to delete in the same database transaction,
    /// because a kept transfer in [`ImportBatch::transactions`] replaces
    /// them (see [`ImportSession::keep_one_transfer`]). The import fails
    /// with nothing saved if one no longer exists.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub replaces: Vec<TransactionId>,
}

impl ImportBatch {
    /// The batch with the imported file's name set (see
    /// [`ImportBatch::file_name`]).
    #[must_use]
    pub fn with_file_name(self, file_name: &str) -> Self {
        Self {
            file_name: Some(file_name.to_owned()),
            ..self
        }
    }
}

/// An [`ImportBatch`] plus what was left out of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportPlan {
    /// What to save.
    pub batch: ImportBatch,
    /// Rows left out because an identical transaction already exists.
    pub duplicates: usize,
    /// Kept transfers: each is one transaction in the batch instead of two
    /// (two rows, or a row and a saved transaction it replaces).
    pub transfers: usize,
}

/// Parsed rows plus the user's choices for filling in missing accounts.
///
/// Serialises (as part of an [`ImportDraft`]) with every row, bad row,
/// answer and the default account, so it resumes exactly.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "SessionData")]
pub struct ImportSession {
    rows: Vec<ImportRow>,
    bad_rows: Vec<BadRow>,
    default_account: String,
    /// One `[From, To]` slot per row, kept in step with `rows`.
    answers: Vec<[Option<Answer>; 2]>,
    skip_all: bool,
    /// The user's answers to transfer offers.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    transfer_choices: Vec<TransferChoice>,
    /// Not saved: rebuilt by [`ImportSession::set_history`].
    #[serde(skip)]
    history: History,
    /// Not saved: rebuilt by [`ImportSession::set_history`].
    #[serde(skip)]
    saved: transfers::Saved,
    /// Not saved: set by [`ImportSession::set_amount_rule`].
    #[serde(skip)]
    amount_rule: SessionRule,
}

/// [`ImportSession`] as stored, checked before use so that a damaged draft
/// cannot make indexing panic later.
#[derive(Deserialize)]
struct SessionData {
    rows: Vec<ImportRow>,
    #[serde(default)]
    bad_rows: Vec<BadRow>,
    #[serde(default)]
    default_account: String,
    answers: Vec<[Option<Answer>; 2]>,
    #[serde(default)]
    skip_all: bool,
    #[serde(default)]
    transfer_choices: Vec<TransferChoice>,
}

impl TryFrom<SessionData> for ImportSession {
    type Error = String;

    fn try_from(data: SessionData) -> Result<Self, Self::Error> {
        if data.answers.len() != data.rows.len() {
            return Err(format!(
                "{} but {}",
                plural(data.rows.len(), "row"),
                plural(data.answers.len(), "answer slot")
            ));
        }
        Ok(Self {
            rows: data.rows,
            bad_rows: data.bad_rows,
            default_account: data.default_account,
            answers: data.answers,
            skip_all: data.skip_all,
            transfer_choices: data.transfer_choices,
            history: History::default(),
            saved: transfers::Saved::default(),
            amount_rule: SessionRule::default(),
        })
    }
}

impl ImportSession {
    /// A session over `rows` with no default account and no answers.
    #[must_use]
    pub fn new(rows: Vec<ImportRow>) -> Self {
        let answers = vec![[None, None]; rows.len()];
        Self {
            rows,
            bad_rows: Vec::new(),
            default_account: String::new(),
            answers,
            skip_all: false,
            transfer_choices: Vec::new(),
            history: History::default(),
            saved: transfers::Saved::default(),
            amount_rule: SessionRule::default(),
        }
    }

    /// Replaces the earlier transactions used to fill blank accounts and
    /// categories (see [`Filled::History`], [`ImportSession::category`]).
    ///
    /// Call it with the user's current transactions after creating or
    /// restoring a session (history is not saved in a draft) and again after
    /// every sync or reload, so the fill always reflects the current data.
    /// It indexes `transactions` once; later lookups do not scan them.
    ///
    /// The same transactions are matched against for transfers (see
    /// [`ImportSession::transfer_offers`]).
    pub fn set_history(&mut self, transactions: &[Transaction]) {
        self.history = History::new(transactions);
        self.saved = transfers::Saved::new(transactions);
    }

    /// Replaces the rule for which descriptions also need the same amount
    /// (one answer filling rows "like it", and the fill from history).
    /// Defaults to [`AmountRule::default`] (`PayPal`).
    ///
    /// Like [`ImportSession::set_history`] it is not saved in a draft: call
    /// it with the user's [`UserSettings::amount_rule`] after creating or
    /// restoring a session and whenever the settings change. Answers already
    /// given stay as they are; what is filled in from them or from history
    /// follows the new rule at once.
    ///
    /// [`UserSettings::amount_rule`]: crate::settings::UserSettings::amount_rule
    pub fn set_amount_rule(&mut self, rule: AmountRule) {
        self.amount_rule = SessionRule(rule);
    }

    /// The rule set by [`ImportSession::set_amount_rule`].
    #[must_use]
    pub fn amount_rule(&self) -> &AmountRule {
        &self.amount_rule.0
    }

    /// How many account sides are filled in from history, for the
    /// [`crate::messages::filled_from_history`] status.
    #[must_use]
    pub fn history_filled_count(&self) -> usize {
        (0..self.rows.len())
            .flat_map(|i| [(i, Side::From), (i, Side::To)])
            .filter(|&(i, side)| matches!(self.account(i, side), Filled::History(_)))
            .count()
    }

    /// Where row `index`'s category comes from: the file, or when it has
    /// none, the newest earlier transaction with the same description whose
    /// category is neither Start nor Other.
    ///
    /// # Panics
    ///
    /// If `index` is out of range.
    #[must_use]
    pub fn category(&self, index: usize) -> FilledCategory {
        let row = &self.rows[index];
        if !row.category.trim().is_empty() {
            return FilledCategory::File(row.category.clone());
        }
        self.history
            .matches(row, &self.amount_rule.0)
            .map(|entry| entry.category.as_str())
            .find(|name| !names_match(name, OTHER_CATEGORY) && !names_match(name, START_CATEGORY))
            .map_or(FilledCategory::Blank, |name| {
                FilledCategory::History(name.to_owned())
            })
    }

    /// The rows being imported.
    #[must_use]
    pub fn rows(&self) -> &[ImportRow] {
        &self.rows
    }

    /// Rows that could not be read, in file order; they block
    /// [`ImportSession::plan`] until fixed or removed.
    #[must_use]
    pub fn bad_rows(&self) -> &[BadRow] {
        &self.bad_rows
    }

    /// Every problem of every bad row, as [`ImportError::BadRows`] lists them.
    fn bad_row_errors(&self) -> Vec<RowError> {
        self.bad_rows.iter().flat_map(BadRow::errors).collect()
    }

    /// Replaces bad row `index`'s text with `form`. If it now reads, it moves
    /// to [`ImportSession::rows`] in file-line order (accounts typed in the
    /// form count as named in the file; blank ones are asked about) and its
    /// new row index is returned. Row indexes from that point on shift by
    /// one.
    ///
    /// # Errors
    ///
    /// The remaining problems if `form` still cannot be read; it stays a bad
    /// row, keeping the newly typed text and those problems.
    ///
    /// # Panics
    ///
    /// If `index` is out of range.
    pub fn fix_bad_row(&mut self, index: usize, form: &RowForm) -> Result<usize, Vec<RowProblem>> {
        let line = self.bad_rows[index].line;
        match read_row(line, form) {
            Ok(row) => {
                self.bad_rows.remove(index);
                let at = self.rows.partition_point(|r| r.line <= line);
                self.rows.insert(at, row);
                self.answers.insert(at, [None, None]);
                Ok(at)
            }
            Err(problems) => {
                let bad = &mut self.bad_rows[index];
                bad.form = form.clone();
                bad.problems.clone_from(&problems);
                Err(problems)
            }
        }
    }

    /// Drops bad row `index` from the import and returns it.
    ///
    /// # Panics
    ///
    /// If `index` is out of range.
    pub fn remove_bad_row(&mut self, index: usize) -> BadRow {
        self.bad_rows.remove(index)
    }

    /// The whole import as CSV text with the header
    /// `Date,Description,Amount,Category,From,To`, for saving an unfinished
    /// import to a file. Rows and bad rows are written in file-line order:
    /// rows with their accounts as currently filled in (see
    /// [`ImportSession::account`]; blank while missing), bad rows as typed.
    /// Reading it back with a header and detected columns gives the same
    /// rows, with every filled-in account named in the file.
    #[must_use]
    pub fn to_csv(&self) -> String {
        let mut records: Vec<(usize, [String; 6])> = Vec::new();
        for index in 0..self.rows.len() {
            let RowForm {
                date,
                memo,
                amount,
                category,
                from,
                to,
            } = self.row_form(index);
            records.push((
                self.rows[index].line,
                [date, memo, amount, category, from, to],
            ));
        }
        for bad in &self.bad_rows {
            let form = bad.form.clone();
            records.push((
                bad.line,
                [
                    form.date,
                    form.memo,
                    form.amount,
                    form.category,
                    form.from,
                    form.to,
                ],
            ));
        }
        // Stable: on a shared line number, rows stay ahead of bad rows.
        records.sort_by_key(|(line, _)| *line);
        write_csv(Field::ALL.map(Field::label), records.iter().map(|(_, r)| r))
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
        let mut filled = self.resolve(index);
        std::mem::replace(&mut filled[side.index()], Filled::Missing)
    }

    /// The side the default account fills on row `index`: From for
    /// negative amounts, To for positive ones.
    fn default_side(&self, index: usize) -> Side {
        if self.rows[index].amount.is_negative() {
            Side::From
        } else {
            Side::To
        }
    }

    /// Both accounts of row `index`, never naming the same account twice.
    ///
    /// In order: accounts named in the file, then the user's answers; then
    /// the default account on its side, unless the other side already is
    /// that account; then history on any side still missing (the newest
    /// match whose account does not clash with the other side); then, after
    /// Skip all, the description on any side
    /// still missing, unless the other side already is that name. A clash
    /// left after that (e.g. a skipped description renamed to the other
    /// side's account) drops the weaker side back to missing so it is
    /// asked about again.
    fn resolve(&self, index: usize) -> [Filled; 2] {
        let mut filled = self.resolve_unchecked(index);
        if clash(filled[0].name(), filled[1].name()) {
            // On a tie, To goes back to missing.
            let weaker = usize::from(filled[0].strength() >= filled[1].strength());
            filled[weaker] = Filled::Missing;
        }
        filled
    }

    /// [`ImportSession::resolve`] without the final clash check.
    fn resolve_unchecked(&self, index: usize) -> [Filled; 2] {
        let row = &self.rows[index];
        let mut filled = [Side::From, Side::To].map(|side| {
            let named = match side {
                Side::From => &row.from,
                Side::To => &row.to,
            };
            if let Some(name) = named {
                return Filled::File(name.clone());
            }
            match &self.answers[index][side.index()] {
                Some(Answer::Account(name)) => Filled::Typed(name.clone()),
                Some(Answer::Memo) => Filled::Memo(row.memo.clone()),
                None => Filled::Missing,
            }
        });
        let ds = self.default_side(index).index();
        let file_names_default_side = match ds {
            0 => row.from.is_some(),
            _ => row.to.is_some(),
        };
        if !file_names_default_side
            && !self.default_account.is_empty()
            && !clash(filled[1 - ds].name(), Some(&self.default_account))
        {
            filled[ds] = Filled::Default(self.default_account.clone());
        }
        for side in 0..2 {
            if filled[side] == Filled::Missing {
                let other = filled[1 - side].name();
                let found = self
                    .history
                    .matches(row, &self.amount_rule.0)
                    .find_map(|entry| {
                        let name = if side == 0 { &entry.from } else { &entry.to };
                        (!clash(other, Some(name))).then(|| name.clone())
                    });
                if let Some(name) = found {
                    filled[side] = Filled::History(name);
                }
            }
        }
        if self.skip_all {
            for side in 0..2 {
                if filled[side] == Filled::Missing
                    && !clash(filled[1 - side].name(), Some(&row.memo))
                {
                    filled[side] = Filled::Memo(row.memo.clone());
                }
            }
        }
        filled
    }

    /// The default account when it is not used on row `index` because the
    /// other side already is that account.
    fn blocked_default(&self, index: usize, side: Side) -> Option<&str> {
        let row = &self.rows[index];
        let named = match side {
            Side::From => &row.from,
            Side::To => &row.to,
        };
        let other = self.account(index, side.other());
        (side == self.default_side(index)
            && named.is_none()
            && !self.default_account.is_empty()
            && clash(other.name(), Some(&self.default_account)))
        .then_some(self.default_account.as_str())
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

    /// Missing sides, leaving out rows of kept transfers (their accounts
    /// come from the transfer).
    fn missing(&self) -> impl Iterator<Item = (usize, Side)> + '_ {
        let in_transfers = Self::rows_in_kept_transfers(&self.transfer_matches());
        (0..self.rows.len())
            .filter(move |i| !in_transfers.contains(i))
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
        let question = match self.blocked_default(index, side) {
            Some(default) => format!(
                "{question}; the default account \"{default}\" is already its {} account",
                side.other().label()
            ),
            None => question,
        };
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

    /// Rows matching row `index` by [`AmountRule::same_description`] under
    /// the session's rule (so `PayPal` rows also need the same amount by
    /// default); includes `index` itself.
    fn alike(&self, index: usize) -> impl Iterator<Item = usize> + '_ {
        let row = &self.rows[index];
        (0..self.rows.len()).filter(move |&i| {
            let other = &self.rows[i];
            i == index
                || self.amount_rule.0.same_description(
                    &row.memo,
                    row.amount,
                    &other.memo,
                    other.amount,
                )
        })
    }

    /// Records the user's answer for row `index`'s `side`, and for the same
    /// side of every other row with the same description that has no answer
    /// yet.
    ///
    /// # Errors
    ///
    /// - [`ValidationError::Blank`] when [`Answer::Account`] names no account.
    /// - [`ValidationError::SameAccount`] when the answer is the account
    ///   already on row `index`'s other side. Rows with the same
    ///   description whose other side is that account are left unanswered.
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
        let name_for = |i: usize| match &answer {
            Answer::Account(name) => name.clone(),
            Answer::Memo => self.rows[i].memo.clone(),
        };
        let clashes = |i: usize| clash(self.account(i, side.other()).name(), Some(&name_for(i)));
        if clashes(index) {
            return Err(ValidationError::SameAccount);
        }
        let others: Vec<usize> = self
            .alike(index)
            .filter(|&i| i != index && self.answers[i][side.index()].is_none() && !clashes(i))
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
            category: self.category(index).name().to_owned(),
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
    /// A [`RowError`] for an unreadable date, an unreadable or zero amount,
    /// or From and To naming the same account; the row is left unchanged.
    ///
    /// # Panics
    ///
    /// If `index` is out of range.
    pub fn edit_row(&mut self, index: usize, form: &RowForm) -> Result<(), RowError> {
        let mut edited = self.clone();
        edited.apply_edit(index, form)?;
        let [from, to] = edited.resolve_unchecked(index);
        if clash(from.name(), to.name()) {
            return Err(RowError {
                line: self.rows[index].line,
                message: same_accounts_message(from.name().unwrap_or_default()),
            });
        }
        *self = edited;
        Ok(())
    }

    /// [`ImportSession::edit_row`] without the same-account check.
    fn apply_edit(&mut self, index: usize, form: &RowForm) -> Result<(), RowError> {
        let line = self.rows[index].line;
        let error = |message: String| RowError { line, message };
        let date = parse_date(&form.date)
            .ok_or_else(|| error(format!("\"{}\" is not a date", form.date.trim())))?;
        let amount = parse_amount(form.amount.trim()).map_err(error)?;
        let current_category = self.category(index);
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
        let category = form.category.trim();
        if !(current_category.from_history() && category == current_category.name()) {
            category.clone_into(&mut row.category);
        }
        Ok(())
    }

    /// The transactions to save, leaving out rows identical to one in
    /// `existing` (same date, description, amount, From and To).
    ///
    /// # Errors
    ///
    /// - [`ImportError::BadRows`] while [`ImportSession::bad_rows`] remain.
    /// - [`ImportError::Unanswered`] while accounts are missing.
    /// - [`ImportError::BadRows`] for rows that would not save, e.g. the same
    ///   account on both sides or a blank description used as an account.
    pub fn plan(&self, existing: &[Transaction]) -> Result<ImportPlan, ImportError> {
        if !self.bad_rows.is_empty() {
            return Err(ImportError::BadRows(self.bad_row_errors()));
        }
        let unanswered = self.missing_count();
        if unanswered > 0 {
            return Err(ImportError::Unanswered(unanswered));
        }
        let mut batch = ImportBatch {
            cleared_account: (!self.default_account.is_empty())
                .then(|| self.default_account.clone()),
            ..ImportBatch::default()
        };
        let matches = self.transfer_matches();
        let transfer_at = transfers::kept_at_first_row(&matches);
        let in_transfers = Self::rows_in_kept_transfers(&matches);
        let mut errors = Vec::new();
        let mut duplicates = 0;
        let mut memo_accounts: Vec<String> = Vec::new();
        let mut named_accounts: Vec<String> = Vec::new();
        for (index, row) in self.rows.iter().enumerate() {
            let (draft, replaces) = if let Some((draft, replaces)) =
                transfer_at.get(&index).and_then(|m| self.transfer_draft(m))
            {
                named_accounts.extend([draft.from_account.clone(), draft.to_account.clone()]);
                (draft, replaces)
            } else if in_transfers.contains(&index) {
                continue;
            } else {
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
                    category: self.category(index).name().to_owned(),
                    from_account: from.name().unwrap_or_default().to_owned(),
                    to_account: to.name().unwrap_or_default().to_owned(),
                    // The store marks the default account's side cleared.
                    from_cleared: false,
                    to_cleared: false,
                };
                (draft, None)
            };
            if let Err(error) = draft.validate() {
                errors.push(RowError {
                    line: row.line,
                    message: error.to_string(),
                });
                continue;
            }
            match replaces {
                // The saved half goes, so it is no duplicate.
                Some(id) => batch.replaces.push(id),
                None if existing.iter().any(|txn| same(txn, &draft)) => {
                    duplicates += 1;
                    continue;
                }
                None => {}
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
        Ok(ImportPlan {
            batch,
            duplicates,
            transfers: transfer_at.len(),
        })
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

/// `header` and `records` as CSV text, quoting cells as needed.
pub(crate) fn write_csv<'a>(
    header: [&str; 6],
    records: impl Iterator<Item = &'a [String; 6]>,
) -> String {
    let mut writer = csv::WriterBuilder::new()
        .terminator(csv::Terminator::Any(b'\n'))
        .from_writer(Vec::new());
    let written: Result<(), csv::Error> = std::iter::once(header.map(str::to_owned))
        .chain(records.cloned())
        .try_for_each(|record| writer.write_record(&record));
    // Writing to memory cannot fail, and every cell is valid UTF-8, so the
    // fallbacks below are never taken.
    let bytes = match written {
        Ok(()) => writer.into_inner().unwrap_or_default(),
        Err(_) => Vec::new(),
    };
    String::from_utf8(bytes).unwrap_or_default()
}

/// Status after saving an unfinished import to a file: `Saved 3 rows of the
/// unfinished import to "copy.csv"`. `rows` counts rows and bad rows.
#[must_use]
pub fn import_exported(rows: usize, file_name: &str) -> String {
    format!(
        "Saved {} of the unfinished import to \"{file_name}\"",
        plural(rows, "row")
    )
}

/// An unfinished import, saved locally so it can be resumed after the app
/// restarts. Every interface stores it with [`ImportDraft::to_json`] and
/// reads it with [`ImportDraft::from_json`].
///
/// Changing the header, skip or column options after restoring re-reads
/// [`ImportDraft::source`] (see [`ImportDraft::table`]) and starts a new
/// session, discarding row edits.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportDraft {
    /// Format version; [`ImportDraft::VERSION`] when written by this build.
    pub version: u32,
    /// Name of the file the import came from, e.g. `bank.csv`.
    pub file_name: String,
    /// The file's original text.
    pub source: String,
    /// How the file is read.
    pub options: CsvOptions,
    /// The column mapping chosen so far.
    pub columns: ColumnMap,
    /// The session, once the columns were accepted; `None` while the user is
    /// still choosing options and columns.
    pub session: Option<ImportSession>,
}

/// Why a saved [`ImportDraft`] cannot be restored.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DraftError {
    /// The JSON is damaged or not a draft.
    #[error("the unfinished import is damaged: {0}")]
    Corrupt(String),
    /// Written by a newer build in a format this one cannot read.
    #[error("the unfinished import was saved by a newer version of the app (format {0})")]
    NewerVersion(u32),
    /// A format version that never existed.
    #[error("the unfinished import has an unknown format ({0})")]
    UnknownVersion(u32),
}

/// Just the version of a draft, read before the rest.
#[derive(Deserialize)]
struct DraftVersion {
    version: u32,
}

impl ImportDraft {
    /// The current draft format.
    pub const VERSION: u32 = 1;

    /// A draft in the current format.
    #[must_use]
    pub fn new(
        file_name: &str,
        source: &str,
        options: CsvOptions,
        columns: ColumnMap,
        session: Option<ImportSession>,
    ) -> Self {
        Self {
            version: Self::VERSION,
            file_name: file_name.to_owned(),
            source: source.to_owned(),
            options,
            columns,
            session,
        }
    }

    /// The draft as JSON, for saving.
    #[must_use]
    pub fn to_json(&self) -> String {
        // Every field is a string, number, bool, list or plain struct, so
        // serialising cannot fail; an empty string would only restore as
        // `DraftError::Corrupt`.
        serde_json::to_string(self).unwrap_or_default()
    }

    /// Reads a draft saved by [`ImportDraft::to_json`].
    ///
    /// # Errors
    ///
    /// - [`DraftError::Corrupt`] for damaged JSON, a missing version, or a
    ///   session whose parts do not fit together.
    /// - [`DraftError::NewerVersion`] or [`DraftError::UnknownVersion`] for
    ///   another format.
    pub fn from_json(json: &str) -> Result<Self, DraftError> {
        let corrupt = |e: serde_json::Error| DraftError::Corrupt(e.to_string());
        let DraftVersion { version } = serde_json::from_str(json).map_err(corrupt)?;
        match version {
            Self::VERSION => serde_json::from_str(json).map_err(corrupt),
            newer if newer > Self::VERSION => Err(DraftError::NewerVersion(newer)),
            unknown => Err(DraftError::UnknownVersion(unknown)),
        }
    }

    /// Re-reads [`ImportDraft::source`] with [`ImportDraft::options`], e.g.
    /// to show the mapping again or after the user changes an option.
    ///
    /// # Errors
    ///
    /// As [`read_csv`].
    pub fn table(&self) -> Result<CsvTable, ImportError> {
        read_csv(&self.source, &self.options)
    }

    /// Status after restoring: `Restored unfinished import of "bank.csv" (12
    /// rows, 2 need fixing)`. Rows count bad rows too; without a session
    /// there are no counts.
    #[must_use]
    pub fn restored_message(&self) -> String {
        // `file_name` may be a full path (the terminal app keeps one so it
        // can suggest saving a copy beside the original); show just the
        // name. Split by hand on both separators: core may run on wasm.
        let name = self
            .file_name
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(&self.file_name);
        let restored = format!("Restored unfinished import of \"{name}\"");
        let Some(session) = &self.session else {
            return restored;
        };
        let bad = session.bad_rows.len();
        let rows = plural(session.rows.len() + bad, "row");
        match bad {
            0 => format!("{restored} ({rows})"),
            1 => format!("{restored} ({rows}, 1 needs fixing)"),
            _ => format!("{restored} ({rows}, {bad} need fixing)"),
        }
    }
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

        /// Venmo payments only differ by amount.
        const VENMO: &str = "Date,Description,Amount\n\
            11/3/2026,VENMO *PAYMENT,-15.00\n\
            11/9/2026,venmo *payment,-42.00\n";

        #[test]
        fn default_amount_rule_is_paypal() {
            assert_eq!(session(VENMO).amount_rule(), &AmountRule::default());
        }

        #[test]
        fn a_user_word_needs_the_same_amount() {
            let mut s = session(VENMO);
            s.set_default_account("Checking");
            s.set_amount_rule(AmountRule::new(&["PayPal", "Venmo"]));
            s.answer(0, Side::To, Answer::Account("Friend".into()))
                .unwrap();
            assert_eq!(s.account(1, Side::To), Filled::Missing);
        }

        #[test]
        fn without_a_user_word_the_answer_fills_every_amount() {
            let mut s = session(VENMO);
            s.set_default_account("Checking");
            s.answer(0, Side::To, Answer::Account("Friend".into()))
                .unwrap();
            assert_eq!(s.account(1, Side::To), Filled::Typed("Friend".into()));
        }

        #[test]
        fn removing_paypal_lets_the_answer_fill_every_amount() {
            let mut s = session(PAYPAL);
            s.set_default_account("Checking");
            s.set_amount_rule(AmountRule::new::<String>(&[]));
            s.answer(0, Side::To, Answer::Account("Spotify".into()))
                .unwrap();
            assert_eq!(s.account(1, Side::To), Filled::Typed("Spotify".into()));
        }

        #[test]
        fn question_counts_rows_under_the_rule() {
            let mut s = session(PAYPAL);
            s.set_default_account("Checking");
            s.set_amount_rule(AmountRule::new::<String>(&[]));
            assert_eq!(
                s.question(0, Side::To),
                "Row 2 (11/3/2026 · PAYPAL *INST XFER · -$15.99) has no To account; \
                 the answer also fills 2 more rows like it"
            );
        }

        #[test]
        fn amount_rule_is_not_part_of_equality() {
            let mut s = session(VENMO);
            s.set_amount_rule(AmountRule::new(&["Venmo"]));
            assert_eq!(s, session(VENMO));
        }

        #[test]
        fn amount_rule_is_not_saved() {
            let mut s = session(VENMO);
            s.set_amount_rule(AmountRule::new(&["Venmo"]));
            let json = serde_json::to_value(&s).unwrap();
            assert_eq!(json.get("amount_rule"), None);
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
        fn default_account_is_the_cleared_account() {
            let plan = answered().plan(&[]).unwrap();
            assert_eq!(plan.batch.cleared_account.as_deref(), Some("Checking"));
        }

        #[test]
        fn no_default_account_clears_nothing() {
            let s =
                session("Date,Description,Amount,From,To\n11/3/2026,Rent,500,Checking,Landlord\n");
            assert_eq!(s.plan(&[]).unwrap().batch.cleared_account, None);
        }

        #[test]
        fn batch_without_cleared_account_reads_as_none() {
            let batch: ImportBatch = serde_json::from_str(r#"{"transactions":[]}"#).unwrap();
            assert_eq!(batch.cleared_account, None);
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
        fn default_matching_the_other_side_leaves_the_account_to_answer() {
            let mut s = session("Date,Description,Amount,To\n11/3/2026,Move,-5,checking\n");
            s.set_default_account("Checking");
            assert_eq!(s.plan(&[]), Err(ImportError::Unanswered(1)));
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

        #[test]
        fn is_refused_while_bad_rows_remain() {
            let mut s = table("Date,Description,Amount\n11/3/2026,A,-1\nsoon,B,-2\n")
                .session(&auto("Date,Description,Amount\n"))
                .unwrap();
            s.set_default_account("Checking");
            s.skip_all();
            assert_eq!(
                s.plan(&[]),
                Err(ImportError::BadRows(vec![RowError {
                    line: 3,
                    message: "\"soon\" is not a date".into()
                }]))
            );
        }
    }

    /// Reads `csv` with the default options (header on, nothing skipped).
    fn table(csv: &str) -> CsvTable {
        read_csv(csv, &CsvOptions::default()).unwrap()
    }

    /// The mapping detected from `csv`'s header.
    fn auto(csv: &str) -> ColumnMap {
        table(csv).detect_columns()
    }

    /// A session over `csv` with auto-detected columns, keeping bad rows.
    fn loaded(csv: &str) -> ImportSession {
        let t = table(csv);
        t.session(&t.detect_columns()).unwrap()
    }

    mod history {
        use super::*;
        use crate::model::fixtures::category;

        fn past(id: i64, day: u32, memo: &str, cents: i64, from: &str, to: &str) -> Transaction {
            transaction(
                id,
                date(2026, 10, day),
                memo,
                cents,
                &account(1, from),
                &account(2, to),
            )
        }

        fn in_category(mut txn: Transaction, name: &str) -> Transaction {
            txn.category = category(9, name);
            txn
        }

        fn with(history: &[Transaction]) -> ImportSession {
            let mut s = session(BANK);
            s.set_history(history);
            s
        }

        fn names(s: &ImportSession, index: usize) -> [Option<String>; 2] {
            [Side::From, Side::To].map(|side| s.account(index, side).name().map(str::to_owned))
        }

        #[test]
        fn fills_missing_sides_from_the_newest_match() {
            let s = with(&[
                past(1, 1, "STARBUCKS", 400, "Old", "Cafe"),
                past(2, 20, "STARBUCKS", 500, "Card", "Beans"),
            ]);
            assert_eq!(s.account(0, Side::From), Filled::History("Card".into()));
            assert_eq!(s.account(0, Side::To), Filled::History("Beans".into()));
        }

        #[test]
        fn newest_is_by_date_then_id_not_slice_order() {
            let s = with(&[
                past(5, 20, "STARBUCKS", 500, "Card", "Beans"),
                past(9, 20, "STARBUCKS", 500, "Wallet", "Shop"),
                past(7, 1, "STARBUCKS", 500, "Old", "Cafe"),
            ]);
            assert_eq!(names(&s, 0), [Some("Wallet".into()), Some("Shop".into())]);
        }

        #[test]
        fn ignores_case_and_surrounding_spaces() {
            let s = with(&[past(1, 1, "  starbucks ", 500, "Card", "Beans")]);
            assert_eq!(s.account(0, Side::To), Filled::History("Beans".into()));
        }

        #[test]
        fn other_descriptions_do_not_match() {
            let s = with(&[past(1, 1, "Starbucks Reserve", 500, "Card", "Beans")]);
            assert_eq!(s.account(0, Side::To), Filled::Missing);
        }

        #[test]
        fn blank_descriptions_never_match() {
            let mut s = session("Date,Description,Amount\n11/3/2026,,-5.00\n");
            s.set_history(&[past(1, 1, "", 500, "Card", "Beans")]);
            assert_eq!(s.account(0, Side::To), Filled::Missing);
        }

        #[test]
        fn paypal_needs_the_same_amount() {
            let mut s = session("Date,Description,Amount\n11/3/2026,PAYPAL *XFER,-5.00\n");
            s.set_history(&[
                past(1, 20, "PAYPAL *XFER", 700, "Card", "Wrong"),
                past(2, 1, "PAYPAL *XFER", 500, "Card", "Right"),
            ]);
            assert_eq!(s.account(0, Side::To), Filled::History("Right".into()));
        }

        #[test]
        fn paypal_without_the_same_amount_stays_missing() {
            let mut s = session("Date,Description,Amount\n11/3/2026,PAYPAL *XFER,-5.00\n");
            s.set_history(&[past(1, 20, "PAYPAL *XFER", 700, "Card", "Wrong")]);
            assert_eq!(s.account(0, Side::To), Filled::Missing);
        }

        #[test]
        fn without_paypal_in_the_rule_any_amount_fills() {
            let mut s = session("Date,Description,Amount\n11/3/2026,PAYPAL *XFER,-5.00\n");
            s.set_history(&[past(1, 20, "PAYPAL *XFER", 700, "Card", "Shop")]);
            s.set_amount_rule(AmountRule::new::<String>(&[]));
            assert_eq!(s.account(0, Side::To), Filled::History("Shop".into()));
        }

        #[test]
        fn a_user_word_needs_the_same_amount_from_history() {
            let mut s = session("Date,Description,Amount\n11/3/2026,VENMO *PAY,-5.00\n");
            s.set_history(&[past(1, 20, "VENMO *PAY", 700, "Card", "Friend")]);
            s.set_amount_rule(AmountRule::new(&["venmo"]));
            assert_eq!(s.account(0, Side::To), Filled::Missing);
        }

        #[test]
        fn the_rule_also_applies_to_the_category() {
            let mut s = session("Date,Description,Amount\n11/3/2026,VENMO *PAY,-5.00\n");
            s.set_history(&[in_category(
                past(1, 20, "VENMO *PAY", 700, "Card", "Friend"),
                "Gifts",
            )]);
            s.set_amount_rule(AmountRule::new(&["venmo"]));
            assert_eq!(s.category(0), FilledCategory::Blank);
        }

        #[test]
        fn file_accounts_beat_history() {
            let mut s = session("Date,Description,Amount,To\n11/3/2026,STARBUCKS,-5.00,Mine\n");
            s.set_history(&[past(1, 1, "STARBUCKS", 500, "Card", "Beans")]);
            assert_eq!(s.account(0, Side::To), Filled::File("Mine".into()));
        }

        #[test]
        fn typed_answers_beat_history() {
            let mut s = with(&[past(1, 1, "STARBUCKS", 500, "Card", "Beans")]);
            s.answer(0, Side::To, Answer::Account("Mine".into()))
                .unwrap();
            assert_eq!(s.account(0, Side::To), Filled::Typed("Mine".into()));
        }

        #[test]
        fn default_account_beats_history_on_its_side() {
            let mut s = with(&[past(1, 1, "STARBUCKS", 500, "Card", "Beans")]);
            s.set_default_account("Checking");
            assert_eq!(
                names(&s, 0),
                [Some("Checking".into()), Some("Beans".into())]
            );
        }

        #[test]
        fn history_beats_skip_all() {
            let mut s = with(&[past(1, 1, "STARBUCKS", 500, "Card", "Beans")]);
            s.skip_all();
            assert_eq!(s.account(0, Side::To), Filled::History("Beans".into()));
        }

        #[test]
        fn skip_all_still_covers_unmatched_rows() {
            let mut s = with(&[past(1, 1, "STARBUCKS", 500, "Card", "Beans")]);
            s.skip_all();
            assert_eq!(s.account(1, Side::From), Filled::Memo("PAYROLL".into()));
        }

        #[test]
        fn skips_a_match_that_clashes_with_the_other_side() {
            let mut s = session("Date,Description,Amount,From\n11/3/2026,STARBUCKS,-5.00,Beans\n");
            s.set_history(&[
                past(1, 1, "STARBUCKS", 500, "Card", "Cafe"),
                past(2, 20, "STARBUCKS", 500, "Card", "beans"),
            ]);
            assert_eq!(s.account(0, Side::To), Filled::History("Cafe".into()));
        }

        #[test]
        fn stays_missing_when_every_match_clashes() {
            let mut s = session("Date,Description,Amount,From\n11/3/2026,STARBUCKS,-5.00,Beans\n");
            s.set_history(&[past(2, 20, "STARBUCKS", 500, "Card", "Beans")]);
            assert_eq!(s.account(0, Side::To), Filled::Missing);
        }

        #[test]
        fn both_sides_come_from_matches_that_do_not_clash() {
            let s = with(&[
                past(1, 1, "STARBUCKS", 500, "Card", "Beans"),
                past(2, 20, "STARBUCKS", 500, "Beans", "Card"),
            ]);
            assert_eq!(names(&s, 0), [Some("Beans".into()), Some("Card".into())]);
        }

        #[test]
        fn history_sides_are_not_asked_about() {
            let s = with(&[past(1, 1, "STARBUCKS", 500, "Card", "Beans")]);
            assert_eq!(s.next_question(), Some((1, Side::From)));
        }

        #[test]
        fn missing_count_drops_for_history_sides() {
            let s = with(&[past(1, 1, "STARBUCKS", 500, "Card", "Beans")]);
            assert_eq!(s.missing_count(), 2);
        }

        #[test]
        fn counts_accounts_filled_from_history() {
            let s = with(&[past(1, 1, "STARBUCKS", 500, "Card", "Beans")]);
            assert_eq!(s.history_filled_count(), 2);
        }

        #[test]
        fn counts_nothing_without_history() {
            assert_eq!(session(BANK).history_filled_count(), 0);
        }

        #[test]
        fn plan_uses_history_accounts_without_creating_them() {
            let mut s = with(&[past(1, 1, "STARBUCKS", 500, "Card", "Beans")]);
            s.answer(1, Side::From, Answer::Account("Employer".into()))
                .unwrap();
            s.answer(1, Side::To, Answer::Account("Checking".into()))
                .unwrap();
            let batch = s.plan(&[]).unwrap().batch;
            let first = &batch.transactions[0];
            assert_eq!(
                (first.from_account.as_str(), first.to_account.as_str()),
                ("Card", "Beans")
            );
            assert_eq!(batch.untracked_accounts, Vec::<String>::new());
        }

        #[test]
        fn plan_is_refused_until_unmatched_sides_are_answered() {
            let s = with(&[past(1, 1, "STARBUCKS", 500, "Card", "Beans")]);
            assert_eq!(s.plan(&[]), Err(ImportError::Unanswered(2)));
        }

        #[test]
        fn category_comes_from_the_newest_match_when_the_file_has_none() {
            let s = with(&[
                in_category(past(1, 1, "STARBUCKS", 500, "Card", "Beans"), "Dining"),
                in_category(past(2, 20, "STARBUCKS", 500, "Card", "Beans"), "Coffee"),
            ]);
            assert_eq!(s.category(0), FilledCategory::History("Coffee".into()));
        }

        #[test]
        fn category_from_the_file_wins() {
            let mut s =
                session("Date,Description,Amount,Category\n11/3/2026,STARBUCKS,-5.00,Treats\n");
            s.set_history(&[in_category(
                past(1, 1, "STARBUCKS", 500, "Card", "Beans"),
                "Coffee",
            )]);
            assert_eq!(s.category(0), FilledCategory::File("Treats".into()));
        }

        #[test]
        fn category_is_blank_without_a_match() {
            assert_eq!(with(&[]).category(0), FilledCategory::Blank);
        }

        #[test]
        fn start_category_never_counts() {
            let s = with(&[
                in_category(past(1, 1, "STARBUCKS", 500, "Card", "Beans"), "Coffee"),
                in_category(past(2, 20, "STARBUCKS", 500, "Card", "Beans"), "Start"),
            ]);
            assert_eq!(s.category(0), FilledCategory::History("Coffee".into()));
        }

        #[test]
        fn other_category_is_like_blank() {
            let s = with(&[past(1, 1, "STARBUCKS", 500, "Card", "Beans")]);
            assert_eq!(s.category(0), FilledCategory::Blank);
        }

        #[test]
        fn category_name_is_empty_when_blank() {
            assert_eq!(FilledCategory::Blank.name(), "");
        }

        #[test]
        fn only_history_categories_are_from_history() {
            assert_eq!(
                (
                    FilledCategory::History("A".into()).from_history(),
                    FilledCategory::File("A".into()).from_history()
                ),
                (true, false)
            );
        }

        #[test]
        fn row_form_and_plan_use_the_history_category() {
            let mut s = with(&[in_category(
                past(1, 1, "STARBUCKS", 500, "Card", "Beans"),
                "Coffee",
            )]);
            s.answer(1, Side::From, Answer::Account("Employer".into()))
                .unwrap();
            s.answer(1, Side::To, Answer::Account("Checking".into()))
                .unwrap();
            let planned = s.plan(&[]).unwrap().batch.transactions[0].category.clone();
            assert_eq!(
                (s.row_form(0).category, planned),
                ("Coffee".into(), "Coffee".into())
            );
        }

        #[test]
        fn to_csv_writes_the_filled_in_values() {
            let s = with(&[in_category(
                past(1, 1, "STARBUCKS", 500, "Card", "Beans"),
                "Coffee",
            )]);
            assert!(
                s.to_csv()
                    .contains("11/3/2026,STARBUCKS,-5.40,Coffee,Card,Beans")
            );
        }

        #[test]
        fn history_is_not_serialised() {
            let s = with(&[past(1, 1, "STARBUCKS", 500, "Card", "Beans")]);
            assert!(!serde_json::to_string(&s).unwrap().contains("Beans"));
        }

        #[test]
        fn a_restored_draft_needs_history_again() {
            let s = with(&[past(1, 1, "STARBUCKS", 500, "Card", "Beans")]);
            let json = serde_json::to_string(&s).unwrap();
            let mut restored: ImportSession = serde_json::from_str(&json).unwrap();
            assert_eq!(restored.account(0, Side::To), Filled::Missing);
            restored.set_history(&[past(1, 1, "STARBUCKS", 500, "Card", "Beans")]);
            assert_eq!(
                restored.account(0, Side::To),
                Filled::History("Beans".into())
            );
        }

        #[test]
        fn history_does_not_affect_equality() {
            let mut s = session(BANK);
            let other = s.clone();
            s.set_history(&[past(1, 1, "STARBUCKS", 500, "Card", "Beans")]);
            assert_eq!(s, other);
        }

        #[test]
        fn set_history_replaces_the_previous_index() {
            let mut s = with(&[past(1, 1, "STARBUCKS", 500, "Card", "Beans")]);
            s.set_history(&[]);
            assert_eq!(s.account(0, Side::To), Filled::Missing);
        }

        #[test]
        fn clearing_a_side_falls_back_to_history() {
            let mut s = with(&[past(1, 1, "STARBUCKS", 500, "Card", "Beans")]);
            let mut form = s.row_form(0);
            form.to = "Mine".into();
            s.edit_row(0, &form).unwrap();
            form.to.clear();
            s.edit_row(0, &form).unwrap();
            assert_eq!(s.account(0, Side::To), Filled::History("Beans".into()));
        }

        #[test]
        fn clearing_a_side_without_history_asks_again() {
            let mut s = session(BANK);
            let mut form = s.row_form(0);
            form.to = "Mine".into();
            s.edit_row(0, &form).unwrap();
            form.to.clear();
            s.edit_row(0, &form).unwrap();
            assert_eq!(s.account(0, Side::To), Filled::Missing);
        }

        #[test]
        fn saving_a_form_unchanged_keeps_sides_and_category_from_history() {
            let mut s = with(&[in_category(
                past(1, 1, "STARBUCKS", 500, "Card", "Beans"),
                "Coffee",
            )]);
            let form = s.row_form(0);
            s.edit_row(0, &form).unwrap();
            assert_eq!(
                (s.account(0, Side::To), s.category(0)),
                (
                    Filled::History("Beans".into()),
                    FilledCategory::History("Coffee".into())
                )
            );
        }

        #[test]
        fn editing_the_category_overrides_history() {
            let mut s = with(&[in_category(
                past(1, 1, "STARBUCKS", 500, "Card", "Beans"),
                "Coffee",
            )]);
            let mut form = s.row_form(0);
            form.category = "Treats".into();
            s.edit_row(0, &form).unwrap();
            assert_eq!(s.category(0), FilledCategory::File("Treats".into()));
        }

        #[test]
        fn history_side_loses_a_clash_to_the_default_account() {
            let mut s = session("Date,Description,Amount\n11/3/2026,PAYROLL,10.00\n");
            s.set_default_account("Checking");
            s.set_history(&[past(1, 1, "PAYROLL", 1000, "Checking", "Beans")]);
            assert_eq!(names(&s, 0), [None, Some("Checking".into())]);
        }
    }

    mod field {
        use super::*;

        #[test]
        fn from_header_knows_aliases_ignoring_case() {
            let found: Vec<Option<Field>> = [" Posted Date ", "MEMO", "to account", "Balance"]
                .iter()
                .map(|h| Field::from_header(h))
                .collect();
            assert_eq!(
                found,
                [
                    Some(Field::Date),
                    Some(Field::Description),
                    Some(Field::To),
                    None
                ]
            );
        }

        #[test]
        fn labels_follow_the_order_of_all() {
            let labels: Vec<&str> = Field::ALL.iter().map(|f| f.label()).collect();
            assert_eq!(
                labels,
                ["Date", "Description", "Amount", "Category", "From", "To"]
            );
        }

        #[test]
        fn date_description_and_amount_are_required() {
            let required: Vec<Field> = Field::ALL.into_iter().filter(|f| f.is_required()).collect();
            assert_eq!(required, [Field::Date, Field::Description, Field::Amount]);
        }
    }

    mod column_map {
        use super::*;

        #[test]
        fn set_column_is_returned_by_get() {
            let mut map = ColumnMap::default();
            map.set(Field::Amount, Some(4));
            assert_eq!(map.get(Field::Amount), Some(4));
        }

        #[test]
        fn assigning_a_taken_column_clears_the_other_field() {
            let mut map = ColumnMap::default();
            map.set(Field::From, Some(2));
            map.set(Field::To, Some(2));
            assert_eq!(map.get(Field::From), None);
        }

        #[test]
        fn field_of_names_the_field_using_a_column() {
            let mut map = ColumnMap::default();
            map.set(Field::Category, Some(3));
            assert_eq!(map.field_of(3), Some(Field::Category));
        }

        #[test]
        fn unmapped_column_has_no_field() {
            assert_eq!(ColumnMap::default().field_of(0), None);
        }

        #[test]
        fn clearing_a_field_unmaps_it() {
            let mut map = auto(BANK);
            map.set(Field::Date, None);
            assert_eq!(map.missing_required(), ["Date"]);
        }

        #[test]
        fn empty_map_misses_every_required_field() {
            assert_eq!(
                ColumnMap::default().missing_required(),
                ["Date", "Description", "Amount"]
            );
        }

        #[test]
        fn detected_from_header_names() {
            let map = auto("Amount,Ignored,Memo,Date,To\n");
            let columns = Field::ALL.map(|f| map.get(f));
            assert_eq!(columns, [Some(3), Some(2), Some(0), None, None, Some(4)]);
        }

        #[test]
        fn first_matching_header_wins() {
            assert_eq!(
                auto("Posted Date,Date,Description,Amount\n").get(Field::Date),
                Some(0)
            );
        }
    }

    mod read {
        use super::*;

        const PREAMBLE: &str = "Date,Description,Amount\n\
            Opening statement,,\n\
            Exported by bank,,\n\
            11/3/2026,A,-1\n";

        fn headless(csv: &str) -> CsvTable {
            read_csv(
                csv,
                &CsvOptions {
                    has_header: false,
                    skip_rows: 0,
                },
            )
            .unwrap()
        }

        fn skipping(csv: &str, skip_rows: usize) -> CsvTable {
            read_csv(
                csv,
                &CsvOptions {
                    has_header: true,
                    skip_rows,
                },
            )
            .unwrap()
        }

        #[test]
        fn default_options_have_a_header_and_skip_nothing() {
            assert_eq!(
                CsvOptions::default(),
                CsvOptions {
                    has_header: true,
                    skip_rows: 0
                }
            );
        }

        #[test]
        fn header_names_the_columns() {
            assert_eq!(
                table(BANK).column_names(),
                ["Date", "Description", "Amount", "Balance"]
            );
        }

        #[test]
        fn columns_are_numbered_without_a_header() {
            assert_eq!(
                headless("11/3/2026,A,-1\n").column_names(),
                ["Column 1", "Column 2", "Column 3"]
            );
        }

        #[test]
        fn blank_header_cells_are_numbered() {
            assert_eq!(
                table("Date,,Amount\n").column_names(),
                ["Date", "Column 2", "Amount"]
            );
        }

        #[test]
        fn column_count_is_the_widest_record() {
            assert_eq!(table("Date,Amount\n1,2,3,4\n5\n").column_count(), 4);
        }

        #[test]
        fn names_cover_columns_wider_than_the_header() {
            assert_eq!(
                table("Date,Amount\n1,2,3\n").column_names(),
                ["Date", "Amount", "Column 3"]
            );
        }

        #[test]
        fn without_a_header_the_first_record_is_data() {
            assert_eq!(headless("11/3/2026,A,-1\n").records()[0].line, 1);
        }

        #[test]
        fn without_a_header_nothing_is_detected() {
            assert_eq!(headless(BANK).detect_columns(), ColumnMap::default());
        }

        #[test]
        fn records_keep_trimmed_raw_cells() {
            assert_eq!(
                table(BANK).records()[1].cells,
                ["11/4/2026", "PAYROLL", "1,500.00", "1600.00"]
            );
        }

        #[test]
        fn skip_drops_records_after_the_header() {
            assert_eq!(skipping(PREAMBLE, 2).records()[0].cells[1], "A");
        }

        #[test]
        fn skipped_files_keep_real_line_numbers() {
            assert_eq!(skipping(PREAMBLE, 2).records()[0].line, 4);
        }

        #[test]
        fn skip_without_a_header_drops_leading_records() {
            let t = read_csv(
                PREAMBLE,
                &CsvOptions {
                    has_header: false,
                    skip_rows: 3,
                },
            )
            .unwrap();
            assert_eq!(t.records()[0].line, 4);
        }

        #[test]
        fn skipping_more_than_the_file_leaves_no_records() {
            assert_eq!(skipping(PREAMBLE, 10).records(), []);
        }

        #[test]
        fn blank_records_are_dropped_and_not_counted_by_skip() {
            let t = skipping("Date,Description,Amount\n,,\nJunk,,\n11/3/2026,A,1\n", 1);
            assert_eq!(t.records()[0].line, 4);
        }

        #[test]
        fn line_numbers_count_quoted_line_breaks() {
            let t = table("Date,Description,Amount\n11/3/2026,\"two\nlines\",1\n11/4/2026,B,2\n");
            assert_eq!(t.records()[1].line, 4);
        }

        #[test]
        fn preview_shows_the_first_records() {
            let lines: Vec<usize> = table(BANK).preview(1).iter().map(|r| r.line).collect();
            assert_eq!(lines, [2]);
        }

        #[test]
        fn preview_longer_than_the_file_shows_everything() {
            assert_eq!(table(BANK).preview(10).len(), 2);
        }

        #[test]
        fn strips_byte_order_mark_from_the_header() {
            assert_eq!(
                table("\u{feff}Date,Description,Amount\n").column_names()[0],
                "Date"
            );
        }

        #[test]
        fn empty_file_is_empty() {
            assert_eq!(
                read_csv("", &CsvOptions::default()),
                Err(ImportError::Empty)
            );
        }

        #[test]
        fn blank_header_row_is_empty() {
            assert_eq!(
                read_csv(",,\n11/3/2026,A,1\n", &CsvOptions::default()),
                Err(ImportError::Empty)
            );
        }

        #[test]
        fn headless_file_of_blank_rows_is_empty() {
            assert_eq!(
                read_csv(
                    ",,\n\n",
                    &CsvOptions {
                        has_header: false,
                        skip_rows: 0
                    }
                ),
                Err(ImportError::Empty)
            );
        }
    }

    mod table_session {
        use super::*;

        const MIXED: &str = "Date,Description,Amount\n\
            11/3/2026,A,-1\n\
            13/45/2026,B,abc\n\
            11/5/2026,C,0\n\
            11/6/2026,D,-4\n";

        #[test]
        fn unmapped_required_fields_are_missing_columns() {
            assert_eq!(
                table(BANK).session(&ColumnMap::default()),
                Err(ImportError::MissingColumns(vec![
                    "Date",
                    "Description",
                    "Amount"
                ]))
            );
        }

        #[test]
        fn explicit_mapping_reads_a_headless_file() {
            let t = read_csv(
                "Rent,-500,11/3/2026,Landlord\n",
                &CsvOptions {
                    has_header: false,
                    skip_rows: 0,
                },
            )
            .unwrap();
            let mut map = ColumnMap::default();
            map.set(Field::Description, Some(0));
            map.set(Field::Amount, Some(1));
            map.set(Field::Date, Some(2));
            map.set(Field::To, Some(3));
            assert_eq!(
                t.session(&map).unwrap().rows()[0],
                ImportRow {
                    line: 1,
                    date: date(2026, 11, 3),
                    memo: "Rent".into(),
                    amount: Money::from_cents(-50_000),
                    category: String::new(),
                    from: None,
                    to: Some("Landlord".into()),
                }
            );
        }

        #[test]
        fn mapping_a_column_past_a_short_record_reads_blank() {
            let t = table("Date,Description,Amount,To\n11/3/2026,A,-1\n");
            assert_eq!(t.session(&t.detect_columns()).unwrap().rows()[0].to, None);
        }

        #[test]
        fn good_rows_load_despite_bad_ones() {
            let lines: Vec<usize> = loaded(MIXED).rows().iter().map(|r| r.line).collect();
            assert_eq!(lines, [2, 5]);
        }

        #[test]
        fn bad_rows_keep_their_text_as_typed() {
            assert_eq!(
                loaded(MIXED).bad_rows()[0].form,
                RowForm {
                    date: "13/45/2026".into(),
                    memo: "B".into(),
                    amount: "abc".into(),
                    category: String::new(),
                    from: String::new(),
                    to: String::new(),
                }
            );
        }

        #[test]
        fn bad_rows_name_each_failing_field() {
            assert_eq!(
                loaded(MIXED).bad_rows()[0].problems,
                [
                    RowProblem {
                        field: Field::Date,
                        message: "\"13/45/2026\" is not a date".into()
                    },
                    RowProblem {
                        field: Field::Amount,
                        message: "\"abc\" is not an amount".into()
                    }
                ]
            );
        }

        #[test]
        fn zero_amount_is_an_amount_problem() {
            assert!(loaded(MIXED).bad_rows()[1].has_problem(Field::Amount));
        }

        #[test]
        fn bad_row_reads_as_one_line() {
            assert_eq!(
                loaded(MIXED).bad_rows()[0].to_string(),
                "Row 3: \"13/45/2026\" is not a date; \"abc\" is not an amount"
            );
        }

        #[test]
        fn only_bad_rows_still_make_a_session() {
            assert_eq!(
                loaded("Date,Description,Amount\nx,A,1\n").bad_rows().len(),
                1
            );
        }

        #[test]
        fn header_only_has_no_rows() {
            let t = table("Date,Description,Amount\n");
            assert_eq!(t.session(&t.detect_columns()), Err(ImportError::NoRows));
        }

        #[test]
        fn new_session_has_no_bad_rows() {
            assert_eq!(session(BANK).bad_rows(), []);
        }
    }

    mod bad_rows {
        use super::*;

        const MIXED: &str = "Date,Description,Amount\n\
            11/3/2026,STARBUCKS,-5.40\n\
            soon,PAYROLL,1500\n\
            11/5/2026,RENT,-500\n";

        fn fixed_form() -> RowForm {
            RowForm {
                date: "11/4/2026".into(),
                memo: "PAYROLL".into(),
                amount: "1500".into(),
                ..RowForm::default()
            }
        }

        #[test]
        fn error_counts_rows_not_problems() {
            let err = parse_csv("Date,Description,Amount\nsoon,PAYROLL,abc\n").unwrap_err();
            assert_eq!(err.to_string(), "1 row can't be imported");
        }

        #[test]
        fn fixed_row_joins_the_rows_in_file_order() {
            let mut s = loaded(MIXED);
            s.fix_bad_row(0, &fixed_form()).unwrap();
            let memos: Vec<&str> = s.rows().iter().map(|r| r.memo.as_str()).collect();
            assert_eq!(memos, ["STARBUCKS", "PAYROLL", "RENT"]);
        }

        #[test]
        fn fixing_returns_the_new_row_index() {
            let mut s = loaded(MIXED);
            assert_eq!(s.fix_bad_row(0, &fixed_form()), Ok(1));
        }

        #[test]
        fn fixed_row_leaves_the_bad_rows() {
            let mut s = loaded(MIXED);
            s.fix_bad_row(0, &fixed_form()).unwrap();
            assert_eq!(s.bad_rows(), []);
        }

        #[test]
        fn fixed_row_keeps_its_file_line() {
            let mut s = loaded(MIXED);
            s.fix_bad_row(0, &fixed_form()).unwrap();
            assert_eq!(s.rows()[1].line, 3);
        }

        #[test]
        fn fixed_row_is_asked_about_its_accounts() {
            let mut s = loaded(MIXED);
            s.set_default_account("Checking");
            s.fix_bad_row(0, &fixed_form()).unwrap();
            assert_eq!(s.next_question(), Some((0, Side::To)));
        }

        #[test]
        fn fixed_row_gets_an_answer_slot() {
            let mut s = loaded(MIXED);
            s.set_default_account("Checking");
            s.fix_bad_row(0, &fixed_form()).unwrap();
            assert_eq!(s.account(1, Side::From), Filled::Missing);
        }

        #[test]
        fn accounts_typed_in_a_fix_count_as_named_in_the_file() {
            let mut s = loaded(MIXED);
            let form = RowForm {
                from: " Employer ".into(),
                ..fixed_form()
            };
            s.fix_bad_row(0, &form).unwrap();
            assert_eq!(s.account(1, Side::From), Filled::File("Employer".into()));
        }

        #[test]
        fn failed_fix_reports_the_remaining_problems() {
            let mut s = loaded(MIXED);
            let form = RowForm {
                amount: "0".into(),
                ..fixed_form()
            };
            assert_eq!(
                s.fix_bad_row(0, &form),
                Err(vec![RowProblem {
                    field: Field::Amount,
                    message: "the amount is zero".into()
                }])
            );
        }

        #[test]
        fn failed_fix_keeps_the_newly_typed_text() {
            let mut s = loaded(MIXED);
            let form = RowForm {
                amount: "0".into(),
                ..fixed_form()
            };
            let _ = s.fix_bad_row(0, &form);
            assert_eq!(s.bad_rows()[0].form, form);
        }

        #[test]
        fn failed_fix_updates_the_stored_problems() {
            let mut s = loaded(MIXED);
            let form = RowForm {
                amount: "0".into(),
                ..fixed_form()
            };
            let _ = s.fix_bad_row(0, &form);
            assert!(!s.bad_rows()[0].has_problem(Field::Date));
        }

        #[test]
        fn removed_bad_row_is_gone() {
            let mut s = loaded(MIXED);
            s.remove_bad_row(0);
            assert_eq!(s.bad_rows(), []);
        }

        #[test]
        fn removing_returns_the_bad_row() {
            let mut s = loaded(MIXED);
            assert_eq!(s.remove_bad_row(0).line, 3);
        }

        #[test]
        fn plan_works_once_bad_rows_are_removed() {
            let mut s = loaded(MIXED);
            s.remove_bad_row(0);
            s.set_default_account("Checking");
            s.skip_all();
            assert_eq!(s.plan(&[]).map(|p| p.batch.transactions.len()), Ok(2));
        }

        #[test]
        fn parse_csv_still_refuses_files_with_bad_rows() {
            assert_eq!(parse_csv(MIXED).unwrap_err().rows().len(), 1);
        }
    }

    mod to_csv {
        use super::*;

        const HEADER: &str = "Date,Description,Amount,Category,From,To";

        fn lines(s: &ImportSession) -> Vec<String> {
            s.to_csv().lines().map(str::to_owned).collect()
        }

        #[test]
        fn writes_the_header_first() {
            assert_eq!(lines(&session(BANK))[0], HEADER);
        }

        #[test]
        fn writes_effective_accounts() {
            let mut s = session(BANK);
            s.set_default_account("Checking");
            s.answer(0, Side::To, Answer::Account("Cafe".into()))
                .unwrap();
            assert_eq!(lines(&s)[1], "11/3/2026,STARBUCKS,-5.40,,Checking,Cafe");
        }

        #[test]
        fn skipped_accounts_are_written_as_the_description() {
            let mut s = session(BANK);
            s.set_default_account("Checking");
            s.skip_all();
            assert_eq!(lines(&s)[2], "11/4/2026,PAYROLL,1500.00,,PAYROLL,Checking");
        }

        #[test]
        fn unanswered_accounts_are_blank() {
            assert_eq!(lines(&session(BANK))[1], "11/3/2026,STARBUCKS,-5.40,,,");
        }

        #[test]
        fn bad_rows_are_written_as_typed_in_file_order() {
            let s = loaded("Date,Description,Amount\nsoon,A,-1\n11/4/2026,B,-2\n");
            assert_eq!(lines(&s)[1..], ["soon,A,-1,,,", "11/4/2026,B,-2.00,,,"]);
        }

        #[test]
        fn cells_with_commas_and_quotes_are_quoted() {
            let s = session("Date,Description,Amount\n11/3/2026,\"Say \"\"hi\"\", Bob\",-1\n");
            assert_eq!(lines(&s)[1], "11/3/2026,\"Say \"\"hi\"\", Bob\",-1.00,,,");
        }

        #[test]
        fn rereading_gives_back_the_same_rows_and_accounts() {
            let mut s = loaded(
                "Date,Description,Amount,Category,To\n\
                11/3/2026,\"Cafe, Main St\",-5.40,Coffee,\n\
                11/4/2026,PAYROLL,1500,,\n\
                11/5/2026,Rent,-500,Housing,Landlord\n",
            );
            s.set_default_account("Checking");
            s.answer(0, Side::To, Answer::Account("Cafe".into()))
                .unwrap();
            s.skip_all();
            let again = loaded(&s.to_csv());
            let view = |s: &ImportSession| -> Vec<(NaiveDate, String, Money, String, RowForm)> {
                s.rows()
                    .iter()
                    .enumerate()
                    .map(|(i, r)| {
                        (
                            r.date,
                            r.memo.clone(),
                            r.amount,
                            r.category.clone(),
                            s.row_form(i),
                        )
                    })
                    .collect()
            };
            assert_eq!(view(&again), view(&s));
        }

        #[test]
        fn rereading_keeps_bad_rows_bad_with_their_text() {
            let s = loaded("Date,Description,Amount\nsoon,A,abc\n11/4/2026,B,-2\n");
            assert_eq!(loaded(&s.to_csv()).bad_rows()[0].form, s.bad_rows()[0].form);
        }
    }

    mod same_account {
        use super::*;

        const HEADER: &str = "Date,Description,Amount,From,To\n";

        fn csv(body: &str) -> String {
            format!("{HEADER}{body}")
        }

        // ---- rows named that way in the file ------------------------------

        #[test]
        fn file_row_with_matching_accounts_is_a_bad_row() {
            let s = loaded(&csv(
                "11/3/2026,MOVE,-5.40,Checking,checking \n11/4/2026,OK,-1,A,B\n",
            ));
            assert_eq!((s.rows().len(), s.bad_rows().len()), (1, 1));
        }

        #[test]
        fn bad_row_highlights_from_and_to() {
            let s = loaded(&csv("11/3/2026,MOVE,-5.40,Checking,Checking\n"));
            let bad = &s.bad_rows()[0];
            assert_eq!(
                (bad.has_problem(Field::From), bad.has_problem(Field::To)),
                (true, true)
            );
        }

        #[test]
        fn bad_row_message_names_the_account_once() {
            let s = loaded(&csv("11/3/2026,MOVE,-5.40,Checking,Checking\n"));
            assert_eq!(
                s.bad_rows()[0].to_string(),
                "Row 2: From and To are both \"Checking\""
            );
        }

        #[test]
        fn bad_row_lists_one_error_for_the_pair() {
            let s = loaded(&csv("11/3/2026,MOVE,-5.40,Checking,Checking\n"));
            assert_eq!(s.bad_rows()[0].errors().len(), 1);
        }

        #[test]
        fn same_accounts_block_plan_as_bad_rows() {
            let s = loaded(&csv("11/3/2026,MOVE,-5.40,Checking,Checking\n"));
            assert_eq!(
                s.plan(&[]).unwrap_err().to_string(),
                "1 row can't be imported"
            );
        }

        #[test]
        fn fix_keeps_a_row_with_matching_accounts_bad() {
            let mut s = loaded(&csv("soon,MOVE,-5.40,,\n"));
            let form = RowForm {
                date: "11/3/2026".into(),
                memo: "MOVE".into(),
                amount: "-5.40".into(),
                from: "Checking".into(),
                to: "CHECKING".into(),
                ..RowForm::default()
            };
            let problems = s.fix_bad_row(0, &form).unwrap_err();
            let fields: Vec<Field> = problems.iter().map(|p| p.field).collect();
            assert_eq!(fields, [Field::From, Field::To]);
        }

        // ---- the default account -------------------------------------------

        /// A payment from the file's To account (`Chase`), with From blank:
        /// the default account takes From on negative amounts.
        fn payment() -> ImportSession {
            loaded(&csv("11/3/2026,PAYMENT,-50,,Chase\n"))
        }

        #[test]
        fn default_is_not_used_when_it_matches_the_other_side() {
            let mut s = payment();
            s.set_default_account("chase");
            assert_eq!(s.account(0, Side::From), Filled::Missing);
        }

        #[test]
        fn default_is_used_when_it_differs() {
            let mut s = payment();
            s.set_default_account("Checking");
            assert_eq!(s.account(0, Side::From), Filled::Default("Checking".into()));
        }

        #[test]
        fn blocked_default_question_says_why() {
            let mut s = payment();
            s.set_default_account("Chase");
            assert!(
                s.question(0, Side::From)
                    .ends_with("; the default account \"Chase\" is already its To account")
            );
        }

        #[test]
        fn blocked_default_falls_back_to_an_answer() {
            let mut s = payment();
            s.answer(0, Side::From, Answer::Account("Checking".into()))
                .unwrap();
            s.set_default_account("Chase");
            assert_eq!(s.account(0, Side::From), Filled::Typed("Checking".into()));
        }

        // ---- answers -------------------------------------------------------

        #[test]
        fn answer_matching_the_other_side_is_rejected() {
            let mut s = payment();
            assert_eq!(
                s.answer(0, Side::From, Answer::Account(" CHASE ".into())),
                Err(ValidationError::SameAccount)
            );
        }

        #[test]
        fn rejected_answer_leaves_the_question_open() {
            let mut s = payment();
            let _ = s.answer(0, Side::From, Answer::Account("Chase".into()));
            assert_eq!(s.next_question(), Some((0, Side::From)));
        }

        #[test]
        fn skip_matching_the_other_side_is_rejected() {
            let mut s = loaded(&csv("11/3/2026,Chase,-50,,Chase\n"));
            assert_eq!(
                s.answer(0, Side::From, Answer::Memo),
                Err(ValidationError::SameAccount)
            );
        }

        #[test]
        fn answer_does_not_fill_alike_rows_it_would_clash_with() {
            let mut s = loaded(&csv(
                "11/3/2026,COFFEE,-3,,Cafe\n11/4/2026,COFFEE,-3,,Bank\n",
            ));
            s.answer(0, Side::From, Answer::Account("Bank".into()))
                .unwrap();
            assert_eq!(s.account(1, Side::From), Filled::Missing);
        }

        #[test]
        fn answer_still_fills_alike_rows_without_a_clash() {
            let mut s = loaded(&csv(
                "11/3/2026,COFFEE,-3,,Cafe\n11/4/2026,COFFEE,-3,,Bank\n",
            ));
            s.answer(1, Side::From, Answer::Account("Wallet".into()))
                .unwrap();
            assert_eq!(s.account(0, Side::From), Filled::Typed("Wallet".into()));
        }

        // ---- skip all ------------------------------------------------------

        #[test]
        fn skip_all_does_not_use_a_description_matching_the_other_side() {
            let mut s = loaded(&csv("11/3/2026,Chase,-50,,Chase\n"));
            s.skip_all();
            assert_eq!(s.account(0, Side::From), Filled::Missing);
        }

        #[test]
        fn skip_all_fills_only_one_side_of_a_row_with_neither() {
            let mut s = loaded(&csv("11/3/2026,COFFEE,-3,,\n"));
            s.skip_all();
            assert_eq!(
                [Side::From, Side::To].map(|side| s.account(0, side)),
                [Filled::Memo("COFFEE".into()), Filled::Missing]
            );
        }

        // ---- editing a row --------------------------------------------------

        #[test]
        fn edit_to_matching_accounts_is_rejected() {
            let mut s = loaded(&csv("11/3/2026,MOVE,-5,A,B\n"));
            let mut form = s.row_form(0);
            form.to = "a".into();
            assert_eq!(
                s.edit_row(0, &form).map_err(|e| e.message),
                Err("From and To are both \"A\"".to_owned())
            );
        }

        #[test]
        fn rejected_edit_leaves_the_row_unchanged() {
            let mut s = loaded(&csv("11/3/2026,MOVE,-5,A,B\n"));
            let mut form = s.row_form(0);
            form.memo = "CHANGED".into();
            form.to = "A".into();
            let _ = s.edit_row(0, &form);
            assert_eq!(s.row_form(0).memo, "MOVE");
        }

        // ---- the invariant ---------------------------------------------------

        #[test]
        fn renaming_a_skipped_description_onto_the_other_side_reopens_it() {
            let mut s = loaded(&csv("11/3/2026,COFFEE,-3,,Cafe\n"));
            s.answer(0, Side::From, Answer::Memo).unwrap();
            let rename = DescriptionRename {
                pattern: "COFFEE".into(),
                description: "Cafe".into(),
            };
            s.rename_memos(&rename).unwrap();
            assert_eq!(s.account(0, Side::From), Filled::Missing);
        }
    }

    mod draft {
        use super::*;

        const FILE: &str = "Date,Description,Amount\n\
            11/3/2026,STARBUCKS,-5.40\n\
            soon,PAYROLL,1500\n\
            11/5/2026,RENT,-500\n";

        fn draft() -> ImportDraft {
            let t = table(FILE);
            let columns = t.detect_columns();
            let mut s = t.session(&columns).unwrap();
            s.set_default_account("Checking");
            s.answer(0, Side::To, Answer::Account("Cafe".into()))
                .unwrap();
            s.answer(1, Side::To, Answer::Memo).unwrap();
            ImportDraft::new("bank.csv", FILE, CsvOptions::default(), columns, Some(s))
        }

        #[test]
        fn restored_message_shows_only_the_file_name_of_a_windows_path() {
            let d = ImportDraft::new(
                r"C:\Users\me\bank.csv",
                FILE,
                CsvOptions::default(),
                auto(FILE),
                None,
            );
            assert_eq!(
                d.restored_message(),
                "Restored unfinished import of \"bank.csv\""
            );
        }

        #[test]
        fn restored_message_shows_only_the_file_name_of_a_unix_path() {
            let d = ImportDraft::new(
                "/home/me/bank.csv",
                FILE,
                CsvOptions::default(),
                auto(FILE),
                None,
            );
            assert_eq!(
                d.restored_message(),
                "Restored unfinished import of \"bank.csv\""
            );
        }

        #[test]
        fn round_trips_through_json() {
            let d = draft();
            assert_eq!(ImportDraft::from_json(&d.to_json()), Ok(d));
        }

        #[test]
        fn draft_without_a_session_round_trips() {
            let d = ImportDraft::new("bank.csv", FILE, CsvOptions::default(), auto(FILE), None);
            assert_eq!(ImportDraft::from_json(&d.to_json()), Ok(d));
        }

        #[test]
        fn records_the_current_version() {
            assert_eq!(draft().version, ImportDraft::VERSION);
        }

        #[test]
        fn json_carries_the_version() {
            let json: serde_json::Value = serde_json::from_str(&draft().to_json()).unwrap();
            assert_eq!(json["version"], 1);
        }

        #[test]
        fn newer_version_is_refused() {
            let json = draft().to_json().replace("\"version\":1", "\"version\":2");
            assert_eq!(
                ImportDraft::from_json(&json),
                Err(DraftError::NewerVersion(2))
            );
        }

        #[test]
        fn unknown_older_version_is_refused() {
            let json = draft().to_json().replace("\"version\":1", "\"version\":0");
            assert_eq!(
                ImportDraft::from_json(&json),
                Err(DraftError::UnknownVersion(0))
            );
        }

        #[test]
        fn newer_version_message_explains() {
            assert_eq!(
                DraftError::NewerVersion(2).to_string(),
                "the unfinished import was saved by a newer version of the app (format 2)"
            );
        }

        #[test]
        fn corrupt_json_is_an_error() {
            assert!(matches!(
                ImportDraft::from_json("{\"version\":1,"),
                Err(DraftError::Corrupt(_))
            ));
        }

        #[test]
        fn missing_version_is_corrupt() {
            assert!(matches!(
                ImportDraft::from_json("{}"),
                Err(DraftError::Corrupt(_))
            ));
        }

        #[test]
        fn mismatched_answers_are_corrupt_not_a_panic() {
            let json = draft()
                .to_json()
                .replace("\"answers\":[", "\"answers\":[[null,null],");
            assert!(matches!(
                ImportDraft::from_json(&json),
                Err(DraftError::Corrupt(_))
            ));
        }

        #[test]
        fn table_rereads_the_source_with_the_saved_options() {
            assert_eq!(draft().table().map(|t| t.records().len()), Ok(3));
        }

        #[test]
        fn restored_message_counts_rows_and_bad_rows() {
            assert_eq!(
                draft().restored_message(),
                "Restored unfinished import of \"bank.csv\" (3 rows, 1 needs fixing)"
            );
        }

        #[test]
        fn restored_message_without_bad_rows_only_counts_rows() {
            let mut d = draft();
            if let Some(s) = d.session.as_mut() {
                s.remove_bad_row(0);
            }
            assert_eq!(
                d.restored_message(),
                "Restored unfinished import of \"bank.csv\" (2 rows)"
            );
        }

        #[test]
        fn restored_message_before_choosing_columns_has_no_counts() {
            let d = ImportDraft::new("bank.csv", FILE, CsvOptions::default(), auto(FILE), None);
            assert_eq!(
                d.restored_message(),
                "Restored unfinished import of \"bank.csv\""
            );
        }

        #[test]
        fn exported_message_names_the_file() {
            assert_eq!(
                import_exported(3, "copy.csv"),
                "Saved 3 rows of the unfinished import to \"copy.csv\""
            );
        }
    }
}
