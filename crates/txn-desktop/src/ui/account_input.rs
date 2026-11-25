//! A text input for account names with an autocomplete list of existing
//! accounts (an HTML `<input list>` equivalent). Any text is accepted, since
//! unknown account names are created on save.

use gpui_kit::component::IndexPath;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::list::{ListDelegate, ListItem, ListState};
use gpui_kit::{App, AppContext as _, Context, Entity, ParentElement as _, Task, Window};
use txn_core::{Account, completions};

/// Most suggestions shown at once.
const MAX_SUGGESTIONS: usize = 8;

/// Account names offered for `query`: [`completions`] of the typed text.
/// Blank input offers nothing, so the popup stays closed until the user types.
pub fn suggestion_names(accounts: &[Account], query: &str) -> Vec<String> {
    if query.trim().is_empty() {
        return Vec::new();
    }
    completions(accounts, query, MAX_SUGGESTIONS)
        .into_iter()
        .map(|account| account.name.clone())
        .collect()
}

/// The list behind the input: searches account names as the user types and
/// writes the chosen one into the input.
pub struct AccountSuggestions {
    input: Entity<InputState>,
    accounts: Vec<Account>,
    matches: Vec<String>,
    selected: Option<IndexPath>,
}

impl ListDelegate for AccountSuggestions {
    type Item = ListItem;

    fn perform_search(
        &mut self,
        query: &str,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) -> Task<()> {
        self.matches = suggestion_names(&self.accounts, query);
        self.selected = None;
        Task::ready(())
    }

    fn items_count(&self, _: usize, _: &App) -> usize {
        self.matches.len()
    }

    fn render_item(
        &mut self,
        ix: IndexPath,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) -> Option<ListItem> {
        let name = self.matches.get(ix.row)?;
        Some(ListItem::new(ix.row).child(name.clone()))
    }

    fn set_selected_index(
        &mut self,
        ix: Option<IndexPath>,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) {
        self.selected = ix;
    }

    fn confirm(&mut self, _: bool, window: &mut Window, cx: &mut Context<ListState<Self>>) {
        let Some(name) = self.selected.and_then(|ix| self.matches.get(ix.row)) else {
            return;
        };
        let name = name.clone();
        self.matches.clear();
        // `replace_all` emits `InputEvent::Change`, so forms observing the
        // input see the chosen name like typed text.
        self.input
            .update(cx, |input, cx| input.replace_all(name, window, cx));
    }
}

/// An account-name input plus its suggestion list.
pub struct AccountInput {
    /// The text input; subscribe to it for changes.
    pub input: Entity<InputState>,
    list: Entity<ListState<AccountSuggestions>>,
}

impl AccountInput {
    /// Creates an empty input showing `placeholder`.
    pub fn new<V: 'static>(
        placeholder: &'static str,
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let delegate = AccountSuggestions {
            input: input.clone(),
            accounts: Vec::new(),
            matches: Vec::new(),
            selected: None,
        };
        let list = cx.new(|cx| ListState::new(delegate, window, cx));
        Self { input, list }
    }

    /// Replaces the accounts offered as suggestions.
    pub fn set_accounts(&self, accounts: &[Account], cx: &mut App) {
        self.list.update(cx, |list, _| {
            list.delegate_mut().accounts = accounts.to_vec();
        });
    }

    /// Replaces the text without emitting a change event.
    pub fn set_text(&self, text: &str, window: &mut Window, cx: &mut App) {
        let text = text.to_owned();
        self.input
            .update(cx, |input, cx| input.set_value(text, window, cx));
    }

    /// The input element with its suggestion popup.
    pub fn element(&self) -> Input {
        Input::new(&self.input).list(&self.list)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::account;

    fn accounts() -> Vec<Account> {
        vec![
            account(1, "Empower Checking", true),
            account(2, "Chase Checking", true),
            account(3, "Chase Credit Card", true),
        ]
    }

    mod suggestion_names {
        use super::*;

        #[test]
        fn offers_nothing_for_blank_input() {
            assert_eq!(suggestion_names(&accounts(), "  "), Vec::<String>::new());
        }

        #[test]
        fn limits_the_list() {
            let many: Vec<Account> = (1..=20)
                .map(|i| account(i, &format!("Card {i}"), true))
                .collect();
            assert_eq!(suggestion_names(&many, "card").len(), MAX_SUGGESTIONS);
        }
    }
}
