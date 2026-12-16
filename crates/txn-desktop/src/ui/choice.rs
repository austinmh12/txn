//! Items for gpui-component `Select` dropdowns.

use std::ops::RangeInclusive;

use gpui_kit::SharedString;
use gpui_kit::component::select::SelectItem;
use txn_core::schedule::Interval;
use txn_core::{Account, AccountId, Category, CategoryId, MONTH_NAMES, StartPage};

use crate::ui::app::Page;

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

/// "Never" then each repeat interval, for the Entry form's Repeat field.
pub fn repeat_choices() -> Vec<Choice<Option<Interval>>> {
    std::iter::once(Choice {
        value: None,
        title: "Never".into(),
    })
    .chain(Interval::ALL.map(|interval| Choice {
        value: Some(interval),
        title: interval.label().into(),
    }))
    .collect()
}

/// Each repeat interval, for the repeat editor's unit.
pub fn interval_choices() -> Vec<Choice<Interval>> {
    Interval::ALL
        .map(|interval| Choice {
            value: interval,
            title: interval.label().into(),
        })
        .to_vec()
}

/// January to December, valued by month number (1 = January).
pub fn month_choices() -> Vec<Choice<u32>> {
    (1..)
        .zip(MONTH_NAMES)
        .map(|(value, name)| Choice {
            value,
            title: name.into(),
        })
        .collect()
}

/// Every page a window can open on ([`StartPage::ALL`]), in tab order, for the
/// Settings page's start page.
pub fn page_choices() -> Vec<Choice<Page>> {
    StartPage::ALL
        .into_iter()
        .map(Page::from)
        .map(|page| Choice {
            value: page,
            title: page.label().into(),
        })
        .collect()
}

/// One entry per year in `years`, oldest first.
pub fn year_choices(years: RangeInclusive<i32>) -> Vec<Choice<i32>> {
    years
        .map(|year| Choice {
            value: year,
            title: year.to_string().into(),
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

    #[test]
    fn repeat_choices_start_with_never() {
        let titles: Vec<String> = repeat_choices()
            .iter()
            .map(|c| c.title.to_string())
            .collect();
        assert_eq!(titles, ["Never", "Day", "Week", "Month", "Year"]);
    }

    #[test]
    fn month_choices_run_january_to_december() {
        let choices = month_choices();
        let ends = (choices.first().cloned(), choices.last().cloned());
        assert_eq!(
            ends,
            (
                Some(Choice {
                    value: 1,
                    title: "January".into()
                }),
                Some(Choice {
                    value: 12,
                    title: "December".into()
                })
            )
        );
    }

    #[test]
    fn page_choices_list_every_start_page_in_tab_order() {
        let values: Vec<Page> = page_choices().iter().map(|c| c.value).collect();
        assert_eq!(values, StartPage::ALL.map(Page::from));
    }

    #[test]
    fn page_choices_show_tab_labels() {
        let titles: Vec<String> = page_choices().iter().map(|c| c.title.to_string()).collect();
        assert_eq!(titles, StartPage::ALL.map(|p| p.label().to_owned()));
    }

    #[test]
    fn year_choices_list_every_year_in_range() {
        let titles: Vec<String> = year_choices(2024..=2026)
            .iter()
            .map(|c| c.title.to_string())
            .collect();
        assert_eq!(titles, ["2024", "2025", "2026"]);
    }
}
