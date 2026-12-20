//! Category groups (pure, wasm-safe): a named set of categories, e.g. "Food"
//! over "Groceries" and "Restaurants".
//!
//! A category sits in at most one group; the built-in "Other" and "Start"
//! may sit in one too (they still can't be renamed or deleted). Group names
//! are unique per user ignoring case. Groups are made by typing a new name
//! in a category's Group dialog ([`GroupForm`]) and stay, even empty, until
//! deleted; deleting one leaves its categories ungrouped.
//!
//! What each page draws comes from here and from
//! [`details`](crate::details) / [`budgets`](crate::budgets):
//!
//! - Categories page: [`category_rows`] (groups with their categories under
//!   them, then the ungrouped categories, all alphabetical), each row's
//!   [`CategoryRow::label`], [`group_of`] for the Group column and
//!   [`GroupForm`] for the dialog.
//! - Summary tables: [`Details::grouped_rows`](crate::details::Details::grouped_rows).

use crate::api::CategoryGroupChange;
use crate::matching::Named;
use crate::messages;
use crate::model::{Category, CategoryGroup, CategoryGroupId, CategoryId};

impl Named for CategoryGroup {
    fn name(&self) -> &str {
        &self.name
    }
}

/// The group `category` sits in, if any.
#[must_use]
pub fn group_of(groups: &[CategoryGroup], category: CategoryId) -> Option<&CategoryGroup> {
    groups.iter().find(|g| g.categories.contains(&category))
}

/// The group with `id`.
#[must_use]
pub fn find_group(groups: &[CategoryGroup], id: CategoryGroupId) -> Option<&CategoryGroup> {
    groups.iter().find(|g| g.id == id)
}

/// One row of the Categories page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CategoryRow<'a> {
    /// A group heading; its categories follow it.
    Group(&'a CategoryGroup),
    /// A category; `grouped` when it is listed under its group.
    Category {
        /// The category.
        category: &'a Category,
        /// Whether it sits under a group row (drawn indented).
        grouped: bool,
    },
}

impl CategoryRow<'_> {
    /// The row's first cell: `Food (2 categories)` for a group, the name
    /// after [`messages::MEMBER_INDENT`] for a grouped category, the plain
    /// name otherwise.
    #[must_use]
    pub fn label(&self) -> String {
        match self {
            Self::Group(group) => messages::group_row_label(group),
            Self::Category {
                category,
                grouped: true,
            } => messages::member_label(&category.name),
            Self::Category { category, .. } => category.name.clone(),
        }
    }

    /// The category of a category row.
    #[must_use]
    pub const fn category(&self) -> Option<&Category> {
        match self {
            Self::Category { category, .. } => Some(category),
            Self::Group(_) => None,
        }
    }

    /// The group of a group row.
    #[must_use]
    pub const fn group(&self) -> Option<&CategoryGroup> {
        match self {
            Self::Group(group) => Some(group),
            Self::Category { .. } => None,
        }
    }
}

/// The Categories page's rows for the filter `text` (blank shows
/// everything): each group followed by its categories, and the ungrouped
/// categories, groups and ungrouped categories mixed alphabetically
/// ignoring case (members alphabetical too). A group is listed when its
/// name or one of its categories' names contains the text (ignoring case);
/// under a matching group name every member is listed, otherwise only the
/// matching ones.
#[must_use]
pub fn category_rows<'a>(
    categories: &'a [Category],
    groups: &'a [CategoryGroup],
    text: &str,
) -> Vec<CategoryRow<'a>> {
    let needle = text.trim().to_lowercase();
    let matches = |name: &str| name.to_lowercase().contains(&needle);
    let mut tops: Vec<(String, Vec<CategoryRow<'a>>)> = Vec::new();
    for group in groups {
        let group_matches = matches(&group.name);
        let mut members: Vec<&Category> = categories
            .iter()
            .filter(|c| group.categories.contains(&c.id))
            .filter(|c| group_matches || matches(&c.name))
            .collect();
        if !group_matches && members.is_empty() {
            continue;
        }
        members.sort_by_cached_key(|c| c.name.to_lowercase());
        let mut rows = vec![CategoryRow::Group(group)];
        rows.extend(members.into_iter().map(|category| CategoryRow::Category {
            category,
            grouped: true,
        }));
        tops.push((group.name.to_lowercase(), rows));
    }
    for category in categories {
        if group_of(groups, category.id).is_none() && matches(&category.name) {
            tops.push((
                category.name.to_lowercase(),
                vec![CategoryRow::Category {
                    category,
                    grouped: false,
                }],
            ));
        }
    }
    tops.sort_by(|a, b| a.0.cmp(&b.0));
    tops.into_iter().flat_map(|(_, rows)| rows).collect()
}

/// The Group dialog of one category: the group's name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupForm {
    /// The category being moved.
    pub category: CategoryId,
    /// Group name text; blank means no group. A name matching an existing
    /// group (ignoring case) joins it, a new one makes a group.
    pub name: String,
}

impl GroupForm {
    /// A dialog for `category`, prefilled with its current group's name.
    #[must_use]
    pub fn new(category: CategoryId, groups: &[CategoryGroup]) -> Self {
        Self {
            category,
            name: group_of(groups, category)
                .map(|g| g.name.clone())
                .unwrap_or_default(),
        }
    }

    /// What Save sends (`PUT /categories/{id}/group`): the trimmed name,
    /// `None` when blank.
    #[must_use]
    pub fn to_change(&self) -> CategoryGroupChange {
        let name = self.name.trim();
        CategoryGroupChange {
            group: (!name.is_empty()).then(|| name.to_owned()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::fixtures::{category, group};

    fn categories() -> Vec<Category> {
        vec![
            category(1, "Dining"),
            category(2, "Fuel"),
            category(3, "Groceries"),
            category(4, "Other"),
        ]
    }

    fn food(categories: &[Category]) -> CategoryGroup {
        group(10, "Food", &[&categories[0], &categories[2]])
    }

    fn labels(rows: &[CategoryRow<'_>]) -> Vec<String> {
        rows.iter().map(CategoryRow::label).collect()
    }

    #[test]
    fn rows_put_members_under_their_group_alphabetically() {
        let categories = categories();
        let groups = [food(&categories)];
        assert_eq!(
            labels(&category_rows(&categories, &groups, "")),
            [
                "Food (2 categories)",
                "\u{a0}\u{a0}\u{a0}Dining",
                "\u{a0}\u{a0}\u{a0}Groceries",
                "Fuel",
                "Other"
            ]
        );
    }

    #[test]
    fn a_member_match_keeps_its_group_heading() {
        let categories = categories();
        let groups = [food(&categories)];
        assert_eq!(
            labels(&category_rows(&categories, &groups, "groc")),
            ["Food (2 categories)", "\u{a0}\u{a0}\u{a0}Groceries"]
        );
    }

    #[test]
    fn a_group_name_match_lists_every_member() {
        let categories = categories();
        let groups = [food(&categories)];
        assert_eq!(category_rows(&categories, &groups, "FOO").len(), 3);
    }

    #[test]
    fn an_empty_group_is_still_listed() {
        let categories = categories();
        let groups = [group(11, "Travel", &[])];
        assert_eq!(
            labels(&category_rows(&categories, &groups, "trav")),
            ["Travel (0 categories)"]
        );
    }

    #[test]
    fn group_of_finds_the_members_group() {
        let categories = categories();
        let groups = [food(&categories)];
        assert_eq!(
            group_of(&groups, CategoryId(3)).map(|g| g.name.as_str()),
            Some("Food")
        );
    }

    #[test]
    fn form_prefills_the_current_group() {
        let categories = categories();
        let groups = [food(&categories)];
        assert_eq!(GroupForm::new(CategoryId(1), &groups).name, "Food");
    }

    #[test]
    fn blank_form_means_no_group() {
        let form = GroupForm {
            category: CategoryId(1),
            name: "  ".into(),
        };
        assert_eq!(form.to_change().group, None);
    }

    #[test]
    fn form_trims_the_name() {
        let form = GroupForm {
            category: CategoryId(1),
            name: " Food ".into(),
        };
        assert_eq!(form.to_change().group.as_deref(), Some("Food"));
    }
}
