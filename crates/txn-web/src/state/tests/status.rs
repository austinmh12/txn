use super::*;
use crate::state::api::ApiError;

#[test]
fn success_keeps_text() {
    assert_eq!(
        Status::success("Saved"),
        Status {
            kind: StatusKind::Success,
            text: "Saved".into()
        }
    );
}

#[test]
fn error_uses_display_text() {
    let status = Status::error(&ApiError::Network("offline".into()));
    assert_eq!(status.text, "could not reach the server: offline");
}

#[test]
fn error_kind_is_error() {
    assert_eq!(
        Status::error(&ApiError::Network(String::new())).kind,
        StatusKind::Error
    );
}

#[test]
fn css_class_reflects_kind() {
    assert_eq!(
        [
            StatusKind::Success.css_class(),
            StatusKind::Error.css_class()
        ],
        ["status ok", "status err"]
    );
}
