//! Items for gpui-component `Select` dropdowns.

use gpui_kit::SharedString;
use gpui_kit::component::select::SelectItem;
use txn_core::{Account, AccountId, Category, CategoryId};

/// A dropdown entry: the value it selects and the text shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice<V> {
    /// Selected value.
    pub value: V,
    /// Display text.
    pub title: SharedString,
}

impl<V: Clone + PartialEq + 'static> SelectItem for Choice<V> {
    type Value = V;

    fn title(&self) -> SharedString {
        self.title.clone()
    }

    fn value(&self) -> &V {
        &self.value
    }
}

/// One entry per category, in the given order.
pub fn category_choices(categories: &[Category]) -> Vec<Choice<CategoryId>> {
    categories
        .iter()
        .map(|c| Choice {
            value: c.id,
            title: c.name.clone().into(),
        })
        .collect()
}

/// One entry per account, in the given order.
pub fn account_choices(accounts: &[Account]) -> Vec<Choice<AccountId>> {
    accounts
        .iter()
        .map(|a| Choice {
            value: a.id,
            title: a.name.clone().into(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{account, category};

    #[test]
    fn category_choices_keep_order_and_names() {
        let choices = category_choices(&[category(4, "Gas"), category(1, "Other")]);
        let titles: Vec<&str> = choices.iter().map(|c| c.title.as_ref()).collect();
        assert_eq!(titles, ["Gas", "Other"]);
    }

    #[test]
    fn account_choices_select_account_ids() {
        let choices = account_choices(&[account(3, "Chase", true)]);
        assert_eq!(choices[0].value, AccountId(3));
    }
}
