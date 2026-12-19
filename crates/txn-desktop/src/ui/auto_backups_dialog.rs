//! Content of the Automatic backups dialog on the Settings page (Your data
//! → Automatic backups…).
//!
//! Shows [`AUTO_BACKUPS_HINT`], then the server's daily backups newest
//! first (date and what each holds) with Download and Restore buttons, or
//! [`NO_AUTO_BACKUPS`]. The dialog only reports [`AutoBackupsEvent`]s; the
//! app fetches the backup, then saves it or opens the Restore password
//! dialog with it. [`AutoBackupsDialog::finished`] re-enables the buttons
//! and shows any error.

use gpui_kit::component::button::Button;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, EventEmitter, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, Styled as _, Window, div, px,
};
use txn_core::auto_backup::{AutoBackup, AutoBackupId};
use txn_core::messages::{AUTO_BACKUPS_HINT, DOWNLOAD_BUTTON, NO_AUTO_BACKUPS, RESTORE};

use crate::auto_backup_flow::rows;
use crate::ui::row_id;

/// What the dialog reports to the page that opened it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutoBackupsEvent {
    /// Save this backup to a file.
    Download(AutoBackup),
    /// Restore this backup (asks for the password).
    Restore(AutoBackup),
}

/// The dialog's content.
pub struct AutoBackupsDialog {
    backups: Vec<AutoBackup>,
    /// A backup is being fetched.
    busy: bool,
    /// Why the last attempt failed.
    error: Option<String>,
}

impl EventEmitter<AutoBackupsEvent> for AutoBackupsDialog {}

impl AutoBackupsDialog {
    /// Creates the dialog listing `backups` (newest first).
    pub fn new(backups: Vec<AutoBackup>) -> Self {
        Self {
            backups,
            busy: false,
            error: None,
        }
    }

    /// The error shown, if any.
    #[cfg(test)]
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    fn listed(&self, id: AutoBackupId) -> Option<AutoBackup> {
        self.backups.iter().find(|backup| backup.id == id).copied()
    }

    /// Reports a Download of backup `id` (ignored while busy or unlisted).
    pub fn download(&mut self, id: AutoBackupId, cx: &mut Context<Self>) {
        self.report(id, AutoBackupsEvent::Download, cx);
    }

    /// Reports a Restore of backup `id` (ignored while busy or unlisted).
    pub fn restore(&mut self, id: AutoBackupId, cx: &mut Context<Self>) {
        self.report(id, AutoBackupsEvent::Restore, cx);
    }

    fn report(
        &mut self,
        id: AutoBackupId,
        event: fn(AutoBackup) -> AutoBackupsEvent,
        cx: &mut Context<Self>,
    ) {
        if self.busy {
            return;
        }
        let Some(backup) = self.listed(id) else {
            return;
        };
        self.busy = true;
        self.error = None;
        cx.emit(event(backup));
        cx.notify();
    }

    /// The app is done with the last request: buttons work again and
    /// `error` (if any) shows.
    pub fn finished(&mut self, error: Option<String>, cx: &mut Context<Self>) {
        self.busy = false;
        self.error = error;
        cx.notify();
    }

    fn render_list(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.backups.is_empty() {
            return div()
                .id("no-auto-backups")
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(NO_AUTO_BACKUPS)
                .into_any_element();
        }
        let list = rows(&self.backups).into_iter().map(|row| {
            let id = row.id;
            h_flex()
                .id(row_id("auto-backup-row", id))
                .gap_3()
                .py_1()
                .border_b_1()
                .border_color(cx.theme().border)
                .child(div().flex_1().min_w_0().text_sm().child(row.line))
                .child(
                    h_flex()
                        .gap_2()
                        .flex_shrink_0()
                        .child(
                            Button::new(row_id("auto-backup-download", id))
                                .label(DOWNLOAD_BUTTON)
                                .small()
                                .disabled(self.busy)
                                .on_click(cx.listener(move |this, _, _, cx| this.download(id, cx))),
                        )
                        .child(
                            Button::new(row_id("auto-backup-restore", id))
                                .label(RESTORE)
                                .small()
                                .disabled(self.busy)
                                .on_click(cx.listener(move |this, _, _, cx| this.restore(id, cx))),
                        ),
                )
        });
        div()
            .max_h(px(360.))
            .child(v_flex().children(list))
            .overflow_y_scrollbar()
            .into_any_element()
    }
}

impl Render for AutoBackupsDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .gap_3()
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(AUTO_BACKUPS_HINT),
            )
            .child(self.render_list(cx))
            .children(self.error.clone().map(|error| {
                div()
                    .id("auto-backups-error")
                    .text_sm()
                    .text_color(cx.theme().danger)
                    .child(error)
            }))
            .child(
                h_flex().justify_end().child(
                    Button::new("auto-backups-close")
                        .label("Close")
                        .on_click(|_, window, cx| {
                            use gpui_kit::component::WindowExt as _;
                            window.close_dialog(cx);
                        }),
                ),
            )
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use chrono::DateTime;
    use gpui_kit::{Entity, TestAppContext, VisualTestContext};
    use txn_core::BackupCounts;

    use super::*;

    fn backup(id: i64) -> AutoBackup {
        AutoBackup {
            id: AutoBackupId(id),
            created_at: DateTime::UNIX_EPOCH,
            counts: BackupCounts::default(),
        }
    }

    fn mount(
        cx: &mut TestAppContext,
        backups: Vec<AutoBackup>,
    ) -> (
        Entity<AutoBackupsDialog>,
        Rc<RefCell<Vec<AutoBackupsEvent>>>,
        &mut VisualTestContext,
    ) {
        cx.update(gpui_kit::init);
        let (dialog, cx) = cx.add_window_view(|_, _| AutoBackupsDialog::new(backups));
        let events = Rc::new(RefCell::new(Vec::new()));
        let sink = events.clone();
        cx.update(|_, cx| {
            cx.subscribe(&dialog, move |_, event: &AutoBackupsEvent, _| {
                sink.borrow_mut().push(*event);
            })
            .detach();
        });
        (dialog, events, cx)
    }

    #[gpui_kit::test]
    fn download_reports_the_backup(cx: &mut TestAppContext) {
        let (dialog, events, cx) = mount(cx, vec![backup(2), backup(1)]);
        dialog.update(cx, |dialog, cx| dialog.download(AutoBackupId(1), cx));
        assert_eq!(
            events.borrow().as_slice(),
            [AutoBackupsEvent::Download(backup(1))]
        );
    }

    #[gpui_kit::test]
    fn restore_reports_the_backup(cx: &mut TestAppContext) {
        let (dialog, events, cx) = mount(cx, vec![backup(2)]);
        dialog.update(cx, |dialog, cx| dialog.restore(AutoBackupId(2), cx));
        assert_eq!(
            events.borrow().as_slice(),
            [AutoBackupsEvent::Restore(backup(2))]
        );
    }

    #[gpui_kit::test]
    fn an_unlisted_backup_reports_nothing(cx: &mut TestAppContext) {
        let (dialog, events, cx) = mount(cx, vec![backup(1)]);
        dialog.update(cx, |dialog, cx| dialog.restore(AutoBackupId(9), cx));
        assert!(events.borrow().is_empty());
    }

    #[gpui_kit::test]
    fn a_second_click_waits_until_finished(cx: &mut TestAppContext) {
        let (dialog, events, cx) = mount(cx, vec![backup(1)]);
        dialog.update(cx, |dialog, cx| {
            dialog.download(AutoBackupId(1), cx);
            dialog.restore(AutoBackupId(1), cx);
        });
        let busy = events.borrow().len();
        dialog.update(cx, |dialog, cx| {
            dialog.finished(Some("Not found".into()), cx);
            dialog.restore(AutoBackupId(1), cx);
        });
        assert_eq!((busy, events.borrow().len()), (1, 2));
    }

    #[gpui_kit::test]
    fn finished_shows_the_error(cx: &mut TestAppContext) {
        let (dialog, _, cx) = mount(cx, vec![backup(1)]);
        dialog.update(cx, |dialog, cx| {
            dialog.download(AutoBackupId(1), cx);
            dialog.finished(Some("Not found".into()), cx);
        });
        assert_eq!(
            dialog.read_with(cx, |dialog, _| dialog.error().map(str::to_owned)),
            Some("Not found".to_owned())
        );
    }
}
