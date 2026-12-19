//! Import profiles: a bank's import settings saved under a name ("Chase
//! checking") so a monthly import is one step.
//!
//! A profile holds how its files are read ([`CsvOptions`]: header and rows to
//! skip), which columns fill which fields ([`ColumnMap`]) and the default
//! account. Profiles are per user and stored on the server, so every app sees
//! the same ones (unfinished imports, [`ImportDraft`](crate::import::ImportDraft),
//! stay on the device). Names are unique per user ignoring case: saving a
//! profile under a name in use replaces that profile.
//!
//! On the Import page the user picks a profile after choosing a file:
//! [`ImportProfile::columns_for`] fits its columns to the file, the UI sets
//! the options, columns and default account and loads the rows straight away
//! when the mapping is complete. Texts are in
//! [`messages`](crate::messages) (`PROFILE_LABEL`, `profile_saved`, …).

use serde::{Deserialize, Serialize};

use crate::import::{ColumnMap, CsvOptions, Field};
use crate::messages;
use crate::model::{ImportProfileId, names_match};

/// Longest profile name, in characters.
pub const MAX_PROFILE_NAME_CHARS: usize = 60;

/// A saved import profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportProfile {
    /// Database id.
    pub id: ImportProfileId,
    /// Name, unique per user ignoring case.
    pub name: String,
    /// How the file is read.
    #[serde(default)]
    pub options: CsvOptions,
    /// Which file column fills each field.
    #[serde(default)]
    pub columns: ColumnMap,
    /// Default account; blank for none.
    #[serde(default)]
    pub default_account: String,
}

/// A profile to save (`PUT /api/import-profiles`), also the form a backup
/// keeps profiles in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportProfileDraft {
    /// Name; trimmed when saved.
    pub name: String,
    /// How the file is read.
    #[serde(default)]
    pub options: CsvOptions,
    /// Which file column fills each field.
    #[serde(default)]
    pub columns: ColumnMap,
    /// Default account; blank for none.
    #[serde(default)]
    pub default_account: String,
}

/// Why a profile can't be saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
pub enum ProfileError {
    /// The name is blank.
    #[error("{}", messages::PROFILE_NAME_MISSING)]
    MissingName,
    /// The name is over [`MAX_PROFILE_NAME_CHARS`] characters.
    #[error("{}", messages::profile_name_too_long())]
    NameTooLong,
    /// Date, Description or Amount has no column.
    #[error("{}", messages::PROFILE_MISSING_COLUMNS)]
    MissingColumns,
}

/// Response to `PUT /api/import-profiles`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileSaved {
    /// The profile as saved.
    pub profile: ImportProfile,
    /// Whether it replaced a profile of the same name (ignoring case).
    pub replaced: bool,
}

impl ProfileSaved {
    /// The status line: [`messages::profile_saved`].
    #[must_use]
    pub fn message(&self) -> String {
        messages::profile_saved(&self.profile.name, self.replaced)
    }
}

impl ImportProfileDraft {
    /// A draft from the Import page's current settings. The name and
    /// default account are trimmed.
    #[must_use]
    pub fn new(name: &str, options: CsvOptions, columns: ColumnMap, default_account: &str) -> Self {
        Self {
            name: name.trim().to_owned(),
            options,
            columns,
            default_account: default_account.trim().to_owned(),
        }
    }

    /// Checks the draft can be saved.
    ///
    /// # Errors
    ///
    /// [`ProfileError::MissingName`], [`ProfileError::NameTooLong`] or
    /// [`ProfileError::MissingColumns`].
    pub fn validate(&self) -> Result<(), ProfileError> {
        let name = self.name.trim();
        if name.is_empty() {
            return Err(ProfileError::MissingName);
        }
        if name.chars().count() > MAX_PROFILE_NAME_CHARS {
            return Err(ProfileError::NameTooLong);
        }
        if !self.columns.missing_required().is_empty() {
            return Err(ProfileError::MissingColumns);
        }
        Ok(())
    }

    /// The confirmation to show before saving: `Some` when `profiles` already
    /// has one of this name (ignoring case), which saving replaces.
    #[must_use]
    pub fn replace_prompt(&self, profiles: &[ImportProfile]) -> Option<String> {
        find_profile(profiles, &self.name).map(|p| messages::confirm_replace_profile(&p.name))
    }
}

impl ImportProfile {
    /// The profile as a draft, e.g. for a backup.
    #[must_use]
    pub fn draft(&self) -> ImportProfileDraft {
        ImportProfileDraft {
            name: self.name.clone(),
            options: self.options,
            columns: self.columns,
            default_account: self.default_account.clone(),
        }
    }

    /// The profile's columns for a file with `column_count` columns: a
    /// field mapped past the file's last column is left unmapped. The
    /// second value is `false` when that happened, so the UI can say so
    /// ([`messages::profile_columns_missing`]).
    #[must_use]
    pub fn columns_for(&self, column_count: usize) -> (ColumnMap, bool) {
        let mut columns = self.columns;
        let mut fits = true;
        for field in Field::ALL {
            if columns.get(field).is_some_and(|c| c >= column_count) {
                columns.set(field, None);
                fits = false;
            }
        }
        (columns, fits)
    }

    /// The status after picking this profile for `file_name`:
    /// [`messages::profile_applied`], or
    /// [`messages::profile_columns_missing`] when `fits` is false.
    #[must_use]
    pub fn applied_message(&self, file_name: &str, fits: bool) -> String {
        let file_name = file_name.rsplit(['/', '\\']).next().unwrap_or(file_name);
        if fits {
            messages::profile_applied(&self.name, file_name)
        } else {
            messages::profile_columns_missing(&self.name, file_name)
        }
    }
}

/// The profile named `name`, ignoring case and surrounding spaces.
#[must_use]
pub fn find_profile<'a>(profiles: &'a [ImportProfile], name: &str) -> Option<&'a ImportProfile> {
    profiles.iter().find(|p| names_match(&p.name, name))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bank_columns() -> ColumnMap {
        let mut columns = ColumnMap::default();
        columns.set(Field::Date, Some(0));
        columns.set(Field::Description, Some(2));
        columns.set(Field::Amount, Some(3));
        columns
    }

    fn profile(name: &str) -> ImportProfile {
        ImportProfile {
            id: ImportProfileId(1),
            name: name.to_owned(),
            options: CsvOptions {
                has_header: true,
                skip_rows: 2,
            },
            columns: bank_columns(),
            default_account: "Checking".to_owned(),
        }
    }

    mod validate {
        use super::*;

        fn draft(name: &str) -> ImportProfileDraft {
            ImportProfileDraft::new(name, CsvOptions::default(), bank_columns(), "Checking")
        }

        #[test]
        fn accepts_a_named_profile_with_the_required_columns() {
            assert_eq!(draft("Chase checking").validate(), Ok(()));
        }

        #[test]
        fn new_trims_name_and_account() {
            let draft = ImportProfileDraft::new(
                "  Chase ",
                CsvOptions::default(),
                bank_columns(),
                " Checking ",
            );
            assert_eq!(
                (draft.name.as_str(), draft.default_account.as_str()),
                ("Chase", "Checking")
            );
        }

        #[test]
        fn refuses_a_blank_name() {
            assert_eq!(draft("   ").validate(), Err(ProfileError::MissingName));
        }

        #[test]
        fn refuses_a_name_over_the_limit() {
            let long = "x".repeat(MAX_PROFILE_NAME_CHARS + 1);
            assert_eq!(draft(&long).validate(), Err(ProfileError::NameTooLong));
        }

        #[test]
        fn counts_characters_not_bytes() {
            let long = "é".repeat(MAX_PROFILE_NAME_CHARS);
            assert_eq!(draft(&long).validate(), Ok(()));
        }

        #[test]
        fn refuses_missing_required_columns() {
            let mut draft = draft("Chase");
            draft.columns.set(Field::Amount, None);
            assert_eq!(draft.validate(), Err(ProfileError::MissingColumns));
        }

        #[test]
        fn errors_read_as_messages() {
            assert_eq!(
                ProfileError::MissingName.to_string(),
                messages::PROFILE_NAME_MISSING
            );
        }
    }

    mod replace_prompt {
        use super::*;

        #[test]
        fn asks_when_the_name_is_taken_ignoring_case() {
            let draft = ImportProfileDraft::new(
                "chase CHECKING",
                CsvOptions::default(),
                bank_columns(),
                "",
            );
            assert_eq!(
                draft.replace_prompt(&[profile("Chase checking")]),
                Some(messages::confirm_replace_profile("Chase checking"))
            );
        }

        #[test]
        fn says_nothing_for_a_new_name() {
            let draft = ImportProfileDraft::new("Amex", CsvOptions::default(), bank_columns(), "");
            assert_eq!(draft.replace_prompt(&[profile("Chase checking")]), None);
        }
    }

    mod columns_for {
        use super::*;

        #[test]
        fn keeps_columns_the_file_has() {
            assert_eq!(profile("Chase").columns_for(4), (bank_columns(), true));
        }

        #[test]
        fn drops_columns_past_the_files_last() {
            let (columns, fits) = profile("Chase").columns_for(3);
            assert_eq!(
                (
                    columns.get(Field::Description),
                    columns.get(Field::Amount),
                    fits
                ),
                (Some(2), None, false)
            );
        }
    }

    #[test]
    fn applied_message_shows_just_the_file_name() {
        assert_eq!(
            profile("Chase").applied_message("C:\\Downloads\\bank.csv", true),
            messages::profile_applied("Chase", "bank.csv")
        );
    }

    #[test]
    fn applied_message_warns_when_columns_were_dropped() {
        assert_eq!(
            profile("Chase").applied_message("bank.csv", false),
            messages::profile_columns_missing("Chase", "bank.csv")
        );
    }

    #[test]
    fn find_ignores_case_and_spaces() {
        let profiles = [profile("Chase checking"), profile("Amex")];
        assert_eq!(
            find_profile(&profiles, " amex ").map(|p| p.name.as_str()),
            Some("Amex")
        );
    }

    #[test]
    fn draft_round_trips_through_json_with_defaults() {
        let draft: ImportProfileDraft = serde_json::from_str(r#"{"name":"Chase"}"#).unwrap();
        assert_eq!(
            draft,
            ImportProfileDraft {
                name: "Chase".into(),
                options: CsvOptions::default(),
                columns: ColumnMap::default(),
                default_account: String::new(),
            }
        );
    }

    #[test]
    fn profile_draft_copies_every_field() {
        let p = profile("Chase");
        let d = p.draft();
        assert_eq!(
            (d.name, d.options, d.columns, d.default_account),
            (p.name, p.options, p.columns, p.default_account)
        );
    }
}
