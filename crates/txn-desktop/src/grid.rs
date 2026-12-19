//! Window-independent table models for the Accounts, Lookahead and
//! Transactions pages.
//!
//! The gpui table delegate only draws a [`Grid`]; everything about which
//! columns and cells exist is decided (and unit tested) here.

use txn_core::LowBalanceLimit;
use txn_core::lookahead::Lookahead;
use txn_core::{
    BalanceRow, BalanceSheet, Money, SortColumn, Tone, Transaction, TransactionView, account_cell,
    format_date,
};

/// Horizontal alignment of a column's cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    /// Text columns.
    Left,
    /// Money columns.
    Right,
}

/// A column header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GridColumn {
    /// Header text, including any sort indicator.
    pub name: String,
    /// Width in pixels.
    pub width: u16,
    /// Cell alignment.
    pub align: Align,
    /// Stays in view at the left edge while the other columns scroll sideways.
    pub sticky: bool,
}

/// One cell's text and colour.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GridCell {
    /// Displayed text.
    pub text: String,
    /// Background tone; `None` for plain cells.
    pub tone: Option<Tone>,
    /// Below the account's low-balance limit (Lookahead): drawn in the Bad
    /// colour and bold, whatever the tone.
    pub low: bool,
}

impl GridCell {
    fn text(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            tone: None,
            low: false,
        }
    }

    fn money(amount: Money) -> Self {
        Self {
            text: amount.to_string(),
            tone: Some(amount.tone()),
            low: false,
        }
    }
}

/// One table row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GridRow {
    /// Id of the record the row shows (transaction id), or 0 when rows are not records.
    pub id: i64,
    /// Cells in column order.
    pub cells: Vec<GridCell>,
}

/// Columns and rows of a table.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Grid {
    /// Column headers.
    pub columns: Vec<GridColumn>,
    /// Rows in display order.
    pub rows: Vec<GridRow>,
}

/// Header text of a transactions-table column: its label, plus ▲/▼ when the
/// table is sorted by it.
pub fn header_label(view: &TransactionView, column: SortColumn) -> String {
    if view.sort == column {
        format!("{} {}", column.label(), view.direction.indicator())
    } else {
        column.label().to_owned()
    }
}

/// Width and alignment of a transactions-table column.
fn transaction_column_layout(column: SortColumn) -> (u16, Align) {
    match column {
        SortColumn::Date => (110, Align::Left),
        SortColumn::Memo => (240, Align::Left),
        SortColumn::Amount => (110, Align::Right),
        SortColumn::Category => (140, Align::Left),
        SortColumn::From | SortColumn::To => (170, Align::Left),
    }
}

/// The text of one transactions-table cell.
fn transaction_cell(txn: &Transaction, column: SortColumn) -> GridCell {
    GridCell::text(match column {
        SortColumn::Date => format_date(txn.date),
        SortColumn::Memo => txn.memo.clone(),
        SortColumn::Amount => txn.amount.to_string(),
        SortColumn::Category => txn.category.name.clone(),
        SortColumn::From => account_cell(&txn.from.name, txn.from_cleared),
        SortColumn::To => account_cell(&txn.to.name, txn.to_cleared),
    })
}

/// The Transactions page table: filtered and sorted rows with
/// Date | Description | Amount | Category | From | To columns.
pub fn transaction_grid(view: &TransactionView, transactions: &[Transaction]) -> Grid {
    let columns = SortColumn::ALL
        .iter()
        .map(|&column| {
            let (width, align) = transaction_column_layout(column);
            GridColumn {
                name: header_label(view, column),
                width,
                align,
                sticky: false,
            }
        })
        .collect();
    let rows = view
        .apply(transactions)
        .into_iter()
        .map(|txn| GridRow {
            id: txn.id.0,
            cells: SortColumn::ALL
                .iter()
                .map(|&column| transaction_cell(txn, column))
                .collect(),
        })
        .collect();
    Grid { columns, rows }
}

/// Width of a balance column: room for its header (about 8px per
/// character plus padding), between 120 and 320 pixels.
fn money_column_width(name: &str) -> u16 {
    let chars = u16::try_from(name.chars().count()).unwrap_or(u16::MAX);
    chars.saturating_mul(8).saturating_add(32).clamp(120, 320)
}

/// A right-aligned balance column headed `name`.
fn money_column(name: &str) -> GridColumn {
    GridColumn {
        name: name.to_owned(),
        width: money_column_width(name),
        align: Align::Right,
        sticky: false,
    }
}

/// The left-aligned Date column of the balance grids, kept in view while the
/// account columns scroll sideways.
fn date_column() -> GridColumn {
    GridColumn {
        name: "Date".to_owned(),
        width: 110,
        align: Align::Left,
        sticky: true,
    }
}

/// A balance-grid row: the date, then each balance coloured by its tone.
fn balance_row(row: &BalanceRow, total: Option<Money>) -> GridRow {
    GridRow {
        id: 0,
        cells: std::iter::once(GridCell::text(format_date(row.date)))
            .chain(row.balances.iter().copied().map(GridCell::money))
            .chain(total.map(GridCell::money))
            .collect(),
    }
}

/// The Accounts page grid: Date, one column per account in the sheet, and Total.
pub fn balance_grid(sheet: &BalanceSheet) -> Grid {
    let columns = std::iter::once(date_column())
        .chain(sheet.accounts.iter().map(|a| money_column(&a.name)))
        .chain(std::iter::once(money_column("Total")))
        .collect();
    let rows = sheet
        .rows
        .iter()
        .map(|row| balance_row(row, Some(row.total)))
        .collect();
    Grid { columns, rows }
}

/// The Lookahead page grid: Date and one column per tracked account (no
/// Total), one row per day from today, oldest first.
///
/// Balance cells below the account's low-balance limit are marked `low`
/// ([`Lookahead::is_low`]).
pub fn lookahead_grid(lookahead: &Lookahead, limits: &[LowBalanceLimit]) -> Grid {
    let columns = std::iter::once(date_column())
        .chain(lookahead.accounts.iter().map(|a| money_column(&a.name)))
        .collect();
    let rows = lookahead
        .rows
        .iter()
        .enumerate()
        .map(|(r, row)| {
            let mut grid_row = balance_row(row, None);
            for (c, cell) in grid_row.cells.iter_mut().skip(1).enumerate() {
                cell.low = lookahead.is_low(r, c, limits);
            }
            grid_row
        })
        .collect();
    Grid { columns, rows }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{account, date, txn};
    use txn_core::{Account, SortDirection};

    fn names(grid: &Grid) -> Vec<&str> {
        grid.columns.iter().map(|c| c.name.as_str()).collect()
    }

    fn texts(row: &GridRow) -> Vec<&str> {
        row.cells.iter().map(|c| c.text.as_str()).collect()
    }

    mod header_label {
        use super::*;

        #[test]
        fn marks_default_date_column_descending() {
            let view = TransactionView::default();
            assert_eq!(header_label(&view, SortColumn::Date), "Date ▼");
        }

        #[test]
        fn leaves_unsorted_column_plain() {
            let view = TransactionView::default();
            assert_eq!(header_label(&view, SortColumn::Memo), "Description");
        }

        #[test]
        fn marks_ascending_sort() {
            let view = TransactionView {
                sort: SortColumn::Amount,
                direction: SortDirection::Ascending,
                ..TransactionView::default()
            };
            assert_eq!(header_label(&view, SortColumn::Amount), "Amount ▲");
        }
    }

    mod transaction_grid {
        use super::*;

        fn sample() -> Vec<Transaction> {
            let checking = account(1, "Checking", true);
            let grid = account(2, "Nat Grid", false);
            vec![
                txn(1, date(2026, 11, 20), 20_082, &checking, &grid),
                txn(2, date(2026, 11, 24), 1_000, &checking, &grid),
            ]
        }

        #[test]
        fn has_the_six_columns_in_order() {
            let grid = transaction_grid(&TransactionView::default(), &sample());
            assert_eq!(
                names(&grid),
                ["Date ▼", "Description", "Amount", "Category", "From", "To"]
            );
        }

        #[test]
        fn orders_rows_by_the_view() {
            let grid = transaction_grid(&TransactionView::default(), &sample());
            let ids: Vec<i64> = grid.rows.iter().map(|r| r.id).collect();
            assert_eq!(ids, [2, 1]);
        }

        #[test]
        fn formats_cells() {
            let grid = transaction_grid(&TransactionView::default(), &sample());
            assert_eq!(
                texts(&grid.rows[1]),
                [
                    "11/20/2026",
                    "txn 1",
                    "$200.82",
                    "Other",
                    "Checking",
                    "Nat Grid"
                ]
            );
        }

        #[test]
        fn marks_each_cleared_side_with_a_check() {
            let mut cleared = sample();
            cleared[0].from_cleared = true;
            let grid = transaction_grid(&TransactionView::default(), &cleared);
            let marked: Vec<&str> = [4, 5]
                .iter()
                .map(|&i| grid.rows[1].cells[i].text.as_str())
                .collect();
            assert_eq!(marked, ["Checking ✓", "Nat Grid"]);
        }

        #[test]
        fn shows_dates_without_leading_zeros() {
            let checking = account(1, "Checking", true);
            let grid = account(2, "Nat Grid", false);
            let txns = [txn(1, date(2026, 1, 5), 100, &checking, &grid)];
            let table = transaction_grid(&TransactionView::default(), &txns);
            assert_eq!(table.rows[0].cells[0].text, "1/5/2026");
        }

        #[test]
        fn right_aligns_amount_column() {
            let grid = transaction_grid(&TransactionView::default(), &sample());
            assert_eq!(grid.columns[2].align, Align::Right);
        }

        #[test]
        fn leaves_transaction_amounts_uncoloured() {
            let grid = transaction_grid(&TransactionView::default(), &sample());
            assert_eq!(grid.rows[0].cells[2].tone, None);
        }
    }

    mod balance_grid {
        use super::*;

        fn sheet() -> BalanceSheet {
            let accounts: Vec<Account> =
                vec![account(1, "Checking", true), account(2, "Card", true)];
            let txns = vec![txn(
                1,
                date(2026, 11, 23),
                2_500,
                &accounts[1],
                &accounts[0],
            )];
            BalanceSheet::build(&accounts, &txns, date(2026, 11, 24), false)
        }

        #[test]
        fn has_date_account_and_total_columns() {
            assert_eq!(
                names(&balance_grid(&sheet())),
                ["Date", "Checking", "Card", "Total"]
            );
        }

        #[test]
        fn lists_days_newest_first_with_balances_and_total() {
            let grid = balance_grid(&sheet());
            assert_eq!(
                texts(&grid.rows[0]),
                ["11/24/2026", "$25.00", "-$25.00", "$0.00"]
            );
        }

        #[test]
        fn colours_negative_balances_red() {
            let grid = balance_grid(&sheet());
            assert_eq!(grid.rows[0].cells[2].tone, Some(Tone::Negative));
        }

        #[test]
        fn colours_positive_balances_green() {
            let grid = balance_grid(&sheet());
            assert_eq!(grid.rows[0].cells[1].tone, Some(Tone::Positive));
        }

        #[test]
        fn widens_columns_for_long_account_names() {
            let accounts = vec![account(1, "Empower Checking Account", true)];
            let sheet = BalanceSheet::build(&accounts, &[], date(2026, 11, 24), false);
            assert_eq!(balance_grid(&sheet).columns[1].width, 224);
        }

        #[test]
        fn keeps_the_date_column_sticky() {
            assert!(balance_grid(&sheet()).columns[0].sticky);
        }

        #[test]
        fn lets_account_columns_scroll() {
            let grid = balance_grid(&sheet());
            assert!(grid.columns[1..].iter().all(|c| !c.sticky));
        }

        #[test]
        fn keeps_short_account_columns_at_minimum_width() {
            assert_eq!(balance_grid(&sheet()).columns[1].width, 120);
        }

        #[test]
        fn leaves_date_cells_uncoloured() {
            let grid = balance_grid(&sheet());
            assert_eq!(grid.rows[0].cells[0].tone, None);
        }
    }

    mod lookahead_grid {
        use super::*;

        /// Checking gets $100 on 12/9 and pays the card $30 on 12/10;
        /// the employer is untracked.
        fn lookahead(days: u32) -> Lookahead {
            let checking = account(1, "Checking", true);
            let card = account(2, "Card", true);
            let employer = account(3, "Employer", false);
            let txns = vec![
                txn(1, date(2026, 12, 9), 10_000, &employer, &checking),
                txn(2, date(2026, 12, 10), 3_000, &checking, &card),
            ];
            Lookahead::build(&[checking, card, employer], &txns, date(2026, 12, 8), days)
        }

        #[test]
        fn has_date_and_tracked_account_columns_without_total() {
            assert_eq!(
                names(&lookahead_grid(&lookahead(2), &[])),
                ["Date", "Checking", "Card"]
            );
        }

        #[test]
        fn has_one_row_per_day_from_today_oldest_first() {
            let grid = lookahead_grid(&lookahead(2), &[]);
            let dates: Vec<&str> = grid.rows.iter().map(|r| r.cells[0].text.as_str()).collect();
            assert_eq!(dates, ["12/8/2026", "12/9/2026", "12/10/2026"]);
        }

        #[test]
        fn shows_each_days_end_balances() {
            let grid = lookahead_grid(&lookahead(2), &[]);
            assert_eq!(texts(&grid.rows[0]), ["12/8/2026", "$0.00", "$0.00"]);
            assert_eq!(texts(&grid.rows[1]), ["12/9/2026", "$100.00", "$0.00"]);
            assert_eq!(texts(&grid.rows[2]), ["12/10/2026", "$70.00", "$30.00"]);
        }

        #[test]
        fn colours_balances_by_tone() {
            let grid = lookahead_grid(&lookahead(2), &[]);
            assert_eq!(grid.rows[2].cells[1].tone, Some(Tone::Positive));
            assert_eq!(grid.rows[0].cells[1].tone, Some(Tone::Zero));
        }

        #[test]
        fn leaves_date_cells_uncoloured() {
            let grid = lookahead_grid(&lookahead(2), &[]);
            assert_eq!(grid.rows[0].cells[0].tone, None);
        }

        #[test]
        fn right_aligns_balance_columns() {
            let grid = lookahead_grid(&lookahead(2), &[]);
            assert_eq!(grid.columns[0].align, Align::Left);
            assert_eq!(grid.columns[1].align, Align::Right);
        }

        #[test]
        fn keeps_the_date_column_sticky() {
            assert!(lookahead_grid(&lookahead(1), &[]).columns[0].sticky);
        }

        #[test]
        fn marks_cells_below_the_limit_low() {
            let limits = [LowBalanceLimit {
                account: txn_core::AccountId(1),
                limit: Money::from_cents(8_000),
            }];
            let grid = lookahead_grid(&lookahead(2), &limits);
            let low: Vec<bool> = grid.rows.iter().map(|r| r.cells[1].low).collect();
            assert_eq!(low, [true, false, true]);
        }

        #[test]
        fn marks_nothing_low_without_limits() {
            let grid = lookahead_grid(&lookahead(2), &[]);
            assert!(grid.rows.iter().flat_map(|r| &r.cells).all(|c| !c.low));
        }

        #[test]
        fn rows_are_not_records() {
            let grid = lookahead_grid(&lookahead(1), &[]);
            assert!(grid.rows.iter().all(|r| r.id == 0));
        }
    }
}
