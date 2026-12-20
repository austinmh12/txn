//! User-facing status lines and confirmation prompts, worded identically in
//! every interface.

mod accounts;
mod auto_backup;
mod backup;
mod budgets;
mod categories;
mod checklist;
mod empty;
mod groups;
mod import;
mod import_profiles;
mod low_balance;
mod net_worth;
mod reconcile;
mod repeats;
mod sessions;
mod settings;
mod signin;
mod suggestions;
mod summary;
mod sync;
mod transactions;
mod transfers;
mod two_factor;
mod undo;

pub use accounts::*;
pub use auto_backup::*;
pub use backup::*;
pub use budgets::*;
pub use categories::*;
pub use checklist::*;
pub use empty::*;
pub use groups::*;
pub use import::*;
pub use import_profiles::*;
pub use low_balance::*;
pub use net_worth::*;
pub use reconcile::*;
pub use repeats::*;
pub use sessions::*;
pub use settings::*;
pub use signin::*;
pub use suggestions::*;
pub use summary::*;
pub use sync::*;
pub use transactions::*;
pub use transfers::*;
pub use two_factor::*;
pub use undo::*;

/// `"1 transaction"`, `"3 transactions"`, `"1,234 transactions"`.
#[must_use]
pub fn plural(count: usize, noun: &str) -> String {
    let suffix = if count == 1 { "" } else { "s" };
    format!("{} {noun}{suffix}", group_digits(count))
}

/// `count` with thousands separators: `"1,234"`.
fn group_digits(count: usize) -> String {
    let digits = count.to_string();
    let mut grouped = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    grouped
}

/// `"1 category"`, `"3 categories"` (`plural` would give "categorys").
fn categories(count: usize) -> String {
    if count == 1 {
        "1 category".to_owned()
    } else {
        format!("{} categories", group_digits(count))
    }
}

/// `text` with its first letter in upper case, for showing an error
/// message on its own.
#[must_use]
pub fn capitalise(text: &str) -> String {
    let mut chars = text.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

/// `"a, b and c"`, skipping empty parts.
fn list_and(parts: &[String]) -> String {
    let parts: Vec<&str> = parts
        .iter()
        .map(String::as_str)
        .filter(|p| !p.is_empty())
        .collect();
    match parts.split_last() {
        None => String::new(),
        Some((last, [])) => (*last).to_owned(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capitalise_upper_cases_the_first_letter() {
        assert_eq!(capitalise("the end"), "The end");
    }

    #[test]
    fn plural_singular() {
        assert_eq!(plural(1, "transaction"), "1 transaction");
    }

    #[test]
    fn plural_many() {
        assert_eq!(plural(3, "repeat"), "3 repeats");
    }

    #[test]
    fn plural_zero() {
        assert_eq!(plural(0, "repeat"), "0 repeats");
    }

    #[test]
    fn plural_groups_thousands() {
        assert_eq!(plural(1_234_567, "row"), "1,234,567 rows");
    }

    #[test]
    fn plural_leaves_hundreds_alone() {
        assert_eq!(plural(999, "row"), "999 rows");
    }
}
