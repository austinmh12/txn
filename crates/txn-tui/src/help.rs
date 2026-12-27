//! The `?` help overlay: every key of the current page (on Summary, of the
//! focused part) plus the keys that work everywhere.
//!
//! Each page's keys are one [`Key`] list. A key that is useful enough for the
//! footer also carries its footer text, and [`footer`] builds the footer
//! from the same list, so the two can't drift apart.

use std::cell::Cell;

use txn_core::messages;

use crate::app::{App, Page};
use crate::editor::Field;
use crate::pages::import::ImportFocus;
use crate::pages::settings::SettingsItem;
use crate::pages::summary::SummaryPart;

/// The footer's last entry on every page where `?` opens the help.
pub const HELP_HINT: &str = "? help";

/// The footer while the overlay is open.
pub const OVERLAY_HINT: &str = "Esc or ? close · ↑↓ PgUp/PgDn scroll";

/// Rows `PageUp` and `PageDown` scroll the overlay.
pub const PAGE_ROWS: u16 = 10;

/// One key (or group of keys) and what it does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Key {
    /// The keys, as drawn in the overlay.
    pub keys: &'static str,
    /// What they do.
    pub does: &'static str,
    /// The text of this key in the footer, if it is one of the page's most
    /// useful (for example `"↑↓ select"`).
    pub footer: Option<&'static str>,
}

/// A key that only the overlay lists.
const fn k(keys: &'static str, does: &'static str) -> Key {
    Key {
        keys,
        does,
        footer: None,
    }
}

/// A key that the footer lists too, as `footer`.
const fn kf(keys: &'static str, does: &'static str, footer: &'static str) -> Key {
    Key {
        keys,
        does,
        footer: Some(footer),
    }
}

/// The footer text of `keys`: their footer texts joined by ` · `, then
/// [`HELP_HINT`].
pub fn footer(keys: &[Key]) -> String {
    keys.iter()
        .filter_map(|key| key.footer)
        .chain(std::iter::once(HELP_HINT))
        .collect::<Vec<_>>()
        .join(" · ")
}

/// The keys that work on every page.
pub const GLOBAL: &[Key] = &[
    k("F1-F9, Alt+1-9", "Go to a page (the number in its tab)"),
    k("F12", "Sync with the server now"),
    k("?", "Show or hide this help (not while typing in a box)"),
    k("q", "Quit (not while typing in a box)"),
    k("Ctrl+C", "Quit from anywhere"),
];

/// Keys that choose the Summary month, in every part.
const SUMMARY_MONTH: &[Key] = &[
    kf("←/→", "Previous / next month", "←→ month"),
    k("[ / ]", "Previous / next year"),
    k("t", "Back to this month"),
    k("g", "Go to a month (type M/YYYY, Enter)"),
];

/// Tab, which moves between the parts.
const SUMMARY_TAB: Key = kf("Tab, Shift+Tab", "Next / previous open part", "Tab part");

/// Keys that fold parts away and hide the checklist.
const SUMMARY_FOLD: &[Key] = &[
    k("f", "Fold the focused part away"),
    k("u", "Unfold every folded part"),
    k("h", "Hide \"Getting started\" (while it shows)"),
];

/// The quit key, last in the footer.
const QUIT: Key = kf("q", "Quit", "q quit");

const SUMMARY_BALANCES: &[Key] = &[
    kf("↑/↓, PgUp/PgDn, Home/End", "Pick an account", "↑↓ account"),
    kf("Space", "Show or hide it on the chart", "Space chart"),
    k("a", "Chart the largest accounts again"),
];

const SUMMARY_MONTH_TABLE: &[Key] = &[
    kf(
        "↑/↓, PgUp/PgDn, Home/End",
        "Select a row (explained under the table)",
        "↑↓ row",
    ),
    kf("a", "Rows per category or per account", "a view"),
    kf("s", "Show active rows or all rows", "s rows"),
    k(
        "Enter, Space",
        "On a group row: show or hide its categories",
    ),
];

const SUMMARY_YEAR_TABLE: &[Key] = &[
    kf("↑/↓, PgUp/PgDn, Home/End", "Scroll the table", "↑↓ scroll"),
    kf("a", "Rows per category or per account", "a view"),
    kf("s", "Show active rows or all rows", "s rows"),
];

/// Summary keys for the focused `part` (`None` when every part is folded).
fn summary_keys(part: Option<SummaryPart>) -> Vec<Key> {
    let mut keys = SUMMARY_MONTH.to_vec();
    match part {
        None => {
            keys.push(kf("u", "Unfold every folded part", "u unfold all"));
            keys.push(QUIT);
            return keys;
        }
        Some(part) => {
            keys.push(SUMMARY_TAB);
            keys.extend(match part {
                SummaryPart::Balances => SUMMARY_BALANCES,
                SummaryPart::Month => SUMMARY_MONTH_TABLE,
                SummaryPart::Year => SUMMARY_YEAR_TABLE,
            });
        }
    }
    keys.extend(SUMMARY_FOLD);
    keys.push(QUIT);
    keys
}

const LOOKAHEAD: &[Key] = &[
    kf(
        "0-9",
        "Type the number of days (1 to the limit)",
        "digits days",
    ),
    kf("Enter", "Apply the days", "Enter apply"),
    k("Esc", "Undo typing"),
    kf(
        "↑/↓, PgUp/PgDn, Home/End",
        "Move through the days",
        "↑↓ day",
    ),
    kf("←/→", "Move to another account", "←→ account"),
    QUIT,
];

const REPEATS: &[Key] = &[
    kf("↑/↓, PgUp/PgDn, Home/End", "Select a repeat", "↑↓ select"),
    kf("←/→", "Pick a column header", "←→ column"),
    kf("s", "Sort by the picked column (again reverses)", "s sort"),
    kf("e, Enter", "Edit the selected repeat", "e edit"),
    kf("d, Delete", "Delete it (asks first)", "d delete"),
    QUIT,
];

/// Tab on the Repeats table while there are suggested repeats.
const TO_SUGGESTIONS: Key = kf(
    "Tab, Shift-Tab",
    "Switch to the suggested repeats (if any)",
    "Tab suggestions",
);

/// Keys while the suggested repeats are focused.
const SUGGESTIONS: &[Key] = &[
    kf(
        "↑/↓, PgUp/PgDn, Home/End",
        "Select a suggested repeat",
        "↑↓ select",
    ),
    kf(
        "m, Enter",
        "Make the selected one a repeat",
        "m make repeat",
    ),
    kf("x", "Dismiss it so it isn't suggested again", "x dismiss"),
    kf("Tab, Shift-Tab", "Back to the repeats", "Tab repeats"),
    QUIT,
];

/// The Repeats page's keys: the suggestions' while they are focused, else
/// the table's (with Tab while there are suggestions).
fn repeats_keys(app: &App) -> Vec<Key> {
    if app.repeats.suggestions_focused(&app.data, app.today) {
        return SUGGESTIONS.to_vec();
    }
    let mut keys = REPEATS.to_vec();
    if !app.data.repeat_suggestions(app.today).is_empty() {
        keys.insert(keys.len() - 1, TO_SUGGESTIONS);
    }
    keys
}

const CATEGORIES: &[Key] = &[
    kf("↑/↓, PgUp/PgDn, Home/End", "Select a category", "↑↓ select"),
    kf(
        "/",
        "Filter by name (Enter or Esc stops typing)",
        "/ filter",
    ),
    kf("n, a", "Add a category", "n new"),
    kf("r, e, Enter", "Rename the selected category", "r rename"),
    kf("b", "Set the selected category's budget", "b budget"),
    kf(
        "d, Delete",
        "Delete it (its transactions go to Other)",
        "d delete",
    ),
    kf(
        "g",
        "Group it (a new name makes a group; blank = none)",
        "g group",
    ),
    k(
        "r, b, d on a group",
        "Rename, budget or delete the group (categories stay)",
    ),
    QUIT,
];

const ACCOUNTS: &[Key] = &[
    kf(
        "↑/↓, PgUp/PgDn, Home/End",
        "Move through the days",
        "↑↓ day",
    ),
    kf("←/→", "Move to another account", "←→ account"),
    kf(
        "c",
        "Reconcile an account with its statement",
        "c reconcile",
    ),
    k("l", "Low-balance warning: warn below an amount"),
    kf("t", "Track or stop tracking the account", "t track"),
    k("T", "Track every account, or none"),
    kf(
        "r, Enter",
        "Rename (or merge into another account)",
        "r rename",
    ),
    k("R", "Rename accounts by a pattern"),
    kf(
        "/",
        "Filter by name (Enter or Esc stops typing)",
        "/ filter",
    ),
    k("u", "Show or hide untracked accounts"),
    QUIT,
];

const TRANSACTIONS: &[Key] = &[
    kf("↑/↓, PgUp/PgDn, Home/End", "Select a transaction", "↑↓ row"),
    k("←/→", "Pick a column header"),
    kf("s", "Sort by the picked column (again reverses)", "s sort"),
    kf("/, Tab", "Go to the filters (text is a regex)", "/ filter"),
    kf("e, Enter", "Edit the selected transaction", "e edit"),
    kf("d, Delete", "Delete it (asks first)", "d delete"),
    k("R", "Rename descriptions by a pattern"),
    k("Shift+Tab", "Go to the date-to filter"),
    QUIT,
];

/// Keys of the filter boxes (Tab from the table).
const TRANSACTIONS_FILTERS: &[Key] = &[
    k("Tab, Shift+Tab", "Next / previous filter, then the table"),
    k("Type", "Edit the text or date; Ctrl+U clears a box"),
    k("←/→, ↑/↓", "Choose a category or account (Backspace: any)"),
    k("Enter, Esc", "Back to the table"),
];

const ENTRY: &[Key] = &[
    k("Tab, Shift+Tab", "Next / previous field"),
    k("Enter", "Accept a suggestion, or go to the next field"),
    k("↑/↓", "Pick a suggestion; on Date, step the day"),
    k("+ / -", "On Date (before typing), step the day"),
    k(
        "←/→, Space",
        "On Repeat, pick Never, Day, Week, Month, Year",
    ),
    k("Ctrl+S", "Save the transaction (or repeat)"),
    k("Enter, Space", "On Save, save it"),
    k("Ctrl+L", "Clear the form"),
];

const SETTINGS: &[Key] = &[
    k("↑/↓", "Select a setting"),
    k("←/→, Space", "On Startup tab, change it"),
    k(
        "0-9, Enter",
        "On Pie charts, type the number of slices, apply",
    ),
    k("Type, Enter", "On Match the amount too, type words, apply"),
    k(
        "←/→, Space",
        "On Folded sections, pick one, fold or unfold it",
    ),
    k(
        "0-9, Enter",
        "On Upcoming, type the days (blank: all), apply",
    ),
    k("Space", "On Track new accounts, turn it on or off"),
    k("p", "Change password"),
    k("t", "Two-factor sign-in: set up, turn off, devices"),
    k("v", "Signed-in devices: list, sign out the others"),
    k("b", "Back up all data to a file"),
    k("r", "Restore from a backup file"),
    k("u", "Undo a recent bulk change"),
    k("a", "Automatic backups: download or restore one"),
    k("d, Delete", "Delete all data (asks for your password)"),
    k("s", "Sign out"),
    k("Enter", "Do what the selected item says"),
];

const IMPORT_COMMON: &[Key] = &[
    k("Tab, Shift+Tab", "Next / previous part of the page"),
    k("Ctrl+L", "Load the file's rows"),
    k("Ctrl+E", "Export transactions to a file"),
    k("Ctrl+P", "Save these settings as an import profile"),
    k("Ctrl+R", "Rename descriptions by a pattern (rows loaded)"),
    k("Ctrl+S", "Import the rows"),
    k("Esc", "Close the import (save a copy or discard)"),
];

const IMPORT_FOCUS: &[(&str, &[Key])] = &[
    (
        "File box",
        &[k("Type, Enter", "Type the path of a CSV file, load it")],
    ),
    (
        "Profile",
        &[
            k("←/→", "Pick a saved profile"),
            k("Enter", "Read the file with it (and every file after)"),
            k("d, Delete", "Delete the picked profile"),
        ],
    ),
    (
        "Header box",
        &[k("Space, Enter", "Toggle \"first row is a header\"")],
    ),
    (
        "Skip rows box",
        &[k("0-9, Enter", "Type rows to skip after the header, apply")],
    ),
    (
        "Columns",
        &[
            k("↑/↓", "Pick a field"),
            k("←/→", "Pick the column that holds it"),
        ],
    ),
    ("Load rows", &[k("Enter", "Load the rows")]),
    (
        "Rows that can't be read",
        &[
            k("↑/↓", "Pick a row"),
            k("Enter, e", "Fix it"),
            k("d", "Remove it"),
        ],
    ),
    (
        "Default account box",
        &[
            k("Type, ↑/↓", "Type an account, pick a suggestion"),
            k("Enter", "Accept it and go on"),
        ],
    ),
    (
        "Missing account answer",
        &[
            k("Type, ↑/↓", "Type the account, pick a suggestion"),
            k("Enter", "Use the account"),
            k("Ctrl+K", "Use the description instead"),
            k("Ctrl+A", "Use descriptions for every missing account"),
        ],
    ),
    (
        "Possible transfers",
        &[
            k("↑/↓", "Pick a transfer"),
            k("Enter, k", "Keep one transfer instead of two transactions"),
            k("b, Delete", "Keep both transactions"),
            k("a", "Keep one transfer for every open offer"),
        ],
    ),
    (
        "Preview rows",
        &[k("↑/↓, PgUp/PgDn", "Pick a row"), k("Enter, e", "Edit it")],
    ),
    (
        "Import button",
        &[
            k("Enter", "Import the rows"),
            k("↑/↓, PgUp/PgDn", "Scroll the preview"),
        ],
    ),
];

/// The keys of `app`'s page in its normal state, in the order of the
/// footer. `None` for Entry, Settings and Import, whose footers follow the
/// focused field or item.
pub fn page_keys(app: &App) -> Option<Vec<Key>> {
    Some(match app.page {
        Page::Summary => summary_keys(app.summary.focused(&app.preferences)),
        Page::Lookahead => LOOKAHEAD.to_vec(),
        Page::Repeats => repeats_keys(app),
        Page::Categories => CATEGORIES.to_vec(),
        Page::Accounts => ACCOUNTS.to_vec(),
        Page::Transactions => TRANSACTIONS.to_vec(),
        Page::Entry | Page::Settings | Page::Import => return None,
    })
}

/// The overlay's sections for `app`: the page (on Summary, the focused
/// part), then the keys that work everywhere.
pub fn sections(app: &App) -> Vec<(String, Vec<Key>)> {
    let page = app.page.title();
    let mut sections = match app.page {
        Page::Summary => {
            let part = app.summary.focused(&app.preferences);
            let name = match part {
                None => "everything folded",
                Some(SummaryPart::Balances) => "Balances",
                Some(SummaryPart::Month) => "Month",
                Some(SummaryPart::Year) => "Year",
            };
            vec![(format!("{page} · {name}"), summary_keys(part))]
        }
        Page::Entry => vec![(page.to_owned(), ENTRY.to_vec())],
        Page::Settings => vec![(page.to_owned(), SETTINGS.to_vec())],
        Page::Import => {
            let mut sections = vec![(page.to_owned(), IMPORT_COMMON.to_vec())];
            sections.extend(
                IMPORT_FOCUS
                    .iter()
                    .map(|(title, keys)| (format!("{page} · {title}"), keys.to_vec())),
            );
            sections
        }
        Page::Transactions => vec![
            (page.to_owned(), TRANSACTIONS.to_vec()),
            (format!("{page} · filters"), TRANSACTIONS_FILTERS.to_vec()),
        ],
        Page::Repeats => {
            let mut table = REPEATS.to_vec();
            table.insert(table.len() - 1, TO_SUGGESTIONS);
            vec![
                (page.to_owned(), table),
                (
                    format!("{page} · {}", messages::SUGGESTIONS_TITLE),
                    SUGGESTIONS.to_vec(),
                ),
            ]
        }
        Page::Lookahead | Page::Categories | Page::Accounts => {
            vec![(page.to_owned(), page_keys(app).unwrap_or_default())]
        }
    };
    sections.push(("Everywhere".to_owned(), GLOBAL.to_vec()));
    sections
}

/// Whether `?` opens the help now: no question or dialog is open and the
/// focus isn't a box that takes typed text.
pub fn can_open(app: &App) -> bool {
    if app.confirm.is_some() || app.help.is_some() {
        return false;
    }
    match app.page {
        Page::Summary => app.summary.picker.prompt.is_none(),
        Page::Entry => matches!(
            app.entry.focus,
            Field::Repeat | Field::Save | Field::ClearedFrom | Field::ClearedTo
        ),
        Page::Lookahead => true,
        Page::Repeats => app.repeats.editor.is_none(),
        Page::Categories => {
            app.categories.budget.is_none()
                && app.categories.prompt.is_none()
                && !app.categories.filter.editing
        }
        Page::Accounts => {
            let page = &app.accounts;
            page.reconcile.is_none()
                && page.low_balance.is_none()
                && page.rename.is_none()
                && page.prompt.is_none()
                && !page.filter.editing
        }
        Page::Transactions => {
            let page = &app.transactions;
            page.rename.is_none()
                && page.editor.is_none()
                && page.focus == crate::pages::transactions::TxnFocus::Table
        }
        Page::Import => {
            let page = &app.import;
            page.confirm.is_none()
                && page.close.is_none()
                && page.export.is_none()
                && page.rename.is_none()
                && page.row_editor.is_none()
                && page.save_profile.is_none()
                && match page.focus {
                    // An empty path box has nothing typed yet.
                    ImportFocus::Path => page.path.is_empty(),
                    ImportFocus::Skip | ImportFocus::Default | ImportFocus::Answer => false,
                    _ => true,
                }
        }
        Page::Settings => {
            let page = &app.settings;
            page.password.is_none()
                && page.two_factor_dialog.is_none()
                && page.backup.is_none()
                && page.undo.is_none()
                && page.auto_backups.is_none()
                && page.restore_path.is_none()
                && page.restore.is_none()
                && page.delete.is_none()
                && !matches!(
                    page.selected,
                    SettingsItem::PieSlices
                        | SettingsItem::AmountWords
                        | SettingsItem::UpcomingDays
                )
        }
    }
}

/// The open help overlay: how far it is scrolled.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HelpOverlay {
    /// Rows scrolled off the top.
    pub scroll: u16,
    /// The most it can scroll, set while drawing (it depends on the
    /// terminal's height).
    pub max_scroll: Cell<u16>,
}

impl HelpOverlay {
    /// Scrolls up (`up`) or down by `rows`, within the content.
    pub fn scroll_by(&mut self, rows: u16, up: bool) {
        self.scroll = if up {
            self.scroll.saturating_sub(rows)
        } else {
            self.scroll.saturating_add(rows).min(self.max_scroll.get())
        };
    }

    /// Scrolls to the top or the bottom.
    pub fn scroll_to(&mut self, bottom: bool) {
        self.scroll = if bottom { self.max_scroll.get() } else { 0 };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{ch, data, key, today};
    use ratatui::crossterm::event::KeyCode;

    fn loaded(page: Page) -> App {
        let mut app = App::new(today());
        app.set_data(data());
        app.page = page;
        app
    }

    #[test]
    fn every_page_has_a_key_list() {
        for page in Page::ALL {
            let app = loaded(page);
            let sections = sections(&app);
            assert!(
                sections.len() >= 2 && sections.iter().all(|(_, keys)| !keys.is_empty()),
                "{page:?}"
            );
        }
    }

    #[test]
    fn every_summary_part_has_its_own_list() {
        let mut app = loaded(Page::Summary);
        let titles: Vec<String> = (0..3)
            .map(|_| {
                let title = sections(&app)[0].0.clone();
                app.handle_key(key(KeyCode::Tab));
                title
            })
            .collect();
        assert_eq!(
            titles,
            ["Summary · Balances", "Summary · Month", "Summary · Year"]
        );
    }

    #[test]
    fn the_global_keys_name_the_page_sync_and_quit_keys() {
        let text: String = GLOBAL.iter().map(|key| key.keys).collect();
        assert!(
            text.contains("F1-F9") && text.contains("Alt+1-9") && text.contains("F12"),
            "{text}"
        );
    }

    #[test]
    fn keys_and_descriptions_fit_the_overlay() {
        for page in Page::ALL {
            for (_, keys) in sections(&loaded(page)) {
                for key in keys {
                    assert!(
                        key.keys.chars().count() <= 24 && key.does.chars().count() <= 52,
                        "{key:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_footer_is_built_from_the_listed_keys() {
        let keys = [
            kf("a", "Do a", "a do"),
            k("b", "Do b"),
            kf("c", "Do c", "c do"),
        ];
        assert_eq!(footer(&keys), "a do · c do · ? help");
    }

    #[test]
    fn footers_of_listed_pages_end_with_the_help_key() {
        for page in [
            Page::Summary,
            Page::Lookahead,
            Page::Repeats,
            Page::Categories,
            Page::Accounts,
            Page::Transactions,
        ] {
            let app = loaded(page);
            let keys = page_keys(&app).unwrap();
            assert!(footer(&keys).ends_with(" · ? help"), "{page:?}");
        }
    }

    #[test]
    fn the_summary_footer_fits_a_hundred_columns_with_the_global_keys() {
        let mut app = loaded(Page::Summary);
        for _ in 0..3 {
            let footer = footer(&page_keys(&app).unwrap());
            let width =
                "F1-F9/Alt+1-9 pages · F12 sync · ".chars().count() + footer.chars().count();
            assert!(width <= 100, "{width}: {footer}");
            app.handle_key(key(KeyCode::Tab));
        }
    }

    #[test]
    fn repeats_footer_offers_tab_only_with_suggestions() {
        let plain = footer(&page_keys(&loaded(Page::Repeats)).unwrap());
        let mut app = loaded(Page::Repeats);
        app.set_data(crate::test_support::with_suggestion());
        let with = footer(&page_keys(&app).unwrap());
        assert_eq!(
            (plain.contains("Tab"), with.contains("Tab suggestions")),
            (false, true)
        );
    }

    #[test]
    fn repeats_footer_lists_the_suggestion_keys_while_they_are_focused() {
        let mut app = loaded(Page::Repeats);
        app.set_data(crate::test_support::with_suggestion());
        app.handle_key(key(KeyCode::Tab));
        assert_eq!(
            footer(&page_keys(&app).unwrap()),
            "↑↓ select · m make repeat · x dismiss · Tab repeats · q quit · ? help"
        );
    }

    #[test]
    fn repeats_help_has_a_suggested_repeats_section() {
        let titles: Vec<String> = sections(&loaded(Page::Repeats))
            .into_iter()
            .map(|(title, _)| title)
            .collect();
        assert!(titles.contains(&"Repeats · Suggested repeats".to_owned()));
    }

    #[test]
    fn question_mark_opens_and_closes_the_help() {
        let mut app = loaded(Page::Repeats);
        app.handle_key(ch('?'));
        assert!(app.help.is_some());
        app.handle_key(ch('?'));
        assert!(app.help.is_none());
    }

    #[test]
    fn esc_closes_the_help() {
        let mut app = loaded(Page::Repeats);
        app.handle_key(ch('?'));
        app.handle_key(key(KeyCode::Esc));
        assert!(app.help.is_none());
    }

    #[test]
    fn question_mark_opens_on_every_page_at_its_normal_state() {
        for page in [
            Page::Summary,
            Page::Lookahead,
            Page::Repeats,
            Page::Categories,
            Page::Accounts,
            Page::Transactions,
        ] {
            let mut app = loaded(page);
            app.handle_key(ch('?'));
            assert!(app.help.is_some(), "{page:?}");
        }
    }

    #[test]
    fn question_mark_is_typed_into_a_filter_not_help() {
        let mut app = loaded(Page::Categories);
        app.handle_key(ch('/'));
        app.handle_key(ch('?'));
        assert!(app.help.is_none() && app.categories.filter.text == "?");
    }

    #[test]
    fn question_mark_does_not_open_in_the_entry_form_text_fields() {
        let mut app = loaded(Page::Entry);
        app.handle_key(ch('?'));
        assert!(app.help.is_none() && app.entry.form.memo == "?");
    }

    #[test]
    fn question_mark_opens_on_the_entry_save_button() {
        let mut app = loaded(Page::Entry);
        app.entry.focus = Field::Save;
        app.handle_key(ch('?'));
        assert!(app.help.is_some());
    }

    #[test]
    fn question_mark_does_not_open_on_the_amount_words_box() {
        let mut app = loaded(Page::Settings);
        app.settings.selected = SettingsItem::AmountWords;
        app.handle_key(ch('?'));
        assert!(app.help.is_none());
    }

    #[test]
    fn question_mark_does_not_open_in_the_two_factor_dialog() {
        let mut app = loaded(Page::Settings);
        app.handle_key(ch('t'));
        app.handle_key(ch('?'));
        assert!(app.help.is_none() && app.settings.two_factor_dialog.is_some());
    }

    #[test]
    fn question_mark_does_not_open_in_a_dialog() {
        let mut app = loaded(Page::Categories);
        app.handle_key(ch('n'));
        app.handle_key(ch('?'));
        assert!(app.help.is_none() && app.categories.prompt.as_ref().unwrap().text == "?");
    }

    #[test]
    fn question_mark_does_not_open_while_a_question_is_asked() {
        let mut app = loaded(Page::Repeats);
        app.handle_key(ch('d'));
        app.handle_key(ch('?'));
        assert!(app.help.is_none() && app.confirm.is_some());
    }

    #[test]
    fn question_mark_does_not_open_on_the_import_path_box() {
        let mut app = loaded(Page::Import);
        app.handle_key(ch('a'));
        app.handle_key(ch('?'));
        assert!(app.help.is_none() && app.import.path == "a?");
    }

    #[test]
    fn question_mark_does_not_open_on_the_summary_month_prompt() {
        let mut app = loaded(Page::Summary);
        app.handle_key(ch('g'));
        app.handle_key(ch('?'));
        assert!(app.help.is_none());
    }

    #[test]
    fn page_keys_are_swallowed_while_the_help_is_open() {
        let mut app = loaded(Page::Repeats);
        app.handle_key(ch('?'));
        app.handle_key(ch('d'));
        assert!(app.confirm.is_none());
    }

    #[test]
    fn q_does_not_quit_while_the_help_is_open() {
        let mut app = loaded(Page::Repeats);
        app.handle_key(ch('?'));
        assert_eq!(app.handle_key(ch('q')), None);
    }

    #[test]
    fn a_page_key_closes_the_help_and_switches() {
        let mut app = loaded(Page::Repeats);
        app.handle_key(ch('?'));
        app.handle_key(key(KeyCode::F(2)));
        assert!(app.help.is_none() && app.page == Page::Entry);
    }

    #[test]
    fn sync_still_works_with_the_help_open() {
        let mut app = loaded(Page::Repeats);
        app.handle_key(ch('?'));
        assert_eq!(
            app.handle_key(key(KeyCode::F(12))),
            Some(crate::command::Command::Sync)
        );
    }

    #[test]
    fn scrolling_stays_within_the_content() {
        let mut help = HelpOverlay::default();
        help.max_scroll.set(5);
        help.scroll_by(PAGE_ROWS, false);
        assert_eq!(help.scroll, 5);
        help.scroll_by(2, true);
        assert_eq!(help.scroll, 3);
        help.scroll_to(false);
        assert_eq!(help.scroll, 0);
    }
}
