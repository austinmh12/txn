//! The Import page's state as plain Rust: the chosen file, how it is read
//! (header, skipped rows), the column mapping and, once rows are loaded, the
//! [`ImportSession`]. The gpui view in [`crate::ui::import_page`] only draws
//! this and forwards the user's actions.

use txn_core::Transaction;
use txn_core::bulk::AmountRule;
use txn_core::import::{
    ColumnMap, CsvOptions, CsvTable, Field, ImportDraft, ImportError, ImportSession, read_csv,
};
use txn_core::import_profiles::ImportProfile;
use txn_core::messages::capitalise;

/// How many records the mapping step previews.
pub const PREVIEW_ROWS: usize = 5;

/// A change to how the file is read. With rows loaded, applying one reloads
/// them and loses row edits, so the page asks first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OptionChange {
    /// Whether the first row is a header.
    Header(bool),
    /// How many rows after the header to skip.
    Skip(usize),
    /// Which column fills a field (`None` unmaps it).
    Column(Field, Option<usize>),
}

/// An import in progress.
#[derive(Debug, Clone)]
pub struct ImportFlow {
    file_name: String,
    source: String,
    options: CsvOptions,
    columns: ColumnMap,
    table: Result<CsvTable, ImportError>,
    session: Option<ImportSession>,
}

impl ImportFlow {
    /// Starts importing `source` (the text of the file called `file_name`)
    /// with the default options and the columns its header suggests.
    ///
    /// # Errors
    ///
    /// As [`read_csv`], when the file is not CSV or is empty.
    pub fn open(file_name: &str, source: &str) -> Result<Self, ImportError> {
        let options = CsvOptions::default();
        let table = read_csv(source, &options)?;
        let columns = table.detect_columns();
        Ok(Self {
            file_name: file_name.to_owned(),
            source: source.to_owned(),
            options,
            columns,
            table: Ok(table),
            session: None,
        })
    }

    /// Resumes a saved draft exactly as it was, filling blank accounts and
    /// categories from `history` (drafts don't keep it).
    pub fn from_draft(draft: ImportDraft, history: &[Transaction]) -> Self {
        let table = draft.table();
        let mut session = draft.session;
        if let Some(session) = &mut session {
            session.set_history(history);
        }
        Self {
            file_name: draft.file_name,
            source: draft.source,
            options: draft.options,
            columns: draft.columns,
            table,
            session,
        }
    }

    /// The state to save so it can be resumed.
    pub fn to_draft(&self) -> ImportDraft {
        ImportDraft::new(
            &self.file_name,
            &self.source,
            self.options,
            self.columns,
            self.session.clone(),
        )
    }

    /// Name of the file being imported.
    pub fn file_name(&self) -> &str {
        &self.file_name
    }

    /// How the file is read.
    pub const fn options(&self) -> CsvOptions {
        self.options
    }

    /// The column mapping.
    pub const fn columns(&self) -> ColumnMap {
        self.columns
    }

    /// The file as read with the current options, or why it cannot be.
    pub fn table(&self) -> Result<&CsvTable, &ImportError> {
        self.table.as_ref()
    }

    /// The column names to choose from; empty when the file cannot be read.
    pub fn column_names(&self) -> Vec<String> {
        self.table
            .as_ref()
            .map(CsvTable::column_names)
            .unwrap_or_default()
    }

    /// The loaded rows, once [`ImportFlow::load_rows`] succeeded.
    pub const fn session(&self) -> Option<&ImportSession> {
        self.session.as_ref()
    }

    /// The loaded rows, for answering, editing and fixing them.
    pub const fn session_mut(&mut self) -> Option<&mut ImportSession> {
        self.session.as_mut()
    }

    /// Whether applying `change` would change anything.
    pub fn changes(&self, change: OptionChange) -> bool {
        match change {
            OptionChange::Header(on) => on != self.options.has_header,
            OptionChange::Skip(rows) => rows != self.options.skip_rows,
            OptionChange::Column(field, column) => column != self.columns.get(field),
        }
    }

    /// Whether applying `change` would throw away loaded rows (and so needs
    /// the user's confirmation).
    pub fn would_reload(&self, change: OptionChange) -> bool {
        self.session.is_some() && self.changes(change)
    }

    /// Applies `change`, re-reading the file. Turning the header on
    /// re-detects the columns; turning it off keeps them. If rows were
    /// loaded, they are loaded again with `default_account`.
    ///
    /// # Errors
    ///
    /// Why the rows could not be loaded again; they are then unloaded.
    pub fn apply(
        &mut self,
        change: OptionChange,
        default_account: &str,
        history: &[Transaction],
    ) -> Result<(), ImportError> {
        if !self.changes(change) {
            return Ok(());
        }
        match change {
            OptionChange::Header(on) => self.options.has_header = on,
            OptionChange::Skip(rows) => self.options.skip_rows = rows,
            OptionChange::Column(field, column) => self.columns.set(field, column),
        }
        if !matches!(change, OptionChange::Column(..)) {
            self.table = read_csv(&self.source, &self.options);
        }
        if change == OptionChange::Header(true)
            && let Ok(table) = &self.table
        {
            self.columns = table.detect_columns();
        }
        if self.session.is_some() {
            self.load_rows(default_account, history)
        } else {
            Ok(())
        }
    }

    /// Reads the rows through the column mapping into a new session whose
    /// default account is `default_account`.
    ///
    /// # Errors
    ///
    /// The file's read error, [`ImportError::MissingColumns`] or
    /// [`ImportError::NoRows`]; any loaded rows are then unloaded.
    pub fn load_rows(
        &mut self,
        default_account: &str,
        history: &[Transaction],
    ) -> Result<(), ImportError> {
        let loaded = self
            .table
            .clone()
            .and_then(|table| table.session(&self.columns));
        match loaded {
            Ok(mut session) => {
                session.set_default_account(default_account);
                session.set_history(history);
                self.session = Some(session);
                Ok(())
            }
            Err(error) => {
                self.session = None;
                Err(error)
            }
        }
    }

    /// Reads the file with `profile`: its options, its columns fitted to the
    /// file, and, when every mapped column is there, loads the rows with its
    /// default account. Returns the status ([`ImportProfile::applied_message`]).
    ///
    /// # Errors
    ///
    /// Why the rows could not be loaded: the file's read error, a column the
    /// file lacks ([`messages::profile_columns_missing`](txn_core::messages::profile_columns_missing)),
    /// or [`ImportError`]'s text; any loaded rows are then unloaded.
    pub fn apply_profile(
        &mut self,
        profile: &ImportProfile,
        history: &[Transaction],
    ) -> Result<String, String> {
        self.options = profile.options;
        self.session = None;
        self.table = read_csv(&self.source, &self.options);
        let table = self
            .table
            .as_ref()
            .map_err(|e| capitalise(&e.to_string()))?;
        let (columns, fits) = profile.columns_for(table.column_count());
        self.columns = columns;
        let message = profile.applied_message(&self.file_name, fits);
        if !fits {
            return Err(message);
        }
        self.load_rows(&profile.default_account, history)
            .map_err(|e| capitalise(&e.to_string()))?;
        Ok(message)
    }

    /// Refreshes the history blank accounts and categories are filled from
    /// after a sync.
    pub fn set_history(&mut self, history: &[Transaction]) {
        if let Some(session) = &mut self.session {
            session.set_history(history);
        }
    }

    /// Uses `rule` (the user's "match the amount too" words) for the loaded
    /// rows; drafts don't keep it, so call this after loading or resuming.
    pub fn set_amount_rule(&mut self, rule: &AmountRule) {
        if let Some(session) = &mut self.session {
            session.set_amount_rule(rule.clone());
        }
    }

    /// The text to save as a copy, and how many rows it holds: the session's
    /// CSV once rows are loaded, else the original file and its data rows.
    pub fn export(&self) -> (String, usize) {
        match &self.session {
            Some(session) => (
                session.to_csv(),
                session.rows().len() + session.bad_rows().len(),
            ),
            None => (
                self.source.clone(),
                self.table.as_ref().map_or(0, |t| t.records().len()),
            ),
        }
    }
}

/// Reads the "Skip rows" input: blank is 0.
///
/// # Errors
///
/// A message for anything but a whole number of rows.
pub fn parse_skip(text: &str) -> Result<usize, String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(0);
    }
    text.parse()
        .map_err(|_| "Skip rows must be a whole number".to_owned())
}

#[cfg(test)]
mod tests {
    use txn_core::import::{Filled, RowForm, Side};

    use super::*;

    const BANK: &str = "Date,Description,Amount,Balance\n\
        11/3/2026,STARBUCKS,-5.40,100.00\n\
        11/4/2026,PAYROLL,1500.00,1600.00\n";

    /// A bank file with odd headers and a preamble row.
    const ODD: &str = "When,What,How much\n\
        Opening balance,,\n\
        11/3/2026,STARBUCKS,-5.40\n";

    fn open(text: &str) -> ImportFlow {
        ImportFlow::open("bank.csv", text).unwrap()
    }

    fn loaded(text: &str) -> ImportFlow {
        let mut flow = open(text);
        flow.load_rows("", &[]).unwrap();
        flow
    }

    mod amount_rule {
        use super::*;

        #[test]
        fn is_given_to_the_loaded_rows() {
            let rule = AmountRule::new(&["Venmo"]);
            let mut flow = loaded(BANK);
            flow.set_amount_rule(&rule);
            assert_eq!(flow.session().map(ImportSession::amount_rule), Some(&rule));
        }

        #[test]
        fn without_rows_does_nothing() {
            let mut flow = open(BANK);
            flow.set_amount_rule(&AmountRule::new(&["Venmo"]));
            assert!(flow.session().is_none());
        }
    }

    mod open {
        use super::*;

        #[test]
        fn detects_columns_from_the_header() {
            assert_eq!(open(BANK).columns().get(Field::Amount), Some(2));
        }

        #[test]
        fn starts_without_rows() {
            assert!(open(BANK).session().is_none());
        }

        #[test]
        fn empty_file_is_an_error() {
            assert_eq!(
                ImportFlow::open("x.csv", "").unwrap_err(),
                ImportError::Empty
            );
        }

        #[test]
        fn lists_column_names() {
            assert_eq!(
                open(BANK).column_names(),
                ["Date", "Description", "Amount", "Balance"]
            );
        }
    }

    mod options {
        use super::*;

        #[test]
        fn header_off_keeps_the_mapping() {
            let mut flow = open(BANK);
            flow.apply(OptionChange::Header(false), "", &[]).unwrap();
            assert_eq!(flow.columns(), open(BANK).columns());
        }

        #[test]
        fn header_off_names_columns_by_number() {
            let mut flow = open(BANK);
            flow.apply(OptionChange::Header(false), "", &[]).unwrap();
            assert_eq!(flow.column_names()[0], "Column 1");
        }

        #[test]
        fn header_on_redetects_the_mapping() {
            let mut flow = open(BANK);
            flow.apply(OptionChange::Header(false), "", &[]).unwrap();
            flow.apply(OptionChange::Column(Field::Date, None), "", &[])
                .unwrap();
            flow.apply(OptionChange::Header(true), "", &[]).unwrap();
            assert_eq!(flow.columns().get(Field::Date), Some(0));
        }

        #[test]
        fn skip_drops_rows_after_the_header() {
            let mut flow = open(ODD);
            flow.apply(OptionChange::Skip(1), "", &[]).unwrap();
            let first = flow.table().map(|t| t.records()[0].cell(1).to_owned());
            assert_eq!(first.as_deref(), Ok("STARBUCKS"));
        }

        #[test]
        fn column_change_updates_the_mapping() {
            let mut flow = open(ODD);
            flow.apply(OptionChange::Column(Field::Amount, Some(2)), "", &[])
                .unwrap();
            assert_eq!(flow.columns().get(Field::Amount), Some(2));
        }

        #[test]
        fn same_value_changes_nothing() {
            assert!(!open(BANK).changes(OptionChange::Skip(0)));
        }

        #[test]
        fn new_value_changes_something() {
            assert!(open(BANK).changes(OptionChange::Header(false)));
        }

        #[test]
        fn mapping_the_same_column_changes_nothing() {
            assert!(!open(BANK).changes(OptionChange::Column(Field::Date, Some(0))));
        }

        #[test]
        fn without_rows_a_change_needs_no_reload() {
            assert!(!open(BANK).would_reload(OptionChange::Skip(1)));
        }

        #[test]
        fn with_rows_a_change_needs_a_reload() {
            assert!(loaded(BANK).would_reload(OptionChange::Skip(1)));
        }

        #[test]
        fn with_rows_a_no_op_needs_no_reload() {
            assert!(!loaded(BANK).would_reload(OptionChange::Skip(0)));
        }

        #[test]
        fn applying_with_rows_reloads_them() {
            let mut flow = loaded(BANK);
            flow.apply(OptionChange::Skip(1), "", &[]).unwrap();
            assert_eq!(flow.session().map(|s| s.rows().len()), Some(1));
        }

        #[test]
        fn reload_loses_answers() {
            let mut flow = loaded(BANK);
            if let Some(session) = flow.session_mut() {
                session.skip_all();
            }
            flow.apply(OptionChange::Skip(1), "", &[]).unwrap();
            assert_eq!(flow.session().map(ImportSession::missing_count), Some(2));
        }

        #[test]
        fn reload_keeps_the_default_account() {
            let mut flow = loaded(BANK);
            flow.apply(OptionChange::Skip(1), "Checking", &[]).unwrap();
            assert_eq!(
                flow.session().map(ImportSession::default_account),
                Some("Checking")
            );
        }

        #[test]
        fn failed_reload_unloads_the_rows() {
            let mut flow = loaded(BANK);
            let result = flow.apply(OptionChange::Column(Field::Date, None), "", &[]);
            assert_eq!(
                (result, flow.session().is_none()),
                (Err(ImportError::MissingColumns(vec!["Date"])), true)
            );
        }
    }

    /// Earlier transactions that fill blank accounts.
    mod history {
        use super::*;
        use crate::fixtures::{account, date, txn};

        fn earlier() -> Vec<Transaction> {
            let mut starbucks = txn(
                1,
                date(2026, 10, 1),
                400,
                &account(1, "Card", true),
                &account(2, "Beans", false),
            );
            starbucks.memo = "STARBUCKS".into();
            vec![starbucks]
        }

        fn to_side(flow: &ImportFlow) -> Option<Filled> {
            flow.session().map(|s| s.account(0, Side::To))
        }

        #[test]
        fn loading_rows_fills_from_history() {
            let mut flow = open(BANK);
            flow.load_rows("", &earlier()).unwrap();
            assert_eq!(to_side(&flow), Some(Filled::History("Beans".into())));
        }

        #[test]
        fn restoring_a_draft_fills_from_history() {
            let flow = loaded(BANK);
            let restored = ImportFlow::from_draft(flow.to_draft(), &earlier());
            assert_eq!(to_side(&restored), Some(Filled::History("Beans".into())));
        }

        #[test]
        fn a_sync_refreshes_history() {
            let mut flow = loaded(BANK);
            flow.set_history(&earlier());
            assert_eq!(to_side(&flow), Some(Filled::History("Beans".into())));
        }
    }

    mod load_rows {
        use super::*;

        #[test]
        fn starts_a_session_with_the_default_account() {
            let mut flow = open(BANK);
            flow.load_rows("Checking", &[]).unwrap();
            assert_eq!(
                flow.session().map(|s| s.account(0, Side::From)),
                Some(Filled::Default("Checking".into()))
            );
        }

        #[test]
        fn missing_columns_are_an_error() {
            assert_eq!(
                open(ODD).load_rows("", &[]),
                Err(ImportError::MissingColumns(vec![
                    "Date",
                    "Description",
                    "Amount"
                ]))
            );
        }

        #[test]
        fn no_rows_is_an_error() {
            let mut flow = open(BANK);
            flow.apply(OptionChange::Skip(5), "", &[]).unwrap();
            assert_eq!(flow.load_rows("", &[]), Err(ImportError::NoRows));
        }

        #[test]
        fn unreadable_rows_become_bad_rows() {
            let mut flow = open("Date,Description,Amount\nsoon,Coffee,abc\n");
            flow.load_rows("", &[]).unwrap();
            assert_eq!(flow.session().map(|s| s.bad_rows().len()), Some(1));
        }
    }

    mod drafts {
        use super::*;

        #[test]
        fn round_trip_keeps_options_and_mapping() {
            let mut flow = open(ODD);
            flow.apply(OptionChange::Skip(1), "", &[]).unwrap();
            flow.apply(OptionChange::Column(Field::Date, Some(0)), "", &[])
                .unwrap();
            let restored = ImportFlow::from_draft(flow.to_draft(), &[]);
            assert_eq!(
                (restored.options(), restored.columns()),
                (flow.options(), flow.columns())
            );
        }

        #[test]
        fn round_trip_keeps_the_session() {
            let mut flow = loaded("Date,Description,Amount\nsoon,Coffee,abc\n11/3/2026,Tea,-2\n");
            if let Some(session) = flow.session_mut() {
                session.set_default_account("Checking");
            }
            let restored = ImportFlow::from_draft(flow.to_draft(), &[]);
            assert_eq!(restored.session(), flow.session());
        }

        #[test]
        fn round_trip_rereads_the_table() {
            let restored = ImportFlow::from_draft(open(BANK).to_draft(), &[]);
            assert_eq!(restored.table().map(CsvTable::column_count), Ok(4));
        }

        #[test]
        fn draft_names_the_file() {
            assert_eq!(open(BANK).to_draft().file_name, "bank.csv");
        }
    }

    mod export {
        use super::*;

        #[test]
        fn before_loading_is_the_original_file() {
            assert_eq!(open(BANK).export(), (BANK.to_owned(), 2));
        }

        #[test]
        fn after_loading_is_the_session_csv() {
            let flow = loaded(BANK);
            let csv = flow.session().map(ImportSession::to_csv).unwrap();
            assert_eq!(flow.export(), (csv, 2));
        }

        #[test]
        fn counts_bad_rows_too() {
            let mut flow = loaded("Date,Description,Amount\nsoon,Coffee,abc\n11/3/2026,Tea,-2\n");
            if let Some(session) = flow.session_mut() {
                let form = RowForm {
                    date: "later".into(),
                    ..RowForm::default()
                };
                let _ = session.fix_bad_row(0, &form);
            }
            assert_eq!(flow.export().1, 2);
        }
    }

    mod skip {
        use super::*;

        #[test]
        fn blank_is_zero() {
            assert_eq!(parse_skip("  "), Ok(0));
        }

        #[test]
        fn reads_a_number() {
            assert_eq!(parse_skip(" 3 "), Ok(3));
        }

        #[test]
        fn rejects_text() {
            assert_eq!(
                parse_skip("two"),
                Err("Skip rows must be a whole number".to_owned())
            );
        }

        #[test]
        fn rejects_negative() {
            assert!(parse_skip("-1").is_err());
        }
    }

    mod profiles {
        use txn_core::{ImportProfileId, messages};

        use super::*;

        fn chase() -> ImportProfile {
            let mut columns = ColumnMap::default();
            columns.set(Field::Date, Some(0));
            columns.set(Field::Description, Some(1));
            columns.set(Field::Amount, Some(2));
            ImportProfile {
                id: ImportProfileId(3),
                name: "Chase".into(),
                options: CsvOptions {
                    has_header: true,
                    skip_rows: 1,
                },
                columns,
                default_account: "Checking".into(),
            }
        }

        const CHASE_FILE: &str = "When,What,How much\n\
            Account 1234,,\n\
            11/3/2026,STARBUCKS,-5.40\n";

        #[test]
        fn reads_the_file_its_way_and_loads_the_rows() {
            let mut flow = ImportFlow::open("bank.csv", CHASE_FILE).unwrap();
            let status = flow.apply_profile(&chase(), &[]);
            assert_eq!(
                (
                    status,
                    flow.options().skip_rows,
                    flow.session()
                        .map(|s| (s.rows().len(), s.default_account().to_owned()))
                ),
                (
                    Ok(messages::profile_applied("Chase", "bank.csv")),
                    1,
                    Some((1, "Checking".to_owned()))
                )
            );
        }

        #[test]
        fn columns_the_file_lacks_are_an_error_and_unloaded() {
            let mut flow = ImportFlow::open("bank.csv", "A,B\n1,2\n").unwrap();
            assert_eq!(
                (flow.apply_profile(&chase(), &[]), flow.session().is_none()),
                (
                    Err(messages::profile_columns_missing("Chase", "bank.csv")),
                    true
                )
            );
        }
    }
}
