//! Messages about syncing with the server.

/// Status when the automatic check for changes on other devices fails, e.g.
/// `"Could not check for changes: connection refused"`. Shown once per run
/// of failures.
#[must_use]
pub fn sync_check_failed(detail: &str) -> String {
    format!("Could not check for changes: {detail}")
}

/// Status when settings changed on another device can't be loaded, e.g.
/// `"Could not load settings: timed out"`.
#[must_use]
pub fn settings_load_failed(detail: &str) -> String {
    format!("Could not load settings: {detail}")
}

/// Error when nothing answers at the server address, e.g.
/// `"Could not reach the server at https://budget.example.com"`.
#[must_use]
pub fn server_unreachable(server: &str) -> String {
    format!("Could not reach the server at {server}")
}

/// Shown (by the server at startup, and to the admin) when the database is
/// missing migrations this build needs.
#[must_use]
pub const fn schema_out_of_date() -> &'static str {
    "The database schema is out of date. Ask the admin to run `txn-admin migrate` \
     with the database owner's credentials, then start the server again."
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sync_check_failed_gives_the_reason() {
        assert_eq!(
            sync_check_failed("connection refused"),
            "Could not check for changes: connection refused"
        );
    }

    #[test]
    fn settings_load_failed_gives_the_reason() {
        assert_eq!(
            settings_load_failed("timed out"),
            "Could not load settings: timed out"
        );
    }

    #[test]
    fn server_unreachable_names_the_server() {
        assert_eq!(
            server_unreachable("https://budget.example.com"),
            "Could not reach the server at https://budget.example.com"
        );
    }

    #[test]
    fn schema_out_of_date_names_the_admin_command() {
        assert!(schema_out_of_date().contains("txn-admin migrate"));
    }
}
