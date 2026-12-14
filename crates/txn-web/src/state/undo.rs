//! Settings → Your data → Undo…: the list of restore points and the
//! confirmation step.
//!
//! The list is fetched each time the dialog opens. Choosing a point asks
//! [`messages::confirm_undo`]; confirming sends `POST /api/undo/{id}`. No
//! password is needed. Times use the browser's zone, passed in as `now`.

use chrono::{DateTime, FixedOffset};
use txn_core::UndoId;
use txn_core::messages::{self, NO_UNDO};
use txn_core::undo::{UndoPoint, UndoSummary};

use super::api::{ApiError, ApiRequest};
use super::status::Status;

/// One row of the restore point list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UndoRow {
    /// The point to choose.
    pub id: UndoId,
    /// What was done.
    pub label: String,
    /// When, e.g. `3:42 PM`.
    pub time: String,
    /// `2 changes since`, when there were any.
    pub since: Option<String>,
}

/// The undo dialog: loading, the list, or the confirmation of one point.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct UndoDialog {
    /// The loaded points, newest first; `None` while loading.
    pub points: Option<Vec<UndoPoint>>,
    /// The point being confirmed.
    pub chosen: Option<UndoPoint>,
    /// Whether the undo request is in flight.
    pub busy: bool,
    /// Why the last request failed.
    pub error: Option<String>,
}

/// The request listing the restore points (sent when the dialog opens).
pub fn list_request() -> ApiRequest {
    ApiRequest::undo_points()
}

/// Status after a successful undo.
pub fn undone_status(summary: &UndoSummary) -> Status {
    Status::success(messages::undone(&summary.point))
}

impl UndoDialog {
    /// The dialog as just opened, waiting for the list.
    pub fn loading() -> Self {
        Self::default()
    }

    /// Whether the list is still being fetched.
    pub fn is_loading(&self) -> bool {
        self.points.is_none() && self.error.is_none()
    }

    /// Records the fetched list.
    pub fn loaded(&mut self, points: Vec<UndoPoint>) {
        self.points = Some(points);
        self.error = None;
    }

    /// The rows to list, newest first.
    pub fn rows(&self, now: DateTime<FixedOffset>) -> Vec<UndoRow> {
        self.points
            .iter()
            .flatten()
            .map(|point| UndoRow {
                id: point.id,
                label: point.label.clone(),
                time: messages::undo_time(point, now),
                since: messages::changes_since(point),
            })
            .collect()
    }

    /// The note for an empty list, once loaded.
    pub fn empty_note(&self) -> Option<&'static str> {
        self.points
            .as_ref()
            .is_some_and(Vec::is_empty)
            .then_some(NO_UNDO)
    }

    /// Picks a point from the list to confirm.
    pub fn choose(&mut self, id: UndoId) {
        if self.busy {
            return;
        }
        self.chosen = self
            .points
            .iter()
            .flatten()
            .find(|point| point.id == id)
            .cloned();
        self.error = None;
    }

    /// Goes back from the confirmation to the list.
    pub fn back(&mut self) {
        if !self.busy {
            self.chosen = None;
            self.error = None;
        }
    }

    /// The confirmation question for the chosen point.
    pub fn confirm_text(&self, now: DateTime<FixedOffset>) -> Option<String> {
        self.chosen
            .as_ref()
            .map(|point| messages::confirm_undo(point, now))
    }

    /// The request undoing the chosen point, marking the dialog busy.
    /// `None` when nothing is chosen or a request is already running.
    pub fn begin(&mut self) -> Option<ApiRequest> {
        if self.busy {
            return None;
        }
        let id = self.chosen.as_ref()?.id;
        self.busy = true;
        self.error = None;
        Some(ApiRequest::undo(id))
    }

    /// Records a failed request; returns `true` when the session ended
    /// (401). A 404 means the point is gone: it leaves the list and the
    /// dialog returns to it.
    pub fn failed(&mut self, error: &ApiError) -> bool {
        self.busy = false;
        if error.is_unauthorized() {
            return true;
        }
        if matches!(error, ApiError::Server { status: 404, .. })
            && let Some(gone) = self.chosen.take()
            && let Some(points) = &mut self.points
        {
            points.retain(|point| point.id != gone.id);
        }
        self.error = Some(error.to_string());
        false
    }
}

#[cfg(test)]
#[path = "tests/undo.rs"]
mod tests;
