//! Messages for import profiles: a bank's saved column mapping, rows to
//! skip and default account (see [`crate::import_profiles`]).

use crate::import_profiles::MAX_PROFILE_NAME_CHARS;

/// Label of the Import page's profile picker.
pub const PROFILE_LABEL: &str = "Profile";

/// The picker's entry for reading a file without a profile.
pub const NO_PROFILE: &str = "No profile";

/// Hint beside the profile picker.
pub const PROFILE_HINT: &str = "A profile reads a bank's file the same way every time: \
     header, rows to skip, columns and default account.";

/// The picker's note when the user has no profiles yet.
pub const NO_PROFILES_YET: &str =
    "No profiles yet: set up the columns and default account, then save them as a profile.";

/// Button that saves the current options, columns and default account as a
/// profile.
pub const SAVE_PROFILE_BUTTON: &str = "Save as profile…";

/// Title of the dialog that names a new profile.
pub const SAVE_PROFILE_TITLE: &str = "Save import profile";

/// Label of the profile name box.
pub const PROFILE_NAME_LABEL: &str = "Profile name";

/// Button that saves the named profile.
pub const SAVE_PROFILE: &str = "Save profile";

/// Button that deletes the chosen profile.
pub const DELETE_PROFILE_BUTTON: &str = "Delete profile";

/// Error for a blank profile name.
pub const PROFILE_NAME_MISSING: &str = "Give the profile a name";

/// Error for a profile saved before the required columns are mapped.
pub const PROFILE_MISSING_COLUMNS: &str =
    "Map the Date, Description and Amount columns before saving a profile";

/// Error for a profile name over [`MAX_PROFILE_NAME_CHARS`] characters.
#[must_use]
pub fn profile_name_too_long() -> String {
    format!("A profile name can be at most {MAX_PROFILE_NAME_CHARS} characters")
}

/// Status after saving a profile: `Saved profile "Chase checking"`, or
/// `Updated profile "Chase checking"` when one of that name was replaced.
#[must_use]
pub fn profile_saved(name: &str, replaced: bool) -> String {
    if replaced {
        format!("Updated profile \"{name}\"")
    } else {
        format!("Saved profile \"{name}\"")
    }
}

/// Status after deleting a profile: `Deleted profile "Chase checking"`.
#[must_use]
pub fn profile_deleted(name: &str) -> String {
    format!("Deleted profile \"{name}\"")
}

/// Confirmation before saving over a profile of the same name (ignoring
/// case).
#[must_use]
pub fn confirm_replace_profile(name: &str) -> String {
    format!("Replace the profile \"{name}\" with these settings?")
}

/// Confirmation before deleting a profile.
#[must_use]
pub fn confirm_delete_profile(name: &str) -> String {
    format!("Delete the profile \"{name}\"? Transactions already imported stay.")
}

/// Status after picking a profile: `Read "bank.csv" with profile "Chase
/// checking"`.
#[must_use]
pub fn profile_applied(profile: &str, file_name: &str) -> String {
    format!("Read \"{file_name}\" with profile \"{profile}\"")
}

/// Status when a picked profile maps columns the file doesn't have:
/// `Profile "Chase checking" maps more columns than "bank.csv" has: check the
/// columns`.
#[must_use]
pub fn profile_columns_missing(profile: &str, file_name: &str) -> String {
    format!("Profile \"{profile}\" maps more columns than \"{file_name}\" has: check the columns")
}

/// Backup error for a profile that can't be saved: `Import profile 2 in the
/// backup: Give the profile a name`.
#[must_use]
pub fn backup_bad_profile(index: usize, error: &str) -> String {
    format!("Import profile {index} in the backup: {error}")
}

/// Backup error for two profiles with one name (ignoring case).
#[must_use]
pub fn backup_duplicate_profile(name: &str) -> String {
    format!("The backup lists the import profile \"{name}\" more than once")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_says_whether_it_replaced_one() {
        assert_eq!(profile_saved("Chase", false), "Saved profile \"Chase\"");
        assert_eq!(profile_saved("Chase", true), "Updated profile \"Chase\"");
    }

    #[test]
    fn too_long_names_the_limit() {
        assert_eq!(
            profile_name_too_long(),
            "A profile name can be at most 60 characters"
        );
    }

    #[test]
    fn applied_names_profile_and_file() {
        assert_eq!(
            profile_applied("Chase checking", "bank.csv"),
            "Read \"bank.csv\" with profile \"Chase checking\""
        );
    }

    #[test]
    fn delete_prompt_reassures_about_imported_rows() {
        assert_eq!(
            confirm_delete_profile("Chase"),
            "Delete the profile \"Chase\"? Transactions already imported stay."
        );
    }
}
