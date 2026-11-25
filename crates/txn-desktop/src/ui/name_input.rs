//! A text input for account or category names with an autocomplete list of
//! existing ones (an HTML `<input list>` equivalent). Any text is accepted,
//! since unknown account and category names are created on save.

use gpui_kit::component::IndexPath;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::list::{ListDelegate, ListItem, ListState};
use gpui_kit::{App, AppContext as _, Context, Entity, ParentElement as _, Task, Window};
use txn_core::{Account, Category, Named, completions};

/// Most suggestions shown at once.
const MAX_SUGGESTIONS: usize = 8;

/// An account-name input with suggestions from existing accounts.
pub type AccountInput = NameInput<Account>;

/// A category-name input with suggestions from existing categories.
pub type CategoryInput = NameInput<Category>;

/// Names offered for `query`: [`completions`] of the typed text.
/// Blank input offers nothing, so the popup stays closed until the user types.
pub fn suggestion_names<T: Named>(items: &[T], query: &str) -> Vec<String> {
    completions(items, query, MAX_SUGGESTIONS)
        .into_iter()
        .map(|item| item.name().to_owned())
        .collect()
}

/// The list behind the input: searches names as the user types and writes
/// the chosen one into the input.
pub struct NameSuggestions<T> {
    input: Entity<InputState>,
    items: Vec<T>,
    matches: Vec<String>,
    selected: Option<IndexPath>,
}

impl<T: Named + 'static> ListDelegate for NameSuggestions<T> {
    type Item = ListItem;

    fn perform_search(
        &mut self,
        query: &str,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) -> Task<()> {
        self.matches = suggestion_names(&self.items, query);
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

/// A name input plus its suggestion list.
pub struct NameInput<T: Named + 'static> {
    /// The text input; subscribe to it for changes.
    pub input: Entity<InputState>,
    list: Entity<ListState<NameSuggestions<T>>>,
}

impl<T: Named + Clone + 'static> NameInput<T> {
    /// Creates an empty input showing `placeholder`.
    pub fn new<V: 'static>(
        placeholder: &'static str,
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let delegate = NameSuggestions {
            input: input.clone(),
            items: Vec::new(),
            matches: Vec::new(),
            selected: None,
        };
        let list = cx.new(|cx| ListState::new(delegate, window, cx));
        Self { input, list }
    }

    /// Replaces the items offered as suggestions.
    pub fn set_items(&self, items: &[T], cx: &mut App) {
        self.list.update(cx, |list, _| {
            list.delegate_mut().items = items.to_vec();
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
    use crate::fixtures::{account, category};

    fn accounts() -> Vec<Account> {
        vec![
            account(1, "Empower Checking", true),
            account(2, "Chase Checking", true),
            account(3, "Chase Credit Card", true),
        ]
    }

    fn categories() -> Vec<Category> {
        vec![
            category(1, "Other"),
            category(4, "Groceries"),
            category(5, "Subscription"),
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

        #[test]
        fn offers_matching_category_names() {
            assert_eq!(suggestion_names(&categories(), "gro"), ["Groceries"]);
        }

        #[test]
        fn omits_an_exactly_typed_category() {
            assert_eq!(
                suggestion_names(&categories(), "groceries"),
                Vec::<String>::new()
            );
        }
    }
}
