//! Import page: choose a CSV file, say how to read it (header, skipped rows)
//! and which columns hold what, load its rows, fix rows that cannot be read,
//! pick a default account, answer for rows still missing an account (or skip
//! them to use their descriptions), then import everything in one go.
//!
//! The state lives in [`ImportFlow`]; every change is saved as a local
//! draft ([`DraftStore`]) so an unfinished import survives a restart.
//!
//! Below it, Export transactions writes the transactions between optional
//! From and Until dates to a CSV file, whether or not an import is open.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use chrono::NaiveDate;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::date_picker::{DatePicker, DatePickerEvent, DatePickerState};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Div, Entity, EventEmitter, FontWeight,
    InteractiveElement as _, IntoElement, ParentElement as _, PathPromptOptions, Render,
    Styled as _, Subscription, Window, div, prelude::FluentBuilder as _, px, rgb,
};
use txn_core::bulk::{AmountRule, DescriptionRename, rows_renamed};
use txn_core::colors::{ColorRole, Palette};
use txn_core::empty;
use txn_core::export::ExportForm;
use txn_core::import::{
    Answer, BadRow, CsvTable, Field, Filled, FilledCategory, ImportError, ImportSession, RowForm,
    Side, TransferKey, TransferOffer, import_exported,
};
use txn_core::import_profiles::{ImportProfile, ImportProfileDraft, find_profile};
use txn_core::messages::{self, capitalise, plural};
use txn_core::{Snapshot, format_date};

use crate::command::Command;
use crate::dates::{PICKER_DATE_FORMAT, from_civil};
use crate::export_flow::{date_text, write_export};
use crate::grid::Align;
use crate::import_draft::{DraftStore, Restore};
use crate::import_flow::{ImportFlow, OptionChange, PREVIEW_ROWS, parse_skip};
use crate::ui::choice::Choice;
use crate::ui::name_input::{AccountInput, CategoryInput};
use crate::ui::palette::{CellColors, active_palette, cell_colors};
use crate::ui::style::{
    empty_note, field, header_cell, paint_cell, panel, sheet_row, success_color, text_cell,
};
use crate::ui::{PageEvent, row_id};

/// Border of the missing account the current question is about.
const ASKED_BORDER: u32 = 0x00e3_9b00;
/// Title of the "(none)" choice for optional fields.
const NO_COLUMN: &str = "(none)";

/// A dropdown choosing the file column for one field.
type ColumnSelect = SelectState<Vec<Choice<Option<usize>>>>;
type ProfileSelect = SelectState<Vec<Choice<Option<String>>>>;

/// The Import page view.
pub struct ImportPage {
    data: Rc<Snapshot>,
    /// The import in progress, once a file is chosen.
    flow: Option<ImportFlow>,
    /// The user's "match the amount too" words, given to every session.
    amount_rule: AmountRule,
    /// Where the unfinished import is kept.
    drafts: DraftStore,
    problems: Vec<String>,
    /// "First row is a header" is shown from the flow; these are the other
    /// read options.
    skip_input: Entity<InputState>,
    skip_error: Option<String>,
    /// One column dropdown per field, in [`Field::ALL`] order.
    columns: Vec<(Field, Entity<ColumnSelect>)>,
    /// The file's column names, as the dropdowns offer them.
    column_names: Vec<String>,
    /// A change waiting for the user to confirm losing row edits.
    pending: Option<OptionChange>,
    default_account: AccountInput,
    answer: AccountInput,
    /// Index of the row in the edit dialog.
    editing_row: Option<usize>,
    /// Index of the bad row in the fix dialog.
    fixing_row: Option<usize>,
    row_inputs: RowInputs,
    /// Pattern and new description of the rename dialog.
    rename: DescriptionRename,
    rename_pattern: Entity<InputState>,
    rename_description: Entity<InputState>,
    /// The Export transactions range, as the pickers last set it.
    export: ExportForm,
    export_from: Entity<DatePickerState>,
    export_until: Entity<DatePickerState>,
    /// Name of the import profile in use: it reads every file chosen from
    /// now on.
    picked: Option<String>,
    /// The Profile dropdown: "No profile", then the user's profiles.
    profile_select: Entity<ProfileSelect>,
    /// The Save as profile dialog's name box.
    profile_name: Entity<InputState>,
    _subscriptions: Vec<Subscription>,
}

/// The inputs of the row edit and fix dialogs.
struct RowInputs {
    date: Entity<InputState>,
    memo: Entity<InputState>,
    amount: Entity<InputState>,
    category: CategoryInput,
    from: AccountInput,
    to: AccountInput,
}

impl RowInputs {
    fn new(window: &mut Window, cx: &mut Context<ImportPage>) -> Self {
        Self {
            date: cx.new(|cx| InputState::new(window, cx).placeholder("M/D/YYYY")),
            memo: cx.new(|cx| InputState::new(window, cx).placeholder("Description")),
            amount: cx.new(|cx| InputState::new(window, cx).placeholder("-0.00")),
            category: CategoryInput::new("Other", window, cx),
            from: AccountInput::new("Ask during import", window, cx),
            to: AccountInput::new("Ask during import", window, cx),
        }
    }

    fn load(&self, form: &RowForm, window: &mut Window, cx: &mut Context<ImportPage>) {
        for (input, text) in [
            (&self.date, &form.date),
            (&self.memo, &form.memo),
            (&self.amount, &form.amount),
        ] {
            let text = text.clone();
            input.update(cx, |input, cx| input.set_value(text, window, cx));
        }
        self.category.set_text(&form.category, window, cx);
        self.from.set_text(&form.from, window, cx);
        self.to.set_text(&form.to, window, cx);
    }

    fn read(&self, cx: &App) -> RowForm {
        let text = |input: &Entity<InputState>| input.read(cx).value().to_string();
        RowForm {
            date: text(&self.date),
            memo: text(&self.memo),
            amount: text(&self.amount),
            category: text(&self.category.input),
            from: text(&self.from.input),
            to: text(&self.to.input),
        }
    }

    /// Each field's label and input element, in [`Field::ALL`] order.
    fn fields(&self) -> [(Field, &'static str, AnyElement); 6] {
        [
            (
                Field::Date,
                "Date",
                Input::new(&self.date).into_any_element(),
            ),
            (
                Field::Description,
                "Description",
                Input::new(&self.memo).into_any_element(),
            ),
            (
                Field::Amount,
                "Amount (negative leaves the default account)",
                Input::new(&self.amount).into_any_element(),
            ),
            (
                Field::Category,
                "Category",
                self.category.element().into_any_element(),
            ),
            (
                Field::From,
                "From (blank = ask)",
                self.from.element().into_any_element(),
            ),
            (
                Field::To,
                "To (blank = ask)",
                self.to.element().into_any_element(),
            ),
        ]
    }
}

impl EventEmitter<PageEvent> for ImportPage {}

impl ImportPage {
    /// Creates the page with no file loaded, keeping unfinished imports in
    /// `drafts`. Call [`ImportPage::restore_draft`] to resume one.
    pub fn with_drafts(drafts: DraftStore, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let default_account = AccountInput::new("None", window, cx);
        let answer = AccountInput::new("Type an account", window, cx);
        let rename_pattern = cx.new(|cx| InputState::new(window, cx).placeholder("e.g. Amazon.*"));
        let rename_description =
            cx.new(|cx| InputState::new(window, cx).placeholder("e.g. Amazon"));
        let skip_input = cx.new(|cx| InputState::new(window, cx).placeholder("0"));
        let (export_from, export_until, export_subscriptions) = Self::export_pickers(window, cx);
        let mut subscriptions = vec![
            cx.subscribe_in(
                &rename_pattern,
                window,
                |this, input, event: &InputEvent, _, cx| {
                    if matches!(event, InputEvent::Change) {
                        this.rename.pattern = input.read(cx).value().to_string();
                        cx.notify();
                    }
                },
            ),
            cx.subscribe_in(
                &rename_description,
                window,
                |this, input, event: &InputEvent, _, cx| {
                    if matches!(event, InputEvent::Change) {
                        this.rename.description = input.read(cx).value().to_string();
                        cx.notify();
                    }
                },
            ),
            cx.subscribe_in(
                &default_account.input,
                window,
                |this, input, event: &InputEvent, _, cx| {
                    if matches!(event, InputEvent::Change) {
                        let name = input.read(cx).value().to_string();
                        this.set_default_account(&name, cx);
                    }
                },
            ),
            cx.subscribe_in(
                &answer.input,
                window,
                |this, _, event: &InputEvent, window, cx| {
                    if matches!(event, InputEvent::PressEnter { .. }) {
                        this.use_answer(window, cx);
                    }
                },
            ),
            cx.subscribe_in(
                &skip_input,
                window,
                |this, _, event: &InputEvent, window, cx| {
                    // Typing applies at once before rows are loaded; after,
                    // only leaving the box or pressing Enter commits it.
                    let commit = match event {
                        InputEvent::Change => false,
                        InputEvent::PressEnter { .. } | InputEvent::Blur => true,
                        InputEvent::Focus => return,
                    };
                    if this.stage_skip(commit, window, cx) {
                        Self::open_confirm_change(window, cx);
                    }
                },
            ),
        ];
        let columns = Self::column_selects(&mut subscriptions, window, cx);
        subscriptions.extend(export_subscriptions);
        let (profile_select, profile_name, profile_subscription) = Self::profile_inputs(window, cx);
        subscriptions.push(profile_subscription);
        Self {
            data: Rc::default(),
            flow: None,
            amount_rule: AmountRule::default(),
            drafts,
            problems: Vec::new(),
            skip_input,
            skip_error: None,
            columns,
            column_names: Vec::new(),
            pending: None,
            default_account,
            answer,
            editing_row: None,
            fixing_row: None,
            row_inputs: RowInputs::new(window, cx),
            rename: DescriptionRename::default(),
            rename_pattern,
            rename_description,
            export: ExportForm::default(),
            export_from,
            export_until,
            picked: None,
            profile_select,
            profile_name,
            _subscriptions: subscriptions,
        }
    }

    /// One column dropdown per field, in [`Field::ALL`] order; a choice
    /// requests [`OptionChange::Column`]. Their subscriptions go in `subscriptions`.
    fn column_selects(
        subscriptions: &mut Vec<Subscription>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<(Field, Entity<ColumnSelect>)> {
        let mut columns = Vec::with_capacity(Field::ALL.len());
        for field in Field::ALL {
            let select = cx.new(|cx| SelectState::new(Vec::new(), None, window, cx));
            subscriptions.push(cx.subscribe_in(
                &select,
                window,
                move |this, _, event: &SelectEvent<Vec<Choice<Option<usize>>>>, window, cx| {
                    let SelectEvent::Confirm(column) = event;
                    this.request_change(OptionChange::Column(field, column.flatten()), window, cx);
                },
            ));
            columns.push((field, select));
        }
        columns
    }

    /// The Profile dropdown (picking one calls [`ImportPage::pick_profile`])
    /// and the Save as profile dialog's name box.
    fn profile_inputs(
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Entity<ProfileSelect>, Entity<InputState>, Subscription) {
        let select = cx.new(|cx| SelectState::new(profile_choices(&[]), None, window, cx));
        let subscription = cx.subscribe_in(
            &select,
            window,
            |this, _, event: &SelectEvent<Vec<Choice<Option<String>>>>, window, cx| {
                let SelectEvent::Confirm(name) = event;
                this.pick_profile(name.clone().flatten(), window, cx);
            },
        );
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("e.g. Chase checking"));
        (select, name, subscription)
    }

    /// Name of the import profile in use.
    #[cfg(test)]
    pub fn picked_profile(&self) -> Option<&str> {
        self.picked.as_deref()
    }

    /// The Profile dropdown changed: reads the file with that profile (asking
    /// first when rows are loaded), or stops using one.
    pub fn pick_profile(
        &mut self,
        name: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(name) = name else {
            self.picked = None;
            cx.notify();
            return;
        };
        if self.session().is_none() {
            self.use_profile(&name, window, cx);
            return;
        }
        let page = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let ok = page.clone();
            let close = page.clone();
            let name = name.clone();
            alert
                .title("Reload rows?")
                .description(
                    "Reading the file with a profile loads its rows again. \
                     Fixed rows, edits and account answers will be lost.",
                )
                .show_cancel(true)
                .ok_text("Reload rows")
                .on_ok(move |_, window, cx| {
                    ok.update(cx, |page, cx| page.use_profile(&name, window, cx))
                        .is_ok()
                })
                .on_close(move |_, window, cx| {
                    let _ = close.update(cx, |page, cx| page.sync_profile_select(window, cx));
                })
        });
    }

    /// Reads the file with the profile `name` and loads its rows (see
    /// [`ImportFlow::apply_profile`]); the profile reads later files too.
    pub fn use_profile(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(profile) = find_profile(&self.data.import_profiles, name).cloned() else {
            return;
        };
        self.picked = Some(profile.name.clone());
        self.default_account
            .set_text(&profile.default_account, window, cx);
        if let Some(flow) = &mut self.flow {
            let result = flow.apply_profile(&profile, &self.data.transactions);
            flow.set_amount_rule(&self.amount_rule);
            self.editing_row = None;
            self.fixing_row = None;
            self.pending = None;
            match result {
                Ok(message) => {
                    self.problems.clear();
                    let filled = flow.session().and_then(|session| {
                        messages::filled_from_history(session.history_filled_count())
                    });
                    cx.emit(PageEvent::Notice(match filled {
                        Some(filled) => format!("{message}. {filled}"),
                        None => message,
                    }));
                }
                Err(message) => self.problems = vec![message],
            }
            self.sync_controls(window, cx);
            self.save_draft(cx);
        }
        self.sync_profile_select(window, cx);
        cx.notify();
    }

    /// Shows the user's profiles in the dropdown, the one in use selected.
    fn sync_profile_select(&self, window: &mut Window, cx: &mut Context<Self>) {
        let items = profile_choices(&self.data.import_profiles);
        let picked = self.picked.clone();
        self.profile_select.update(cx, |select, cx| {
            select.set_items(items, window, cx);
            select.set_selected_value(&picked, window, cx);
        });
    }

    /// Opens the Save as profile dialog, the name box holding the profile in
    /// use.
    pub fn open_save_profile(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.picked.clone().unwrap_or_default();
        self.profile_name
            .update(cx, |input, cx| input.set_value(name, window, cx));
        let input = self.profile_name.clone();
        let page = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog, _, cx| {
            let save = page.clone();
            dialog
                .title(messages::SAVE_PROFILE_TITLE)
                .w(px(440.))
                .child(
                    v_flex()
                        .gap_3()
                        .child(
                            div()
                                .text_sm()
                                .text_color(cx.theme().muted_foreground)
                                .child(messages::PROFILE_HINT),
                        )
                        .child(field(messages::PROFILE_NAME_LABEL, Input::new(&input)))
                        .child(
                            h_flex()
                                .gap_2()
                                .justify_end()
                                .child(
                                    Button::new("save-profile-cancel")
                                        .label("Cancel")
                                        .on_click(|_, window, cx| window.close_dialog(cx)),
                                )
                                .child(
                                    Button::new("save-profile")
                                        .label(messages::SAVE_PROFILE)
                                        .primary()
                                        .on_click(move |_, window, cx| {
                                            let valid = save.update(cx, |page, cx| {
                                                page.profile_draft(cx)
                                                    .is_some_and(|d| d.validate().is_ok())
                                            });
                                            if valid.unwrap_or(false) {
                                                window.close_dialog(cx);
                                            }
                                            let _ = save.update(cx, |page, cx| {
                                                page.save_profile(window, cx);
                                            });
                                        }),
                                ),
                        ),
                )
        });
    }

    /// The Save as profile dialog's Save (the button closes the dialog when
    /// the name is valid): sends the current options, columns and default
    /// account under the typed name, asking first when that replaces a
    /// profile. Returns the command sent at once, if any.
    pub fn save_profile(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Command> {
        let draft = self.profile_draft(cx)?;
        if let Err(error) = draft.validate() {
            cx.emit(PageEvent::Error(error.to_string()));
            return None;
        }
        let Some(question) = draft.replace_prompt(&self.data.import_profiles) else {
            let command = Command::SaveImportProfile(draft);
            cx.emit(PageEvent::Run(command.clone()));
            return Some(command);
        };
        let page = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let page = page.clone();
            let draft = draft.clone();
            alert
                .title(messages::SAVE_PROFILE_TITLE)
                .description(question.clone())
                .show_cancel(true)
                .ok_text(messages::SAVE_PROFILE)
                .on_ok(move |_, _, cx| {
                    let command = Command::SaveImportProfile(draft.clone());
                    page.update(cx, |_, cx| cx.emit(PageEvent::Run(command)))
                        .is_ok()
                })
        });
        None
    }

    /// The profile the Save as profile dialog would save.
    fn profile_draft(&self, cx: &App) -> Option<ImportProfileDraft> {
        let flow = self.flow.as_ref()?;
        let name = self.profile_name.read(cx).value().to_string();
        let account = self.default_account.input.read(cx).value().to_string();
        Some(ImportProfileDraft::new(
            &name,
            flow.options(),
            flow.columns(),
            &account,
        ))
    }

    /// "Delete profile": asks, then deletes the profile in use.
    pub fn delete_profile(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(profile) = self
            .picked
            .as_deref()
            .and_then(|name| find_profile(&self.data.import_profiles, name))
            .cloned()
        else {
            return;
        };
        let page = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let page = page.clone();
            let profile = profile.clone();
            alert
                .title(messages::DELETE_PROFILE_BUTTON)
                .description(messages::confirm_delete_profile(&profile.name))
                .show_cancel(true)
                .ok_text(messages::DELETE_PROFILE_BUTTON)
                .on_ok(move |_, _, cx| {
                    let command = Command::DeleteImportProfile(profile.clone());
                    page.update(cx, |_, cx| cx.emit(PageEvent::Run(command)))
                        .is_ok()
                })
        });
    }

    /// The Export transactions From and Until pickers, each setting its box
    /// of the range when changed.
    fn export_pickers(
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (
        Entity<DatePickerState>,
        Entity<DatePickerState>,
        [Subscription; 2],
    ) {
        let from = cx.new(|cx| DatePickerState::new(window, cx).date_format(PICKER_DATE_FORMAT));
        let until = cx.new(|cx| DatePickerState::new(window, cx).date_format(PICKER_DATE_FORMAT));
        let subscriptions = [
            cx.subscribe_in(&from, window, |this, _, event: &DatePickerEvent, _, cx| {
                let DatePickerEvent::Change(value) = event;
                this.set_export_from(value.start().and_then(|d| from_civil(d.date())), cx);
            }),
            cx.subscribe_in(&until, window, |this, _, event: &DatePickerEvent, _, cx| {
                let DatePickerEvent::Change(value) = event;
                this.set_export_until(value.start().and_then(|d| from_civil(d.date())), cx);
            }),
        ];
        (from, until, subscriptions)
    }

    /// Sets the first day to export; `None` means no limit.
    pub fn set_export_from(&mut self, date: Option<NaiveDate>, cx: &mut Context<Self>) {
        self.export.from = date_text(date);
        cx.notify();
    }

    /// Sets the last day to export; `None` means no limit.
    pub fn set_export_until(&mut self, date: Option<NaiveDate>, cx: &mut Context<Self>) {
        self.export.until = date_text(date);
        cx.notify();
    }

    /// Exports the transactions in the picked range: reports why it cannot,
    /// or asks where to save the file and writes it there.
    pub fn export_transactions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let export = match self.export.export(&self.data.transactions) {
            Ok(export) => export,
            Err(error) => {
                cx.emit(PageEvent::Error(error.to_string()));
                return;
            }
        };
        let directory = dirs::document_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_else(|| PathBuf::from("."));
        let chosen = cx.prompt_for_new_path(&directory, Some(&export.file_name));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(path))) = chosen.await else {
                return;
            };
            let event = match write_export(&path, &export) {
                Ok(message) => PageEvent::Notice(message),
                Err(message) => PageEvent::Error(message),
            };
            // The update only fails if the window has closed.
            let _ = this.update(cx, |_, cx| cx.emit(event));
        })
        .detach();
    }

    /// Resumes the saved unfinished import, if any. Returns the status to
    /// show: what was restored, or why the draft could not be read.
    pub fn restore_draft(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<PageEvent> {
        match self.drafts.restore() {
            Restore::Nothing => None,
            Restore::Failed(message) => Some(PageEvent::Error(message)),
            Restore::Restored(draft) => {
                let mut message = draft.restored_message();
                let mut flow = ImportFlow::from_draft(*draft, &self.data.transactions);
                flow.set_amount_rule(&self.amount_rule);
                if let Some(filled) = flow.session().and_then(|session| {
                    messages::filled_from_history(session.history_filled_count())
                }) {
                    message = format!("{message}; {filled}");
                }
                if let Some(found) = flow
                    .session()
                    .and_then(|session| messages::transfers_found(session.open_transfer_count()))
                {
                    message = format!("{message}; {found}");
                }
                if let Some(session) = flow.session() {
                    self.default_account
                        .set_text(session.default_account(), window, cx);
                }
                self.flow = Some(flow);
                self.problems.clear();
                self.sync_controls(window, cx);
                cx.notify();
                Some(PageEvent::Notice(message))
            }
        }
    }

    /// The import in progress.
    #[cfg(test)]
    pub const fn flow(&self) -> Option<&ImportFlow> {
        self.flow.as_ref()
    }

    /// The loaded rows and answers, if rows are loaded.
    pub fn session(&self) -> Option<&ImportSession> {
        self.flow.as_ref().and_then(ImportFlow::session)
    }

    fn session_mut(&mut self) -> Option<&mut ImportSession> {
        self.flow.as_mut().and_then(ImportFlow::session_mut)
    }

    /// Why the file cannot be imported, one line per problem.
    #[cfg(test)]
    pub fn problems(&self) -> &[String] {
        &self.problems
    }

    /// The column `field`'s dropdown shows; `None` for "(none)" or nothing.
    #[cfg(test)]
    pub fn selected_column(&self, field: Field, cx: &App) -> Option<usize> {
        self.column_select(field)
            .and_then(|select| select.read(cx).selected_value().copied())
            .flatten()
    }

    /// The titles `field`'s dropdown offers.
    #[cfg(test)]
    pub fn column_titles(&self, field: Field, _: &App) -> Vec<String> {
        column_choices(&self.column_names, field.is_required())
            .iter()
            .map(|choice| choice.title.to_string())
            .collect()
    }

    #[cfg(test)]
    fn column_select(&self, field: Field) -> Option<&Entity<ColumnSelect>> {
        self.columns
            .iter()
            .find(|(f, _)| *f == field)
            .map(|(_, select)| select)
    }

    /// Saves the import as it is now, reporting a failure.
    fn save_draft(&self, cx: &mut Context<Self>) {
        let Some(flow) = &self.flow else {
            return;
        };
        if let Err(error) = self.drafts.save(&flow.to_draft()) {
            cx.emit(PageEvent::Error(format!(
                "Could not save a copy of the unfinished import: {error}"
            )));
        }
    }

    /// Shows the flow's options and mapping in the skip input and column
    /// dropdowns.
    fn sync_controls(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (names, columns, skip) = match &self.flow {
            Some(flow) => (
                flow.column_names(),
                Some(flow.columns()),
                flow.options().skip_rows,
            ),
            None => (Vec::new(), None, 0),
        };
        for (field, select) in &self.columns {
            let items = column_choices(&names, field.is_required());
            let selected = columns.and_then(|map| map.get(*field));
            select.update(cx, |select, cx| {
                select.set_items(items, window, cx);
                match columns {
                    Some(_) => select.set_selected_value(&selected, window, cx),
                    None => select.set_selected_index(None, window, cx),
                }
            });
        }
        self.column_names = names;
        // Leave the text alone while it already says the same number, so
        // typing is not disturbed.
        let typed = self.skip_input.read(cx).value().to_string();
        if parse_skip(&typed) != Ok(skip) {
            let text = if skip == 0 {
                String::new()
            } else {
                skip.to_string()
            };
            self.skip_input
                .update(cx, |input, cx| input.set_value(text, window, cx));
        }
        // The input now shows the number in use.
        self.skip_error = None;
    }

    /// Reads the "Skip rows" text, showing why it is invalid. Before rows
    /// are loaded it applies at once; after, only when `commit` (Enter or
    /// leaving the box), and then as [`ImportPage::stage_change`] does:
    /// `true` means the change waits for the user's confirmation.
    pub fn stage_skip(
        &mut self,
        commit: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let text = self.skip_input.read(cx).value().to_string();
        let staged = match parse_skip(&text) {
            Ok(rows) => {
                self.skip_error = None;
                (commit || self.session().is_none())
                    && self.stage_change(OptionChange::Skip(rows), window, cx)
            }
            Err(message) => {
                self.skip_error = Some(message);
                false
            }
        };
        cx.notify();
        staged
    }

    /// Applies `change`, first asking the user if it would reload rows.
    pub fn request_change(
        &mut self,
        change: OptionChange,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.stage_change(change, window, cx) {
            Self::open_confirm_change(window, cx);
        }
    }

    /// Applies `change` now if no rows would be lost; otherwise holds it
    /// until [`ImportPage::confirm_change`] and returns `true`.
    pub fn stage_change(
        &mut self,
        change: OptionChange,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(flow) = &self.flow else {
            return false;
        };
        // Already waiting for this answer (e.g. Enter, then the dialog
        // taking focus blurs the input): don't ask twice.
        if self.pending == Some(change) {
            return false;
        }
        if flow.would_reload(change) {
            self.pending = Some(change);
            cx.notify();
            return true;
        }
        if flow.changes(change) {
            self.apply_change(change, window, cx);
        }
        false
    }

    /// Applies the held change (the user accepted losing row edits).
    pub fn confirm_change(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(change) = self.pending.take() {
            self.apply_change(change, window, cx);
        }
    }

    /// Drops the held change and puts the controls back as they were.
    pub fn cancel_change(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pending = None;
        self.sync_controls(window, cx);
        cx.notify();
    }

    fn apply_change(&mut self, change: OptionChange, window: &mut Window, cx: &mut Context<Self>) {
        let default_account = self.default_account.input.read(cx).value().to_string();
        let Some(flow) = &mut self.flow else {
            return;
        };
        match flow.apply(change, &default_account, &self.data.transactions) {
            Ok(()) => self.problems.clear(),
            Err(error) => self.problems = problems(&error),
        }
        self.editing_row = None;
        self.fixing_row = None;
        self.sync_controls(window, cx);
        self.save_draft(cx);
        cx.notify();
    }

    fn open_confirm_change(window: &mut Window, cx: &mut Context<Self>) {
        let page = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let ok = page.clone();
            let close = page.clone();
            alert
                .title("Reload rows?")
                .description(
                    "Changing how the file is read loads its rows again. \
                     Fixed rows, edits and account answers will be lost.",
                )
                .show_cancel(true)
                .ok_text("Reload rows")
                .on_ok(move |_, window, cx| {
                    ok.update(cx, |page, cx| page.confirm_change(window, cx))
                        .is_ok()
                })
                // Runs after OK too; by then nothing is held, so this only
                // re-syncs the controls.
                .on_close(move |_, window, cx| {
                    let _ = close.update(cx, |page, cx| page.cancel_change(window, cx));
                })
        });
    }

    /// Opens the dialog that renames every row description matching a pattern.
    pub fn open_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pattern = self.rename_pattern.clone();
        let description = self.rename_description.clone();
        let page = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog, _, cx| {
            let state = page.upgrade().map(|entity| {
                let page = entity.read(cx);
                let session = page.session();
                let preview = session
                    .filter(|_| !page.rename.pattern.trim().is_empty())
                    .map(|s| {
                        s.rename_preview(&page.rename)
                            .map(|p| p.note_for("row"))
                            .map_err(|e| capitalise(&e.to_string()))
                    });
                (
                    preview,
                    session.and_then(|s| s.rename_preview(&page.rename).ok()),
                )
            });
            let (preview, counts) = state.unwrap_or((None, None));
            let note = match preview {
                None => div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child("The whole description must match, ignoring case."),
                Some(Ok(text)) => div().text_xs().child(text),
                Some(Err(text)) => div().text_xs().text_color(cx.theme().danger).child(text),
            };
            let changes = counts.map_or(0, |c| c.changes);
            let page = page.clone();
            dialog.title("Rename Descriptions").w(px(440.)).child(
                v_flex()
                    .gap_2()
                    .child(field("Pattern (regular expression)", Input::new(&pattern)))
                    .child(field("New description", Input::new(&description)))
                    .child(note)
                    .child(
                        Button::new("rename-rows")
                            .primary()
                            .label(if changes == 0 {
                                "Change descriptions".to_owned()
                            } else {
                                format!("Change {}", plural(changes, "row"))
                            })
                            .disabled(changes == 0)
                            .on_click(move |_, window, cx| {
                                let renamed =
                                    page.update(cx, ImportPage::rename_rows).unwrap_or(false);
                                if renamed {
                                    window.close_dialog(cx);
                                }
                            }),
                    ),
            )
        });
    }

    /// Gives every row matching the rename pattern its new description;
    /// `true` when rows changed, otherwise reports why.
    pub fn rename_rows(&mut self, cx: &mut Context<Self>) -> bool {
        let rename = self.rename.clone();
        let Some(session) = self.session_mut() else {
            return false;
        };
        let event = match session.rename_memos(&rename) {
            Ok(changed) => PageEvent::Notice(rows_renamed(changed, &rename.description)),
            Err(error) => PageEvent::Error(capitalise(&error.to_string())),
        };
        let renamed = matches!(event, PageEvent::Notice(_));
        if renamed {
            self.save_draft(cx);
        }
        cx.emit(event);
        cx.notify();
        renamed
    }

    /// Fills the row edit inputs with row `index`.
    pub fn load_row(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self
            .session()
            .filter(|s| index < s.rows().len())
            .map(|s| s.row_form(index))
        else {
            return;
        };
        self.editing_row = Some(index);
        self.row_inputs.load(&form, window, cx);
    }

    /// Opens the dialog editing row `index` before it is imported.
    pub fn edit_row(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.load_row(index, window, cx);
        let Some(line) = self
            .session()
            .and_then(|s| s.rows().get(index))
            .map(|row| row.line)
        else {
            return;
        };
        let page = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog, _, cx| {
            let Some(fields) = page
                .upgrade()
                .map(|entity| entity.read(cx).row_inputs.fields())
            else {
                return dialog;
            };
            let page = page.clone();
            dialog.title(format!("Edit Row {line}")).w(px(400.)).child(
                v_flex()
                    .gap_2()
                    .children(
                        fields
                            .into_iter()
                            .map(|(_, label, input)| field(label, input)),
                    )
                    .child(
                        Button::new("save-row")
                            .label("Save row")
                            .primary()
                            .on_click(move |_, window, cx| {
                                let saved = page.update(cx, ImportPage::save_row).unwrap_or(false);
                                if saved {
                                    window.close_dialog(cx);
                                }
                            }),
                    ),
            )
        });
    }

    /// Saves the edit dialog's values into its row; `true` when accepted.
    pub fn save_row(&mut self, cx: &mut Context<Self>) -> bool {
        let form = self.row_inputs.read(cx);
        let Some(index) = self.editing_row else {
            return false;
        };
        let Some(session) = self.session_mut() else {
            return false;
        };
        match session.edit_row(index, &form) {
            Ok(()) => {
                self.editing_row = None;
                self.problems.clear();
                self.save_draft(cx);
                cx.notify();
                true
            }
            Err(error) => {
                cx.emit(PageEvent::Error(error.to_string()));
                false
            }
        }
    }

    /// Fills the row inputs with bad row `index` as typed.
    pub fn load_bad_row(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self
            .session()
            .and_then(|s| s.bad_rows().get(index))
            .map(|bad| bad.form.clone())
        else {
            return;
        };
        self.fixing_row = Some(index);
        self.row_inputs.load(&form, window, cx);
    }

    /// Opens the dialog fixing bad row `index`; fields with a problem are
    /// outlined, and it stays open while the row is still unreadable.
    pub fn fix_row(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.load_bad_row(index, window, cx);
        if self.fixing_row != Some(index) {
            return;
        }
        let page = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog, _, cx| {
            let Some((bad, fields)) = page.upgrade().and_then(|entity| {
                let page = entity.read(cx);
                let bad = page
                    .fixing_row
                    .and_then(|i| page.session()?.bad_rows().get(i).cloned())?;
                Some((bad, page.row_inputs.fields()))
            }) else {
                return dialog;
            };
            let danger = cx.theme().danger;
            let save = page.clone();
            let remove = page.clone();
            let close = page.clone();
            dialog
                .title(format!("Fix Row {}", bad.line))
                .w(px(400.))
                .child(
                    v_flex()
                        .gap_2()
                        .child(div().text_sm().text_color(danger).child(bad.to_string()))
                        .children(fields.into_iter().map(|(column, label, input)| {
                            field(label, input).when(bad.has_problem(column), |cell| {
                                cell.p_1().rounded_md().border_2().border_color(danger)
                            })
                        }))
                        .child(
                            h_flex()
                                .gap_2()
                                .child(
                                    Button::new("save-fix")
                                        .label("Save row")
                                        .primary()
                                        .on_click(move |_, window, cx| {
                                            let saved = save
                                                .update(cx, ImportPage::save_fix)
                                                .unwrap_or(false);
                                            if saved {
                                                window.close_dialog(cx);
                                            }
                                        }),
                                )
                                .child(
                                    Button::new("delete-bad-row")
                                        .label("Delete row")
                                        .danger()
                                        .on_click(move |_, window, cx| {
                                            let _ = remove.update(cx, |page, cx| {
                                                if let Some(index) = page.fixing_row {
                                                    page.remove_bad_row(index, cx);
                                                }
                                            });
                                            window.close_dialog(cx);
                                        }),
                                ),
                        ),
                )
                .on_close(move |_, _, cx| {
                    let _ = close.update(cx, |page, _| page.fixing_row = None);
                })
        });
    }

    /// Saves the fix dialog's values into its bad row; `true` when the row
    /// now reads. Otherwise the typed text is kept and the problems shown.
    pub fn save_fix(&mut self, cx: &mut Context<Self>) -> bool {
        let form = self.row_inputs.read(cx);
        let Some(index) = self.fixing_row else {
            return false;
        };
        let Some(session) = self.session_mut() else {
            return false;
        };
        if index >= session.bad_rows().len() {
            return false;
        }
        let fixed = session.fix_bad_row(index, &form).is_ok();
        if fixed {
            self.fixing_row = None;
        } else if let Some(bad) = self.session().and_then(|s| s.bad_rows().get(index)) {
            cx.emit(PageEvent::Error(bad.to_string()));
        }
        self.save_draft(cx);
        cx.notify();
        fixed
    }

    /// Drops bad row `index` from the import.
    pub fn remove_bad_row(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(session) = self.session_mut() else {
            return;
        };
        if index >= session.bad_rows().len() {
            return;
        }
        let removed = session.remove_bad_row(index);
        self.fixing_row = None;
        self.save_draft(cx);
        cx.emit(PageEvent::Notice(format!(
            "Removed row {} from the import",
            removed.line
        )));
        cx.notify();
    }

    /// Uses the user's "match the amount too" words for the loaded rows,
    /// now and for rows loaded later.
    pub fn set_amount_rule(&mut self, rule: AmountRule, cx: &mut Context<Self>) {
        if self.amount_rule == rule {
            return;
        }
        if let Some(flow) = &mut self.flow {
            flow.set_amount_rule(&rule);
        }
        self.amount_rule = rule;
        cx.notify();
    }

    /// Shows freshly loaded data (for account suggestions and duplicates).
    pub fn set_data(&mut self, data: Rc<Snapshot>, window: &mut Window, cx: &mut Context<Self>) {
        self.default_account.set_items(&data.accounts, cx);
        self.answer.set_items(&data.accounts, cx);
        self.row_inputs.category.set_items(&data.categories, cx);
        self.row_inputs.from.set_items(&data.accounts, cx);
        self.row_inputs.to.set_items(&data.accounts, cx);
        // History isn't saved in a draft, so every reload refreshes it.
        if let Some(flow) = &mut self.flow {
            flow.set_history(&data.transactions);
        }
        if let Some(name) = &self.picked
            && find_profile(&data.import_profiles, name).is_none()
        {
            self.picked = None;
        }
        let profiles_changed = self.data.import_profiles != data.import_profiles;
        self.data = data;
        if profiles_changed {
            self.sync_profile_select(window, cx);
        }
        cx.notify();
    }

    /// Clears the import (and its local copy) after a successful import.
    pub fn command_succeeded(
        &mut self,
        command: &Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match command {
            Command::ImportTransactions { .. } => self.clear(window, cx),
            Command::SaveImportProfile(draft) => {
                self.picked = Some(draft.name.clone());
                self.sync_profile_select(window, cx);
                cx.notify();
            }
            _ => {}
        }
    }

    /// Deletes the local copy and empties the page.
    fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Err(error) = self.drafts.delete() {
            cx.emit(PageEvent::Error(format!(
                "Could not delete the copy of the unfinished import: {error}"
            )));
        }
        self.flow = None;
        self.problems.clear();
        self.pending = None;
        self.editing_row = None;
        self.fixing_row = None;
        self.sync_controls(window, cx);
        cx.notify();
    }

    /// Throws the unfinished import away.
    pub fn discard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.clear(window, cx);
        cx.emit(PageEvent::Notice(
            "Discarded the unfinished import".to_owned(),
        ));
    }

    /// Writes the unfinished import to `path` as CSV (the loaded rows, or
    /// the original file before rows are loaded), then closes it.
    pub fn save_copy(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let Some(flow) = &self.flow else {
            return;
        };
        let (text, rows) = flow.export();
        let name = file_name(path);
        match std::fs::write(path, text) {
            Ok(()) => {
                self.clear(window, cx);
                cx.emit(PageEvent::Notice(import_exported(rows, &name)));
            }
            Err(error) => cx.emit(PageEvent::Error(format!(
                "Could not save \"{name}\": {error}"
            ))),
        }
    }

    /// Asks where to save a copy of the unfinished import, then saves it.
    pub fn choose_copy_path(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(flow) = &self.flow else {
            return;
        };
        let directory = dirs::document_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_else(|| PathBuf::from("."));
        let chosen = cx.prompt_for_new_path(&directory, Some(&copy_name(flow.file_name())));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(path))) = chosen.await else {
                return;
            };
            // The update only fails if the window has closed.
            let _ = this.update_in(cx, |this, window, cx| this.save_copy(&path, window, cx));
        })
        .detach();
    }

    /// Opens the dialog asking how to close the unfinished import.
    pub fn open_close_import(window: &mut Window, cx: &mut Context<Self>) {
        let page = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog, _, cx| {
            let save = page.clone();
            let discard = page.clone();
            dialog.title("Close Import").w(px(440.)).child(
                v_flex()
                    .gap_3()
                    .child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(
                                "Save the rows as a CSV file to finish later, or discard \
                                 them. Either way the local copy is deleted.",
                            ),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .justify_end()
                            .child(
                                Button::new("close-import-cancel")
                                    .label("Cancel")
                                    .on_click(|_, window, cx| window.close_dialog(cx)),
                            )
                            .child(
                                Button::new("close-import-discard")
                                    .label("Discard")
                                    .danger()
                                    .on_click(move |_, window, cx| {
                                        window.close_dialog(cx);
                                        let _ =
                                            discard.update(cx, |page, cx| page.discard(window, cx));
                                    }),
                            )
                            .child(
                                Button::new("close-import-save")
                                    .label("Save copy as…")
                                    .primary()
                                    .on_click(move |_, window, cx| {
                                        window.close_dialog(cx);
                                        let _ = save.update(cx, |page, cx| {
                                            page.choose_copy_path(window, cx);
                                        });
                                    }),
                            ),
                    ),
            )
        });
    }

    /// Opens the system file dialog and loads the chosen CSV file.
    pub fn choose_file(window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Import".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let text = std::fs::read_to_string(&path);
            let name = file_name(&path);
            // The update only fails if the window has closed.
            let _ = this.update_in(cx, |this, window, cx| match text {
                Ok(text) => this.load_text(&name, &text, window, cx),
                Err(error) => {
                    this.problems = vec![format!("Could not read \"{name}\": {error}")];
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Starts importing `text` (from the file called `name`): shows its
    /// columns for mapping, or why it cannot be read. An import already in
    /// progress is kept if the new file cannot be read.
    pub fn load_text(
        &mut self,
        name: &str,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match ImportFlow::open(name, text) {
            Ok(flow) => {
                self.flow = Some(flow);
                self.problems.clear();
                self.pending = None;
                self.editing_row = None;
                self.fixing_row = None;
                self.sync_controls(window, cx);
                self.save_draft(cx);
                if let Some(profile) = self.picked.clone() {
                    self.use_profile(&profile, window, cx);
                }
            }
            Err(error) => {
                self.problems = vec![format!("Could not read \"{name}\": {error}")];
            }
        }
        cx.notify();
    }

    /// Reads the file's rows through the column mapping.
    pub fn load_rows(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let default_account = self.default_account.input.read(cx).value().to_string();
        let Some(flow) = &mut self.flow else {
            return;
        };
        match flow.load_rows(&default_account, &self.data.transactions) {
            Ok(()) => {
                flow.set_amount_rule(&self.amount_rule);
                self.problems.clear();
            }
            Err(error) => self.problems = problems(&error),
        }
        let found = flow.session().map(|session| {
            [
                messages::filled_from_history(session.history_filled_count()),
                messages::transfers_found(session.open_transfer_count()),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(". ")
        });
        self.save_draft(cx);
        if let Some(message) = found.filter(|m| !m.is_empty()) {
            cx.emit(PageEvent::Notice(message));
        }
        cx.notify();
    }

    /// Keeps one transfer instead of the two transactions `key` pairs.
    pub fn keep_one_transfer(&mut self, key: TransferKey, cx: &mut Context<Self>) {
        let Some(session) = self.session_mut() else {
            return;
        };
        let offer = session
            .transfer_offers()
            .into_iter()
            .find(|offer| offer.key == key);
        session.keep_one_transfer(key);
        self.save_draft(cx);
        if let Some(offer) = offer {
            cx.emit(PageEvent::Notice(messages::transfer_kept(
                &offer.from_account,
                &offer.to_account,
            )));
        }
        cx.notify();
    }

    /// Keeps both transactions `key` pairs; the offer goes away.
    pub fn keep_both(&mut self, key: TransferKey, cx: &mut Context<Self>) {
        let Some(session) = self.session_mut() else {
            return;
        };
        session.keep_both(key);
        self.save_draft(cx);
        cx.emit(PageEvent::Notice(messages::BOTH_KEPT.to_owned()));
        cx.notify();
    }

    /// Keeps one transfer for every offer not yet answered.
    pub fn keep_all_transfers(&mut self, cx: &mut Context<Self>) {
        let Some(session) = self.session_mut() else {
            return;
        };
        let kept = session.keep_all_transfers();
        self.save_draft(cx);
        cx.emit(PageEvent::Notice(messages::transfers_kept(kept)));
        cx.notify();
    }

    /// Fills sides the default account applies to.
    pub fn set_default_account(&mut self, name: &str, cx: &mut Context<Self>) {
        if let Some(session) = self.session_mut() {
            session.set_default_account(name);
            self.save_draft(cx);
        }
        cx.notify();
    }

    /// Answers the current question with the typed account.
    pub fn use_answer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.answer.input.read(cx).value().to_string();
        if self.answer_current(Answer::Account(typed), cx) {
            self.answer.set_text("", window, cx);
        }
    }

    /// Skips the current question: the row's description becomes the account.
    pub fn skip(&mut self, cx: &mut Context<Self>) {
        self.answer_current(Answer::Memo, cx);
    }

    /// Skips every remaining question.
    pub fn skip_all(&mut self, cx: &mut Context<Self>) {
        if let Some(session) = self.session_mut() {
            session.skip_all();
            self.save_draft(cx);
        }
        cx.notify();
    }

    /// Asks the app to save the import, or shows why it cannot.
    pub fn import(&mut self, cx: &mut Context<Self>) {
        let Some(session) = self.session() else {
            return;
        };
        let file_name = self
            .flow
            .as_ref()
            .map(ImportFlow::file_name)
            .unwrap_or_default()
            .to_owned();
        let bad = session.bad_rows().len();
        if bad > 0 {
            cx.emit(PageEvent::Error(format!(
                "{} before importing",
                needs_fixing(bad)
            )));
            return;
        }
        match session.plan(&self.data.transactions) {
            Ok(plan) => {
                self.problems.clear();
                cx.emit(PageEvent::Run(Command::ImportTransactions {
                    batch: plan.batch.with_file_name(&file_name),
                    duplicates: plan.duplicates,
                }));
            }
            Err(error) => {
                self.problems = problems(&error);
                cx.emit(PageEvent::Error(capitalise(&error.to_string())));
            }
        }
        cx.notify();
    }

    /// Records `answer` for the current question; `true` if accepted.
    fn answer_current(&mut self, answer: Answer, cx: &mut Context<Self>) -> bool {
        let Some(session) = self.session_mut() else {
            return false;
        };
        let Some((index, side)) = session.next_question() else {
            return false;
        };
        let accepted = match session.answer(index, side, answer) {
            Ok(()) => true,
            Err(error) => {
                cx.emit(PageEvent::Error(capitalise(&error.to_string())));
                false
            }
        };
        if accepted {
            self.save_draft(cx);
        }
        cx.notify();
        accepted
    }

    /// The file line: chooser, file name and "Close import".
    fn render_chooser(&self, cx: &mut Context<Self>) -> Div {
        let note = self.flow.as_ref().map_or_else(
            || {
                "Needs Date, Description (or Memo) and Amount columns; \
                 Category, From and To are optional."
                    .to_owned()
            },
            |flow| flow.file_name().to_owned(),
        );
        h_flex()
            .gap_3()
            .items_center()
            .child(
                Button::new("choose-file")
                    .label("Choose CSV file…")
                    .on_click(cx.listener(|_, _, window, cx| Self::choose_file(window, cx))),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(note),
            )
            .when(self.flow.is_some(), |row| {
                row.child(
                    Button::new("close-import")
                        .label("Close import…")
                        .on_click(cx.listener(|_, _, window, cx| {
                            Self::open_close_import(window, cx);
                        })),
                )
            })
    }

    /// Export transactions: From and Until pickers (blank for no limit) and
    /// "Export…".
    fn render_export(&self, cx: &mut Context<Self>) -> Div {
        h_flex()
            .gap_3()
            .items_end()
            .p_3()
            .child(field(
                "From",
                DatePicker::new(&self.export_from)
                    .placeholder("Any")
                    .cleanable(true)
                    .w(px(150.)),
            ))
            .child(field(
                "Until",
                DatePicker::new(&self.export_until)
                    .placeholder("Any")
                    .cleanable(true)
                    .w(px(150.)),
            ))
            .child(
                Button::new("export-transactions")
                    .label("Export…")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.export_transactions(window, cx);
                    })),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child("Writes the transactions in the range to a CSV file."),
            )
    }

    /// Header and skip options, the column dropdowns and, before rows are
    /// loaded, a preview of the first records and "Load rows".
    /// The Profile dropdown, Save as profile… and Delete profile.
    fn render_profile(&self, cx: &mut Context<Self>) -> Div {
        let hint = if self.data.import_profiles.is_empty() {
            messages::NO_PROFILES_YET
        } else {
            messages::PROFILE_HINT
        };
        h_flex()
            .gap_3()
            .items_end()
            .child(field(
                messages::PROFILE_LABEL,
                Select::new(&self.profile_select)
                    .placeholder(messages::NO_PROFILE)
                    .w(px(220.))
                    .small(),
            ))
            .child(
                Button::new("save-as-profile")
                    .label(messages::SAVE_PROFILE_BUTTON)
                    .on_click(
                        cx.listener(|this, _, window, cx| this.open_save_profile(window, cx)),
                    ),
            )
            .when(self.picked.is_some(), |row| {
                row.child(
                    Button::new("delete-profile")
                        .label(messages::DELETE_PROFILE_BUTTON)
                        .danger()
                        .on_click(
                            cx.listener(|this, _, window, cx| this.delete_profile(window, cx)),
                        ),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .pb_2()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(hint),
            )
    }

    fn render_mapping(&self, flow: &ImportFlow, cx: &mut Context<Self>) -> Div {
        let profile = self.render_profile(cx);
        let options = h_flex()
            .gap_4()
            .items_end()
            .child(
                div().pb_2().child(
                    Checkbox::new("has-header")
                        .checked(flow.options().has_header)
                        .label("First row is a header")
                        .on_click(cx.listener(|this, checked: &bool, window, cx| {
                            this.request_change(OptionChange::Header(*checked), window, cx);
                        })),
                ),
            )
            .child(field(
                "Skip rows",
                div().w(px(90.)).child(Input::new(&self.skip_input).small()),
            ))
            .children(self.skip_error.clone().map(|error| {
                div()
                    .pb_2()
                    .text_sm()
                    .text_color(cx.theme().danger)
                    .child(error)
            }));
        let selects = h_flex()
            .gap_2()
            .flex_wrap()
            .children(self.columns.iter().map(|(column, select)| {
                field(
                    column.label(),
                    Select::new(select)
                        .placeholder("Choose a column")
                        .w(px(170.))
                        .small(),
                )
            }));
        let missing = flow.columns().missing_required();
        let mut step = v_flex()
            .gap_3()
            .child(profile)
            .child(options)
            .child(selects);
        if !missing.is_empty() {
            step = step.child(
                div()
                    .text_sm()
                    .text_color(cx.theme().danger)
                    .child(format!("Choose a column for {}", missing.join(", "))),
            );
        }
        if flow.session().is_some() {
            return step;
        }
        match flow.table() {
            Ok(table) => step.child(sample(table, &self.column_names, cx)).child(
                Button::new("load-rows")
                    .label(format!("Load {}", plural(table.records().len(), "row")))
                    .primary()
                    .disabled(!missing.is_empty())
                    .on_click(cx.listener(|this, _, window, cx| this.load_rows(window, cx))),
            ),
            Err(error) => step.child(
                div()
                    .text_sm()
                    .text_color(cx.theme().danger)
                    .child(capitalise(&error.to_string())),
            ),
        }
    }

    fn render_controls(&self, session: &ImportSession, cx: &mut Context<Self>) -> Div {
        let missing = session.missing_count();
        let bad = session.bad_rows().len();
        let colors = missing_colors(&active_palette(cx));
        let mut controls = v_flex().gap_3().child(
            h_flex()
                .gap_3()
                .items_end()
                .child(field(
                    "Default account",
                    div().w(px(260.)).child(self.default_account.element()),
                ))
                .child(
                    div()
                        .pb_2()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child("Fills From on negative amounts and To on positive ones."),
                ),
        );
        if let Some((index, side)) = session.next_question() {
            controls = controls.child(
                paint_cell(v_flex().gap_2().p_2(), colors)
                    .child(
                        div()
                            .font_weight(FontWeight::BOLD)
                            .child(session.question(index, side)),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .child(div().w(px(260.)).child(self.answer.element()))
                            .child(
                                Button::new("use-answer")
                                    .label("Use account")
                                    .small()
                                    .primary()
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.use_answer(window, cx);
                                    })),
                            )
                            .child(
                                Button::new("skip-row")
                                    .label("Skip")
                                    .small()
                                    .tooltip("Use the description as the account")
                                    .on_click(cx.listener(|this, _, _, cx| this.skip(cx))),
                            )
                            .child(
                                Button::new("skip-all")
                                    .label("Skip all")
                                    .small()
                                    .tooltip("Use descriptions for every remaining missing account")
                                    .on_click(cx.listener(|this, _, _, cx| this.skip_all(cx))),
                            ),
                    ),
            );
        } else {
            controls = controls.child(
                div()
                    .text_sm()
                    .text_color(success_color(cx))
                    .child("Every row has both accounts."),
            );
        }
        let mut waiting = Vec::new();
        if bad > 0 {
            waiting.push(needs_fixing(bad));
        }
        if missing > 0 {
            waiting.push(format!("{} still needed", plural(missing, "account")));
        }
        controls.child(
            h_flex()
                .gap_3()
                .items_center()
                .child(
                    Button::new("open-rename-rows")
                        .label("Rename descriptions…")
                        .on_click(cx.listener(|this, _, window, cx| this.open_rename(window, cx))),
                )
                .child(
                    Button::new("import")
                        .label(format!(
                            "Import {}",
                            plural(session.rows().len(), "transaction")
                        ))
                        .primary()
                        .disabled(!waiting.is_empty())
                        .on_click(cx.listener(|this, _, _, cx| this.import(cx))),
                )
                .when(!waiting.is_empty(), |row| {
                    row.child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(waiting.join(" · ")),
                    )
                }),
        )
    }
}

/// The error as lines: the summary, then each problem row.
fn problems(error: &ImportError) -> Vec<String> {
    std::iter::once(capitalise(&error.to_string()))
        .chain(error.rows().iter().map(ToString::to_string))
        .collect()
}

/// `1 row needs fixing` or `3 rows need fixing`.
fn needs_fixing(count: usize) -> String {
    format!(
        "{} {} fixing",
        plural(count, "row"),
        if count == 1 { "needs" } else { "need" }
    )
}

fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// The suggested name for a saved copy: `bank.csv` becomes
/// `bank (unfinished).csv`.
fn copy_name(file_name: &str) -> String {
    let stem = Path::new(file_name).file_stem().map_or_else(
        || file_name.to_owned(),
        |s| s.to_string_lossy().into_owned(),
    );
    format!("{stem} (unfinished).csv")
}

/// "No profile", then one entry per import profile.
pub fn profile_choices(profiles: &[ImportProfile]) -> Vec<Choice<Option<String>>> {
    std::iter::once(Choice {
        value: None,
        title: messages::NO_PROFILE.into(),
    })
    .chain(profiles.iter().map(|p| Choice {
        value: Some(p.name.clone()),
        title: p.name.clone().into(),
    }))
    .collect()
}

/// The dropdown entries for one field: `(none)` first for optional fields,
/// then every column by name.
pub fn column_choices(names: &[String], required: bool) -> Vec<Choice<Option<usize>>> {
    let none = (!required).then(|| Choice {
        value: None,
        title: NO_COLUMN.into(),
    });
    none.into_iter()
        .chain(names.iter().enumerate().map(|(column, name)| Choice {
            value: Some(column),
            title: name.clone().into(),
        }))
        .collect()
}

/// Colours of a missing value: the user's Neutral colour with text that
/// reads on it.
pub fn missing_colors(palette: &Palette) -> CellColors {
    cell_colors(palette, ColorRole::Neutral)
}

/// The first records of the file under its column names.
fn sample(table: &CsvTable, names: &[String], cx: &mut Context<ImportPage>) -> Div {
    let header = sheet_row(cx)
        .child(header_cell("Line", Some(55.), Align::Right, cx))
        .children(
            names
                .iter()
                .map(|name| header_cell(name.clone(), None, Align::Left, cx)),
        );
    let rows = table.preview(PREVIEW_ROWS).iter().map(|record| {
        sheet_row(cx)
            .child(text_cell(record.line.to_string(), Some(55.), Align::Right))
            .children(
                (0..names.len())
                    .map(|column| text_cell(record.cell(column).to_owned(), None, Align::Left)),
            )
    });
    v_flex()
        .border_1()
        .border_color(cx.theme().border)
        .child(header)
        .children(rows)
        .when(table.records().is_empty(), |table| {
            table.child(empty_note(empty::import_no_rows().text, cx))
        })
}

/// The bad rows, each with what is wrong and Fix / Delete buttons.
fn bad_rows_list(bad_rows: &[BadRow], cx: &mut Context<ImportPage>) -> Div {
    let rows = bad_rows.iter().enumerate().map(|(index, bad)| {
        sheet_row(cx)
            .items_center()
            .child(text_cell(bad.to_string(), None, Align::Left).text_color(cx.theme().danger))
            .child(
                h_flex()
                    .gap_1()
                    .px_1()
                    .child(
                        Button::new(row_id("fix-bad-row", index))
                            .label("Fix")
                            .xsmall()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.fix_row(index, window, cx);
                            })),
                    )
                    .child(
                        Button::new(row_id("remove-bad-row", index))
                            .label("Delete")
                            .xsmall()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.remove_bad_row(index, cx);
                            })),
                    ),
            )
    });
    v_flex().child(
        div()
            .id("bad-rows")
            .max_h(px(180.))
            .child(v_flex().children(rows))
            .overflow_y_scrollbar(),
    )
}

/// The possible transfers: the hint, Keep one transfer for all, then each
/// offer with Keep one transfer / Keep both (or the kept label).
fn transfers_list(offers: &[TransferOffer], cx: &mut Context<ImportPage>) -> Div {
    let open = offers.iter().any(|offer| !offer.keep_one);
    let rows = offers.iter().enumerate().map(|(index, offer)| {
        let key = offer.key;
        let actions = h_flex().gap_1().px_1().flex_shrink_0();
        let actions = if offer.keep_one {
            actions.child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(messages::TRANSFER_KEPT),
            )
        } else {
            actions.child(
                Button::new(row_id("keep-one-transfer", index))
                    .label(messages::KEEP_ONE_TRANSFER)
                    .xsmall()
                    .primary()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.keep_one_transfer(key, cx);
                    })),
            )
        };
        sheet_row(cx)
            .items_center()
            .child(text_cell(offer.text(), None, Align::Left))
            .child(
                actions.child(
                    Button::new(row_id("keep-both", index))
                        .label(messages::KEEP_BOTH)
                        .xsmall()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.keep_both(key, cx);
                        })),
                ),
            )
    });
    v_flex()
        .gap_1()
        .child(
            h_flex()
                .gap_2()
                .px_1()
                .items_center()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(messages::TRANSFERS_HINT),
                )
                .when(open, |row| {
                    row.child(
                        Button::new("keep-all-transfers")
                            .label(messages::KEEP_ALL_TRANSFERS)
                            .xsmall()
                            .flex_shrink_0()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.keep_all_transfers(cx);
                            })),
                    )
                }),
        )
        .child(
            div()
                .id("transfers")
                .max_h(px(180.))
                .child(v_flex().children(rows))
                .overflow_y_scrollbar(),
        )
}

/// A From/To cell: "?" in the Neutral colour when missing, descriptions in
/// italics.
fn account_cell(filled: Filled, asked: bool, colors: CellColors) -> Div {
    match filled {
        Filled::Missing => paint_cell(text_cell("?", None, Align::Left), colors)
            .font_weight(FontWeight::BOLD)
            .when(asked, |cell| {
                cell.border_2().border_color(rgb(ASKED_BORDER))
            }),
        Filled::Memo(name) => text_cell(name, None, Align::Left).italic(),
        Filled::File(name) | Filled::Default(name) | Filled::Typed(name) => {
            text_cell(name, None, Align::Left)
        }
        Filled::History(name) => with_history_label(text_cell(name, None, Align::Left)),
    }
}

/// Adds the small "from history" label after a cell's text.
fn with_history_label(cell: Div) -> Div {
    cell.child(
        div()
            .ml_2()
            .text_xs()
            .italic()
            .opacity(0.6)
            .child(messages::FROM_HISTORY),
    )
}

/// The Category cell: the file's category, or the one taken from history
/// with its label, or blank.
fn category_cell(category: &FilledCategory) -> Div {
    let cell = text_cell(category.name().to_owned(), Some(130.), Align::Left);
    if category.from_history() {
        with_history_label(cell)
    } else {
        cell
    }
}

/// Line | Date | Description | Amount | Category | From | To for every
/// row, each with an Edit button.
fn preview(session: &ImportSession, cx: &mut Context<ImportPage>) -> Div {
    let question = session.next_question();
    let colors = missing_colors(&active_palette(cx));
    let header = sheet_row(cx)
        .child(header_cell("Line", Some(55.), Align::Right, cx))
        .child(header_cell("Date", Some(95.), Align::Left, cx))
        .child(header_cell("Description", None, Align::Left, cx))
        .child(header_cell("Amount", Some(110.), Align::Right, cx))
        .child(header_cell("Category", Some(130.), Align::Left, cx))
        .child(header_cell("From", None, Align::Left, cx))
        .child(header_cell("To", None, Align::Left, cx))
        .child(header_cell("", Some(60.), Align::Left, cx));
    let rows: Vec<Div> = session
        .rows()
        .iter()
        .enumerate()
        .map(|(index, row)| {
            let asked = |side| question == Some((index, side));
            sheet_row(cx)
                .child(text_cell(row.line.to_string(), Some(55.), Align::Right))
                .child(text_cell(format_date(row.date), Some(95.), Align::Left))
                .child(text_cell(row.memo.clone(), None, Align::Left))
                .child(text_cell(row.amount.to_string(), Some(110.), Align::Right))
                .child(category_cell(&session.category(index)))
                .child(account_cell(
                    session.account(index, Side::From),
                    asked(Side::From),
                    colors,
                ))
                .child(account_cell(
                    session.account(index, Side::To),
                    asked(Side::To),
                    colors,
                ))
                .child(
                    h_flex().w(px(60.)).px_1().child(
                        Button::new(row_id("edit-row", index))
                            .label("Edit")
                            .xsmall()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.edit_row(index, window, cx);
                            })),
                    ),
                )
        })
        .collect();
    v_flex().flex_1().min_h_0().child(header).child(
        div()
            .id("import-preview")
            .flex_1()
            .min_h_0()
            .child(v_flex().children(rows))
            .overflow_y_scrollbar(),
    )
}

impl Render for ImportPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut form = v_flex().gap_3().p_3().child(self.render_chooser(cx));
        // Taken out while drawing so its rows need not be cloned; put back
        // below.
        let flow = self.flow.take();
        if let Some(flow) = &flow {
            form = form.child(self.render_mapping(flow, cx));
            if let Some(session) = flow.session() {
                form = form.child(self.render_controls(session, cx));
            }
        }
        let problems = v_flex()
            .gap_1()
            .text_sm()
            .text_color(cx.theme().danger)
            .children(self.problems.iter().map(|p| div().child(p.clone())));
        let session = flow.as_ref().and_then(ImportFlow::session);
        let bad = session.map_or(0, |s| s.bad_rows().len());
        let body = match session {
            Some(session) => panel(
                format!("Preview · {}", plural(session.rows().len(), "row")),
                cx,
            )
            .flex_1()
            .min_h_0()
            .child(preview(session, cx)),
            None => div().child(empty_note(empty::import_not_loaded().text, cx)),
        };
        let fixes = session.filter(|_| bad > 0).map(|session| {
            panel(format!("Rows to fix · {}", needs_fixing(bad)), cx)
                .child(bad_rows_list(session.bad_rows(), cx))
        });
        let offers = session
            .map(ImportSession::transfer_offers)
            .unwrap_or_default();
        let transfers = (!offers.is_empty()).then(|| {
            panel(
                format!(
                    "{} · {}",
                    messages::TRANSFERS_TITLE,
                    plural(offers.len(), "offer")
                ),
                cx,
            )
            .child(transfers_list(&offers, cx))
        });
        self.flow = flow;
        let export = panel("Export transactions", cx).child(self.render_export(cx));
        v_flex()
            .size_full()
            .gap_3()
            .p_3()
            .child(panel("Import CSV", cx).child(form))
            .when(!self.problems.is_empty(), |page| page.child(problems))
            .children(fixes)
            .children(transfers)
            .child(body)
            .child(export)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::path::PathBuf;

    use gpui_kit::{Entity, TestAppContext, VisualTestContext};
    use txn_core::colors::{Palette, Rgb};
    use txn_core::import::ImportBatch;

    use super::*;
    use crate::import_draft::Restore;

    const BANK: &str = "Date,Description,Amount,Balance\n\
        11/3/2026,STARBUCKS,-5.40,100.00\n\
        11/4/2026,PAYROLL,1500.00,1600.00\n";

    /// One readable row and one with a bad date and amount.
    const BAD: &str = "Date,Description,Amount\n\
        11/3/2026,STARBUCKS,-5.40\n\
        soon,Coffee,abc\n";

    type Events = Rc<RefCell<Vec<PageEvent>>>;

    fn mount_with(
        cx: &mut TestAppContext,
        store: DraftStore,
    ) -> (Entity<ImportPage>, Events, &mut VisualTestContext) {
        cx.update(gpui_kit::init);
        let (page, cx) =
            cx.add_window_view(|window, cx| ImportPage::with_drafts(store, window, cx));
        page.update_in(cx, |page, window, cx| {
            page.set_data(Rc::new(Snapshot::default()), window, cx);
        });
        let events = Rc::new(RefCell::new(Vec::new()));
        let sink = events.clone();
        cx.update(|_, cx| {
            cx.subscribe(&page, move |_, event: &PageEvent, _| {
                sink.borrow_mut().push(event.clone());
            })
            .detach();
        });
        (page, events, cx)
    }

    fn mount(cx: &mut TestAppContext) -> (Entity<ImportPage>, Events, &mut VisualTestContext) {
        mount_with(cx, DraftStore::default())
    }

    /// A draft path in a temp directory deleted when the guard drops.
    fn temp_store() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("import-draft.json");
        (dir, path)
    }

    fn open(page: &Entity<ImportPage>, cx: &mut VisualTestContext, text: &str) {
        page.update_in(cx, |page, window, cx| {
            page.load_text("bank.csv", text, window, cx);
        });
    }

    /// Opens `text` and loads its rows with the detected columns.
    fn load(page: &Entity<ImportPage>, cx: &mut VisualTestContext, text: &str) {
        open(page, cx, text);
        page.update_in(cx, ImportPage::load_rows);
    }

    fn missing(page: &Entity<ImportPage>, cx: &mut VisualTestContext) -> Option<usize> {
        page.read_with(cx, |page, _| {
            page.session().map(ImportSession::missing_count)
        })
    }

    fn bad_rows(page: &Entity<ImportPage>, cx: &mut VisualTestContext) -> Option<usize> {
        page.read_with(cx, |page, _| page.session().map(|s| s.bad_rows().len()))
    }

    mod choosing_a_file {
        use super::*;

        #[gpui_kit::test]
        fn shows_the_mapping_before_loading_rows(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx);
            open(&page, cx, BANK);
            let state = page.read_with(cx, |page, _| {
                (page.flow().is_some(), page.session().is_none())
            });
            assert_eq!(state, (true, true));
        }

        #[gpui_kit::test]
        fn empty_file_is_shown_as_a_problem(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx);
            open(&page, cx, "");
            let problems = page.read_with(cx, |page, _| page.problems().to_vec());
            assert_eq!(problems, ["Could not read \"bank.csv\": the file is empty"]);
        }

        #[gpui_kit::test]
        fn column_selects_show_the_detected_mapping(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx);
            open(&page, cx, BANK);
            let amount = page.read_with(cx, |page, cx| page.selected_column(Field::Amount, cx));
            assert_eq!(amount, Some(2));
        }
    }

    mod loading_rows {
        use super::*;

        #[gpui_kit::test]
        fn starts_a_session(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx);
            load(&page, cx, BANK);
            assert_eq!(missing(&page, cx), Some(4));
        }

        #[gpui_kit::test]
        fn missing_columns_are_shown_as_problems(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx);
            load(&page, cx, "Date,Amount\n11/3/2026,1\n");
            let problems = page.read_with(cx, |page, _| page.problems().to_vec());
            assert_eq!(
                problems,
                [
                    "The file is missing the Description column; it needs Date, Description (or Memo) and Amount"
                ]
            );
        }

        #[gpui_kit::test]
        fn no_rows_is_shown_as_a_problem(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx);
            load(&page, cx, "Date,Description,Amount\n");
            let problems = page.read_with(cx, |page, _| page.problems().to_vec());
            assert_eq!(problems, ["The file has no transactions"]);
        }

        #[gpui_kit::test]
        fn uses_the_typed_default_account(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx);
            open(&page, cx, BANK);
            page.update_in(cx, |page, window, cx| {
                page.default_account.set_text("Checking", window, cx);
                page.load_rows(window, cx);
            });
            assert_eq!(missing(&page, cx), Some(2));
        }
    }

    mod changing_options {
        use super::*;

        fn change(page: &Entity<ImportPage>, cx: &mut VisualTestContext, change: OptionChange) {
            page.update_in(cx, |page, window, cx| {
                page.stage_change(change, window, cx);
            });
        }

        #[gpui_kit::test]
        fn without_rows_applies_at_once(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx);
            open(&page, cx, BANK);
            change(&page, cx, OptionChange::Skip(1));
            let skip = page.read_with(cx, |page, _| page.flow().map(|f| f.options().skip_rows));
            assert_eq!(skip, Some(1));
        }

        #[gpui_kit::test]
        fn with_rows_waits_for_confirmation(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx);
            load(&page, cx, BANK);
            change(&page, cx, OptionChange::Skip(1));
            let state = page.read_with(cx, |page, _| {
                (page.pending, page.session().map(|s| s.rows().len()))
            });
            assert_eq!(state, (Some(OptionChange::Skip(1)), Some(2)));
        }

        #[gpui_kit::test]
        fn confirmed_change_reloads_rows(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx);
            load(&page, cx, BANK);
            change(&page, cx, OptionChange::Skip(1));
            page.update_in(cx, ImportPage::confirm_change);
            let rows = page.read_with(cx, |page, _| page.session().map(|s| s.rows().len()));
            assert_eq!(rows, Some(1));
        }

        #[gpui_kit::test]
        fn cancelled_change_keeps_rows_and_answers(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx);
            load(&page, cx, BANK);
            // The default account fills one side; Skip all the other (it
            // never fills both sides with the same description).
            page.update_in(cx, |page, _, cx| {
                page.set_default_account("Checking", cx);
                page.skip_all(cx);
            });
            change(&page, cx, OptionChange::Header(false));
            page.update_in(cx, ImportPage::cancel_change);
            let state = page.read_with(cx, |page, _| {
                (
                    page.pending,
                    page.flow().map(|f| f.options().has_header),
                    page.session().map(ImportSession::missing_count),
                )
            });
            assert_eq!(state, (None, Some(true), Some(0)));
        }

        #[gpui_kit::test]
        fn invalid_skip_text_shows_an_error(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx);
            open(&page, cx, BANK);
            page.update_in(cx, |page, window, cx| {
                page.skip_input
                    .update(cx, |input, cx| input.replace_all("two", window, cx));
            });
            cx.run_until_parked();
            let error = page.read_with(cx, |page, _| page.skip_error.clone());
            assert_eq!(error.as_deref(), Some("Skip rows must be a whole number"));
        }

        /// Types `texts` into the skip input one after another, as keystrokes.
        fn type_skip(page: &Entity<ImportPage>, cx: &mut VisualTestContext, texts: &[&str]) {
            for text in texts {
                let text = (*text).to_owned();
                page.update_in(cx, |page, window, cx| {
                    page.skip_input
                        .update(cx, |input, cx| input.replace_all(text, window, cx));
                });
                cx.run_until_parked();
            }
        }

        #[gpui_kit::test]
        fn typing_skip_after_loading_stages_nothing_until_commit(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx);
            load(&page, cx, BANK);
            type_skip(&page, cx, &["1", "12"]);
            let state = page.read_with(cx, |page, _| {
                (page.pending, page.flow().map(|f| f.options().skip_rows))
            });
            assert_eq!(state, (None, Some(0)));
        }

        #[gpui_kit::test]
        fn committing_skip_after_loading_stages_one_change(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx);
            load(&page, cx, BANK);
            type_skip(&page, cx, &["1", "12"]);
            let asks = page.update_in(cx, |page, window, cx| page.stage_skip(true, window, cx));
            let pending = page.read_with(cx, |page, _| page.pending);
            assert_eq!((asks, pending), (true, Some(OptionChange::Skip(12))));
        }

        #[gpui_kit::test]
        fn enter_then_blur_asks_only_once(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx);
            load(&page, cx, BANK);
            type_skip(&page, cx, &["1", "12"]);
            let asks = page.update_in(cx, |page, window, cx| {
                [
                    page.stage_skip(true, window, cx),
                    page.stage_skip(true, window, cx),
                ]
            });
            assert_eq!(asks, [true, false]);
        }

        #[gpui_kit::test]
        fn cancelled_skip_commit_restores_the_number_in_use(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx);
            load(&page, cx, BANK);
            type_skip(&page, cx, &["1", "12"]);
            page.update_in(cx, |page, window, cx| {
                page.stage_skip(true, window, cx);
                page.cancel_change(window, cx);
            });
            let state = page.read_with(cx, |page, cx| {
                (
                    page.pending,
                    page.skip_input.read(cx).value().to_string(),
                    page.flow().map(|f| f.options().skip_rows),
                )
            });
            assert_eq!(state, (None, String::new(), Some(0)));
        }

        #[gpui_kit::test]
        fn another_change_replaces_invalid_skip_text(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx);
            open(&page, cx, BANK);
            page.update_in(cx, |page, window, cx| {
                page.skip_input
                    .update(cx, |input, cx| input.replace_all("two", window, cx));
            });
            cx.run_until_parked();
            change(&page, cx, OptionChange::Header(false));
            let state = page.read_with(cx, |page, cx| {
                (
                    page.skip_error.clone(),
                    page.skip_input.read(cx).value().to_string(),
                )
            });
            assert_eq!(state, (None, String::new()));
        }

        #[gpui_kit::test]
        fn typed_skip_rows_are_applied(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx);
            open(&page, cx, BANK);
            page.update_in(cx, |page, window, cx| {
                page.skip_input
                    .update(cx, |input, cx| input.replace_all("1", window, cx));
            });
            cx.run_until_parked();
            let skip = page.read_with(cx, |page, _| page.flow().map(|f| f.options().skip_rows));
            assert_eq!(skip, Some(1));
        }

        #[gpui_kit::test]
        fn header_off_renames_the_column_choices(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx);
            open(&page, cx, BANK);
            change(&page, cx, OptionChange::Header(false));
            let names = page.read_with(cx, |page, cx| page.column_titles(Field::Date, cx));
            assert_eq!(names[0], "Column 1");
        }
    }

    mod fixing_bad_rows {
        use super::*;

        fn fix_first(
            page: &Entity<ImportPage>,
            cx: &mut VisualTestContext,
            date: &str,
            amount: &str,
        ) -> bool {
            let (date, amount) = (date.to_owned(), amount.to_owned());
            page.update_in(cx, |page, window, cx| {
                page.load_bad_row(0, window, cx);
                let mut form = page.row_inputs.read(cx);
                form.date = date;
                form.amount = amount;
                page.row_inputs.load(&form, window, cx);
                page.save_fix(cx)
            })
        }

        #[gpui_kit::test]
        fn import_is_blocked_while_bad_rows_remain(cx: &mut TestAppContext) {
            let (page, events, cx) = mount(cx);
            load(&page, cx, BAD);
            page.update_in(cx, |page, _, cx| {
                page.skip_all(cx);
                page.import(cx);
            });
            cx.run_until_parked();
            assert_eq!(
                events.borrow().as_slice(),
                [PageEvent::Error(
                    "1 row needs fixing before importing".into()
                )]
            );
        }

        #[gpui_kit::test]
        fn load_bad_row_fills_the_inputs_as_typed(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx);
            load(&page, cx, BAD);
            page.update_in(cx, |page, window, cx| page.load_bad_row(0, window, cx));
            let form = page.read_with(cx, |page, cx| page.row_inputs.read(cx));
            assert_eq!((form.date.as_str(), form.amount.as_str()), ("soon", "abc"));
        }

        #[gpui_kit::test]
        fn fixed_row_joins_the_rows(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx);
            load(&page, cx, BAD);
            let saved = fix_first(&page, cx, "11/5/2026", "-3");
            let state = page.read_with(cx, |page, _| {
                page.session().map(|s| (s.rows().len(), s.bad_rows().len()))
            });
            assert_eq!((saved, state), (true, Some((2, 0))));
        }

        #[gpui_kit::test]
        fn still_bad_row_keeps_the_typed_text_and_new_problems(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx);
            load(&page, cx, BAD);
            let saved = fix_first(&page, cx, "11/5/2026", "xyz");
            let bad = page.read_with(cx, |page, _| {
                page.session().and_then(|s| s.bad_rows().first().cloned())
            });
            let bad = bad.unwrap();
            assert_eq!(
                (
                    saved,
                    bad.form.date.as_str(),
                    bad.has_problem(Field::Date),
                    bad.has_problem(Field::Amount)
                ),
                (false, "11/5/2026", false, true)
            );
        }

        #[gpui_kit::test]
        fn still_bad_row_reports_its_problems(cx: &mut TestAppContext) {
            let (page, events, cx) = mount(cx);
            load(&page, cx, BAD);
            fix_first(&page, cx, "11/5/2026", "xyz");
            cx.run_until_parked();
            assert_eq!(
                events.borrow().last().cloned(),
                Some(PageEvent::Error("Row 3: \"xyz\" is not an amount".into()))
            );
        }

        #[gpui_kit::test]
        fn removing_a_bad_row_drops_it(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx);
            load(&page, cx, BAD);
            page.update_in(cx, |page, _, cx| page.remove_bad_row(0, cx));
            assert_eq!(bad_rows(&page, cx), Some(0));
        }
    }

    mod answering {
        use super::*;

        #[gpui_kit::test]
        fn default_account_fills_one_side_of_each_row(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx);
            load(&page, cx, BANK);
            page.update_in(cx, |page, _, cx| page.set_default_account("Checking", cx));
            assert_eq!(missing(&page, cx), Some(2));
        }

        #[gpui_kit::test]
        fn typed_answer_fills_the_current_question(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx);
            load(&page, cx, BANK);
            page.update_in(cx, |page, window, cx| {
                page.answer.set_text("Checking", window, cx);
                page.use_answer(window, cx);
            });
            let filled = page.read_with(cx, |page, _| {
                page.session().map(|s| s.account(0, Side::From))
            });
            assert_eq!(filled, Some(Filled::Typed("Checking".into())));
        }

        #[gpui_kit::test]
        fn blank_answer_reports_an_error(cx: &mut TestAppContext) {
            let (page, events, cx) = mount(cx);
            load(&page, cx, BANK);
            page.update_in(cx, ImportPage::use_answer);
            cx.run_until_parked();
            assert_eq!(
                events.borrow().as_slice(),
                [PageEvent::Error("Account is required".into())]
            );
        }

        #[gpui_kit::test]
        fn skip_uses_the_description(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx);
            load(&page, cx, BANK);
            page.update_in(cx, |page, _, cx| page.skip(cx));
            let filled = page.read_with(cx, |page, _| {
                page.session().map(|s| s.account(0, Side::From))
            });
            assert_eq!(filled, Some(Filled::Memo("STARBUCKS".into())));
        }

        #[gpui_kit::test]
        fn import_with_everything_answered_runs_the_command(cx: &mut TestAppContext) {
            let (page, events, cx) = mount(cx);
            load(&page, cx, BANK);
            page.update_in(cx, |page, _, cx| {
                page.set_default_account("Checking", cx);
                page.skip_all(cx);
                page.import(cx);
            });
            cx.run_until_parked();
            let saved = events.borrow().iter().find_map(|event| match event {
                PageEvent::Run(Command::ImportTransactions { batch, .. }) => {
                    Some(batch.transactions.len())
                }
                _ => None,
            });
            assert_eq!(saved, Some(2));
        }

        #[gpui_kit::test]
        fn import_names_the_file_in_the_batch(cx: &mut TestAppContext) {
            let (page, events, cx) = mount(cx);
            load(&page, cx, BANK);
            page.update_in(cx, |page, _, cx| {
                page.set_default_account("Checking", cx);
                page.skip_all(cx);
                page.import(cx);
            });
            cx.run_until_parked();
            let name = events.borrow().iter().find_map(|event| match event {
                PageEvent::Run(Command::ImportTransactions { batch, .. }) => {
                    batch.file_name.clone()
                }
                _ => None,
            });
            assert_eq!(name.as_deref(), Some("bank.csv"));
        }

        #[gpui_kit::test]
        fn import_with_missing_accounts_reports_an_error(cx: &mut TestAppContext) {
            let (page, events, cx) = mount(cx);
            load(&page, cx, BANK);
            page.update_in(cx, |page, _, cx| page.import(cx));
            cx.run_until_parked();
            assert_eq!(
                events.borrow().as_slice(),
                [PageEvent::Error("4 rows still need an account".into())]
            );
        }
    }

    mod renaming_rows {
        use super::*;

        const SHOPS: &str = "Date,Description,Amount\n\
            11/3/2026,AMAZON MKTP US,-5\n\
            11/4/2026,Amazon.com,-6\n\
            11/5/2026,Coffee,-7\n";

        fn renamed(page: &Entity<ImportPage>, cx: &mut VisualTestContext, pattern: &str) -> bool {
            let pattern = pattern.to_owned();
            page.update_in(cx, |page, window, cx| {
                page.rename_pattern
                    .update(cx, |input, cx| input.replace_all(pattern, window, cx));
                page.rename_description
                    .update(cx, |input, cx| input.replace_all("Amazon", window, cx));
            });
            cx.run_until_parked();
            let ok = page.update_in(cx, |page, _, cx| page.rename_rows(cx));
            cx.run_until_parked();
            ok
        }

        #[gpui_kit::test]
        fn renames_matching_rows_and_reports_it(cx: &mut TestAppContext) {
            let (page, events, cx) = mount(cx);
            load(&page, cx, SHOPS);
            let ok = renamed(&page, cx, "amazon.*");
            let memos: Vec<String> = page.read_with(cx, |page, _| {
                page.session()
                    .map(|s| s.rows().iter().map(|r| r.memo.clone()).collect())
                    .unwrap_or_default()
            });
            assert_eq!(
                (ok, memos, events.borrow().last().cloned()),
                (
                    true,
                    vec!["Amazon".into(), "Amazon".into(), "Coffee".into()],
                    Some(PageEvent::Notice(
                        "Changed the description of 2 rows to \"Amazon\"".into()
                    ))
                )
            );
        }

        #[gpui_kit::test]
        fn no_match_is_reported(cx: &mut TestAppContext) {
            let (page, events, cx) = mount(cx);
            load(&page, cx, SHOPS);
            let ok = renamed(&page, cx, "netflix");
            assert_eq!(
                (ok, events.borrow().last().cloned()),
                (
                    false,
                    Some(PageEvent::Error(
                        "No description matches the pattern".into()
                    ))
                )
            );
        }
    }

    mod editing_rows {
        use super::*;

        fn edit_first_row(
            page: &Entity<ImportPage>,
            cx: &mut VisualTestContext,
            change: fn(&mut RowForm),
        ) -> bool {
            page.update_in(cx, |page, window, cx| {
                page.set_default_account("Checking", cx);
                page.load_row(0, window, cx);
                let mut form = page.row_inputs.read(cx);
                change(&mut form);
                page.row_inputs.load(&form, window, cx);
                page.save_row(cx)
            })
        }

        #[gpui_kit::test]
        fn load_row_fills_the_inputs(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx);
            load(&page, cx, BANK);
            page.update_in(cx, |page, window, cx| page.load_row(1, window, cx));
            let form = page.read_with(cx, |page, cx| page.row_inputs.read(cx));
            assert_eq!(form.memo, "PAYROLL");
        }

        #[gpui_kit::test]
        fn saving_a_typed_to_account_fills_the_row(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx);
            load(&page, cx, BANK);
            let saved = edit_first_row(&page, cx, |form| form.to = "Starbucks".into());
            let filled =
                page.read_with(cx, |page, _| page.session().map(|s| s.account(0, Side::To)));
            assert_eq!(
                (saved, filled),
                (true, Some(Filled::File("Starbucks".into())))
            );
        }

        #[gpui_kit::test]
        fn bad_amount_is_reported_and_row_kept(cx: &mut TestAppContext) {
            let (page, events, cx) = mount(cx);
            load(&page, cx, BANK);
            let saved = edit_first_row(&page, cx, |form| form.amount = "abc".into());
            cx.run_until_parked();
            assert_eq!(
                (saved, events.borrow().as_slice()),
                (
                    false,
                    [PageEvent::Error("Row 2: \"abc\" is not an amount".into())].as_slice()
                )
            );
        }
    }

    mod drafts {
        use super::*;

        fn saved(path: &Path) -> Restore {
            DraftStore::new(Some(path.to_path_buf())).restore()
        }

        fn saved_session(path: &Path) -> Option<ImportSession> {
            match saved(path) {
                Restore::Restored(draft) => draft.session,
                _ => None,
            }
        }

        #[gpui_kit::test]
        fn choosing_a_file_saves_a_draft(cx: &mut TestAppContext) {
            let (_dir, path) = temp_store();
            let (page, _, cx) = mount_with(cx, DraftStore::new(Some(path.clone())));
            open(&page, cx, BANK);
            assert!(matches!(saved(&path), Restore::Restored(draft) if draft.source == BANK));
        }

        #[gpui_kit::test]
        fn changing_an_option_saves_it(cx: &mut TestAppContext) {
            let (_dir, path) = temp_store();
            let (page, _, cx) = mount_with(cx, DraftStore::new(Some(path.clone())));
            open(&page, cx, BANK);
            page.update_in(cx, |page, window, cx| {
                page.stage_change(OptionChange::Skip(1), window, cx);
            });
            assert!(
                matches!(saved(&path), Restore::Restored(draft) if draft.options.skip_rows == 1)
            );
        }

        #[gpui_kit::test]
        fn answering_saves_the_session(cx: &mut TestAppContext) {
            let (_dir, path) = temp_store();
            let (page, _, cx) = mount_with(cx, DraftStore::new(Some(path.clone())));
            load(&page, cx, BANK);
            page.update_in(cx, |page, _, cx| page.skip(cx));
            let session = page.read_with(cx, |page, _| page.session().cloned());
            assert_eq!(saved_session(&path), session);
        }

        #[gpui_kit::test]
        fn default_account_change_saves_it(cx: &mut TestAppContext) {
            let (_dir, path) = temp_store();
            let (page, _, cx) = mount_with(cx, DraftStore::new(Some(path.clone())));
            load(&page, cx, BANK);
            page.update_in(cx, |page, _, cx| page.set_default_account("Checking", cx));
            assert_eq!(
                saved_session(&path).map(|s| s.default_account().to_owned()),
                Some("Checking".to_owned())
            );
        }

        #[gpui_kit::test]
        fn removing_a_bad_row_saves_it(cx: &mut TestAppContext) {
            let (_dir, path) = temp_store();
            let (page, _, cx) = mount_with(cx, DraftStore::new(Some(path.clone())));
            load(&page, cx, BAD);
            page.update_in(cx, |page, _, cx| page.remove_bad_row(0, cx));
            assert_eq!(saved_session(&path).map(|s| s.bad_rows().len()), Some(0));
        }

        #[gpui_kit::test]
        fn restoring_resumes_the_import(cx: &mut TestAppContext) {
            let (_dir, path) = temp_store();
            let (page, _, cx) = mount_with(cx, DraftStore::new(Some(path.clone())));
            load(&page, cx, BAD);
            page.update_in(cx, |page, _, cx| page.set_default_account("Checking", cx));
            let before = page.read_with(cx, |page, _| page.session().cloned());
            let (again, cx) = cx.add_window_view(|window, cx| {
                ImportPage::with_drafts(DraftStore::new(Some(path.clone())), window, cx)
            });
            let event = again.update_in(cx, ImportPage::restore_draft);
            let after = again.read_with(cx, |page, _| page.session().cloned());
            assert_eq!(
                (event, after == before),
                (
                    Some(PageEvent::Notice(
                        "Restored unfinished import of \"bank.csv\" (2 rows, 1 needs fixing)"
                            .into()
                    )),
                    true
                )
            );
        }

        #[gpui_kit::test]
        fn restoring_fills_the_default_account_input(cx: &mut TestAppContext) {
            let (_dir, path) = temp_store();
            let (page, _, cx) = mount_with(cx, DraftStore::new(Some(path.clone())));
            load(&page, cx, BANK);
            page.update_in(cx, |page, _, cx| page.set_default_account("Checking", cx));
            let (again, cx) = cx.add_window_view(|window, cx| {
                ImportPage::with_drafts(DraftStore::new(Some(path.clone())), window, cx)
            });
            again.update_in(cx, ImportPage::restore_draft);
            let typed = again.read_with(cx, |page, cx| {
                page.default_account.input.read(cx).value().to_string()
            });
            assert_eq!(typed, "Checking");
        }

        #[gpui_kit::test]
        fn restoring_a_damaged_draft_reports_it(cx: &mut TestAppContext) {
            let (_dir, path) = temp_store();
            std::fs::write(&path, "{ not json").unwrap();
            let (page, _, cx) = mount_with(cx, DraftStore::new(Some(path)));
            let event = page.update_in(cx, ImportPage::restore_draft);
            assert!(matches!(event, Some(PageEvent::Error(message))
                if message.starts_with("Could not restore the unfinished import")));
        }

        #[gpui_kit::test]
        fn nothing_to_restore_says_nothing(cx: &mut TestAppContext) {
            let (_dir, path) = temp_store();
            let (page, _, cx) = mount_with(cx, DraftStore::new(Some(path)));
            assert_eq!(page.update_in(cx, ImportPage::restore_draft), None);
        }

        #[gpui_kit::test]
        fn successful_import_deletes_the_draft_and_clears_the_page(cx: &mut TestAppContext) {
            let (_dir, path) = temp_store();
            let (page, _, cx) = mount_with(cx, DraftStore::new(Some(path.clone())));
            load(&page, cx, BANK);
            page.update_in(cx, |page, window, cx| {
                let command = Command::ImportTransactions {
                    batch: ImportBatch::default(),
                    duplicates: 0,
                };
                page.command_succeeded(&command, window, cx);
            });
            let cleared = page.read_with(cx, |page, _| page.flow().is_none());
            assert_eq!((cleared, path.exists()), (true, false));
        }
    }

    mod closing {
        use super::*;

        #[gpui_kit::test]
        fn discard_deletes_the_draft_and_clears_the_page(cx: &mut TestAppContext) {
            let (_dir, path) = temp_store();
            let (page, _, cx) = mount_with(cx, DraftStore::new(Some(path.clone())));
            load(&page, cx, BANK);
            page.update_in(cx, ImportPage::discard);
            let cleared = page.read_with(cx, |page, _| page.flow().is_none());
            assert_eq!((cleared, path.exists()), (true, false));
        }

        #[gpui_kit::test]
        fn save_copy_writes_the_session_csv(cx: &mut TestAppContext) {
            let (dir, path) = temp_store();
            let copy = dir.path().join("copy.csv");
            let (page, _, cx) = mount_with(cx, DraftStore::new(Some(path)));
            load(&page, cx, BAD);
            let csv = page.read_with(cx, |page, _| page.session().map(ImportSession::to_csv));
            page.update_in(cx, |page, window, cx| page.save_copy(&copy, window, cx));
            assert_eq!(std::fs::read_to_string(&copy).ok(), csv);
        }

        #[gpui_kit::test]
        fn save_copy_before_loading_writes_the_original(cx: &mut TestAppContext) {
            let (dir, path) = temp_store();
            let copy = dir.path().join("copy.csv");
            let (page, _, cx) = mount_with(cx, DraftStore::new(Some(path)));
            open(&page, cx, BANK);
            page.update_in(cx, |page, window, cx| page.save_copy(&copy, window, cx));
            assert_eq!(std::fs::read_to_string(&copy).ok().as_deref(), Some(BANK));
        }

        #[gpui_kit::test]
        fn save_copy_reports_and_clears_the_page(cx: &mut TestAppContext) {
            let (dir, path) = temp_store();
            let copy = dir.path().join("copy.csv");
            let (page, events, cx) = mount_with(cx, DraftStore::new(Some(path.clone())));
            load(&page, cx, BAD);
            page.update_in(cx, |page, window, cx| page.save_copy(&copy, window, cx));
            cx.run_until_parked();
            let cleared = page.read_with(cx, |page, _| page.flow().is_none());
            assert_eq!(
                (cleared, path.exists(), events.borrow().last().cloned()),
                (
                    true,
                    false,
                    Some(PageEvent::Notice(
                        "Saved 2 rows of the unfinished import to \"copy.csv\"".into()
                    ))
                )
            );
        }

        #[gpui_kit::test]
        fn failed_save_copy_keeps_the_import(cx: &mut TestAppContext) {
            let (dir, path) = temp_store();
            // A directory cannot be written as a file.
            let copy = dir.path().to_path_buf();
            let (page, events, cx) = mount_with(cx, DraftStore::new(Some(path.clone())));
            load(&page, cx, BANK);
            page.update_in(cx, |page, window, cx| page.save_copy(&copy, window, cx));
            cx.run_until_parked();
            let kept = page.read_with(cx, |page, _| page.session().is_some());
            assert!(
                kept && path.exists()
                    && matches!(events.borrow().last(), Some(PageEvent::Error(_)))
            );
        }
    }

    mod transfers {
        use super::*;
        use crate::fixtures::{account, date, txn};

        const CARD: &str = "Date,Description,Amount\n11/3/2026,PAYMENT THANK YOU,500.00\n";

        /// The card file loaded with Card as default account, Checking's
        /// $500 payment already saved two days earlier.
        fn mount_card(
            cx: &mut TestAppContext,
        ) -> (Entity<ImportPage>, Events, &mut VisualTestContext) {
            let (page, events, cx) = mount(cx);
            let (bank, payee) = (account(1, "Bank", true), account(2, "Card payment", false));
            let data = Snapshot {
                transactions: vec![txn(7, date(2026, 11, 1), 50_000, &bank, &payee)],
                ..Snapshot::default()
            };
            page.update_in(cx, |page, window, cx| {
                page.set_data(Rc::new(data), window, cx);
            });
            open(&page, cx, CARD);
            page.update_in(cx, |page, window, cx| {
                page.default_account.set_text("Card", window, cx);
                page.load_rows(window, cx);
            });
            (page, events, cx)
        }

        fn offers(page: &Entity<ImportPage>, cx: &mut VisualTestContext) -> Vec<TransferOffer> {
            page.read_with(cx, |page, _| {
                page.session()
                    .map(ImportSession::transfer_offers)
                    .unwrap_or_default()
            })
        }

        #[gpui_kit::test]
        fn loading_reports_the_offer(cx: &mut TestAppContext) {
            let (_, events, _) = mount_card(cx);
            assert!(events.borrow().contains(&PageEvent::Notice(
                "Found 1 possible transfer: keep one transfer instead of two transactions?".into()
            )));
        }

        #[gpui_kit::test]
        fn keep_one_marks_the_offer(cx: &mut TestAppContext) {
            let (page, _, cx) = mount_card(cx);
            let key = offers(&page, cx)[0].key;
            page.update(cx, |page, cx| page.keep_one_transfer(key, cx));
            assert!(offers(&page, cx)[0].keep_one);
        }

        #[gpui_kit::test]
        fn keep_both_drops_the_offer(cx: &mut TestAppContext) {
            let (page, _, cx) = mount_card(cx);
            let key = offers(&page, cx)[0].key;
            page.update(cx, |page, cx| page.keep_both(key, cx));
            assert!(offers(&page, cx).is_empty());
        }

        #[gpui_kit::test]
        fn kept_transfer_imports_one_replacing_the_saved_half(cx: &mut TestAppContext) {
            let (page, events, cx) = mount_card(cx);
            page.update(cx, |page, cx| page.keep_all_transfers(cx));
            page.update(cx, |page, cx| page.import(cx));
            let replaces = events.borrow().iter().find_map(|event| match event {
                PageEvent::Run(Command::ImportTransactions { batch, .. }) => {
                    Some(batch.replaces.clone())
                }
                _ => None,
            });
            assert_eq!(replaces, Some(vec![txn_core::TransactionId(7)]));
        }
    }

    mod export_transactions {
        use super::*;
        use crate::fixtures::{account, date, txn};

        /// Mounts the page with two transactions, in November and December.
        fn mount_with_transactions(
            cx: &mut TestAppContext,
        ) -> (Entity<ImportPage>, Events, &mut VisualTestContext) {
            let (page, events, cx) = mount(cx);
            let (bank, cafe) = (account(1, "Bank", true), account(2, "Cafe", false));
            let data = Snapshot {
                transactions: vec![
                    txn(1, date(2026, 11, 3), 540, &bank, &cafe),
                    txn(2, date(2026, 12, 1), 250, &bank, &cafe),
                ],
                ..Snapshot::default()
            };
            page.update_in(cx, |page, window, cx| {
                page.set_data(Rc::new(data), window, cx);
            });
            (page, events, cx)
        }

        fn pick(
            page: &Entity<ImportPage>,
            cx: &mut VisualTestContext,
            from: Option<NaiveDate>,
            until: Option<NaiveDate>,
        ) {
            page.update(cx, |page, cx| {
                page.set_export_from(from, cx);
                page.set_export_until(until, cx);
            });
        }

        fn export(page: &Entity<ImportPage>, cx: &mut VisualTestContext) {
            page.update_in(cx, ImportPage::export_transactions);
            cx.run_until_parked();
        }

        #[gpui_kit::test]
        fn reversed_dates_report_the_error_and_ask_nothing(cx: &mut TestAppContext) {
            let (page, events, cx) = mount_with_transactions(cx);
            pick(&page, cx, Some(date(2026, 12, 1)), Some(date(2026, 11, 1)));
            export(&page, cx);
            assert_eq!(
                (events.borrow().clone(), cx.did_prompt_for_new_path()),
                (vec![PageEvent::Error("From is after Until".into())], false)
            );
        }

        #[gpui_kit::test]
        fn empty_range_reports_the_error_and_asks_nothing(cx: &mut TestAppContext) {
            let (page, events, cx) = mount_with_transactions(cx);
            pick(&page, cx, Some(date(2027, 1, 1)), None);
            export(&page, cx);
            assert_eq!(
                (events.borrow().clone(), cx.did_prompt_for_new_path()),
                (
                    vec![PageEvent::Error(
                        "No transactions to export in that date range".into()
                    )],
                    false
                )
            );
        }

        #[gpui_kit::test]
        fn writes_the_range_without_a_file_loaded(cx: &mut TestAppContext) {
            let dir = tempfile::tempdir().unwrap();
            let out = dir.path().join("december.csv");
            let (page, events, cx) = mount_with_transactions(cx);
            pick(&page, cx, Some(date(2026, 12, 1)), None);
            export(&page, cx);
            let chosen = out.clone();
            cx.simulate_new_path_selection(move |_| Some(chosen));
            cx.run_until_parked();
            let written = std::fs::read_to_string(&out).unwrap();
            assert_eq!(
                (written.lines().count(), events.borrow().last().cloned()),
                (
                    2,
                    Some(PageEvent::Notice(
                        "Exported 1 transaction to \"december.csv\"".into()
                    ))
                )
            );
        }

        #[gpui_kit::test]
        fn cancelled_dialog_writes_and_reports_nothing(cx: &mut TestAppContext) {
            let (page, events, cx) = mount_with_transactions(cx);
            export(&page, cx);
            cx.simulate_new_path_selection(|_| None);
            cx.run_until_parked();
            assert!(events.borrow().is_empty());
        }

        #[gpui_kit::test]
        fn failed_write_is_reported(cx: &mut TestAppContext) {
            let dir = tempfile::tempdir().unwrap();
            // A directory cannot be written as a file.
            let chosen = dir.path().to_path_buf();
            let (page, events, cx) = mount_with_transactions(cx);
            export(&page, cx);
            cx.simulate_new_path_selection(move |_| Some(chosen));
            cx.run_until_parked();
            assert!(matches!(
                events.borrow().last(),
                Some(PageEvent::Error(message)) if message.starts_with("Could not save")
            ));
        }

        #[gpui_kit::test]
        fn picked_range_survives_a_sync(cx: &mut TestAppContext) {
            let (page, _, cx) = mount_with_transactions(cx);
            pick(&page, cx, Some(date(2026, 11, 1)), Some(date(2026, 11, 30)));
            page.update_in(cx, |page, window, cx| {
                page.set_data(Rc::new(Snapshot::default()), window, cx);
            });
            let form = page.read_with(cx, |page, _| page.export.clone());
            assert_eq!(
                form,
                ExportForm {
                    from: "11/1/2026".into(),
                    until: "11/30/2026".into(),
                }
            );
        }
    }

    /// Blank accounts are filled from the user's earlier transactions.
    mod history {
        use super::*;
        use crate::fixtures::{account, date, txn};

        fn earlier() -> Rc<Snapshot> {
            let mut coffee = txn(
                1,
                date(2026, 10, 1),
                400,
                &account(1, "Card", true),
                &account(2, "Beans", false),
            );
            coffee.memo = "STARBUCKS".into();
            Rc::new(Snapshot {
                transactions: vec![coffee],
                ..Snapshot::default()
            })
        }

        fn to_side(page: &Entity<ImportPage>, cx: &mut VisualTestContext) -> Option<Filled> {
            page.read_with(cx, |page, _| page.session().map(|s| s.account(0, Side::To)))
        }

        #[gpui_kit::test]
        fn loading_rows_fills_from_history_and_says_so(cx: &mut TestAppContext) {
            let (page, events, cx) = mount(cx);
            page.update_in(cx, |page, window, cx| page.set_data(earlier(), window, cx));
            load(&page, cx, BANK);
            cx.run_until_parked();
            assert_eq!(
                (to_side(&page, cx), events.borrow().as_slice()),
                (
                    Some(Filled::History("Beans".into())),
                    [PageEvent::Notice(
                        "Filled 2 accounts from earlier transactions".into()
                    )]
                    .as_slice()
                )
            );
        }

        #[gpui_kit::test]
        fn a_sync_after_loading_refreshes_history(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx);
            load(&page, cx, BANK);
            page.update_in(cx, |page, window, cx| page.set_data(earlier(), window, cx));
            assert_eq!(to_side(&page, cx), Some(Filled::History("Beans".into())));
        }

        #[gpui_kit::test]
        fn restoring_a_draft_fills_from_history(cx: &mut TestAppContext) {
            let (_dir, path) = temp_store();
            let (page, _, cx) = mount_with(cx, DraftStore::new(Some(path.clone())));
            load(&page, cx, BANK);
            let (again, cx) = cx.add_window_view(|window, cx| {
                ImportPage::with_drafts(DraftStore::new(Some(path.clone())), window, cx)
            });
            again.update_in(cx, |page, window, cx| page.set_data(earlier(), window, cx));
            again.update_in(cx, ImportPage::restore_draft);
            assert_eq!(to_side(&again, cx), Some(Filled::History("Beans".into())));
        }
    }

    mod colours {
        use super::*;

        #[test]
        fn missing_uses_the_neutral_colour() {
            let maroon = Rgb::from_u32(0x006e_2b2b);
            let palette = Palette {
                neutral: Some(maroon),
                ..Palette::default()
            };
            assert_eq!(missing_colors(&palette).background, maroon);
        }

        #[test]
        fn missing_text_reads_on_a_dark_neutral() {
            let palette = Palette {
                neutral: Some(Rgb::from_u32(0x006e_2b2b)),
                ..Palette::default()
            };
            assert!(missing_colors(&palette).text.is_light());
        }
    }

    /// A sync pushes fresh data part way through an import.
    mod sync_mid_import {
        use super::*;
        use crate::fixtures::account;

        fn sync(page: &Entity<ImportPage>, cx: &mut VisualTestContext) {
            page.update_in(cx, |page, window, cx| {
                let fresh = Snapshot {
                    accounts: vec![account(1, "Added Elsewhere", true)],
                    ..Snapshot::default()
                };
                page.set_data(Rc::new(fresh), window, cx);
            });
            cx.run_until_parked();
        }

        #[gpui_kit::test]
        fn keeps_the_opened_file_and_mapping(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx);
            open(&page, cx, BANK);
            sync(&page, cx);
            let amount = page.read_with(cx, |page, cx| page.selected_column(Field::Amount, cx));
            assert_eq!(amount, Some(2));
        }

        #[gpui_kit::test]
        fn keeps_the_loaded_rows(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx);
            load(&page, cx, BANK);
            sync(&page, cx);
            assert_eq!(missing(&page, cx), Some(4));
        }

        #[gpui_kit::test]
        fn keeps_a_change_waiting_for_confirmation(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx);
            load(&page, cx, BANK);
            page.update_in(cx, |page, window, cx| {
                page.stage_change(OptionChange::Skip(1), window, cx);
            });
            sync(&page, cx);
            assert_eq!(
                page.read_with(cx, |page, _| page.pending),
                Some(OptionChange::Skip(1))
            );
        }
    }

    mod column_choices {
        use super::*;

        #[test]
        fn required_fields_offer_only_columns() {
            let titles: Vec<String> = column_choices(&["Date".into(), "Memo".into()], true)
                .iter()
                .map(|c| c.title.to_string())
                .collect();
            assert_eq!(titles, ["Date", "Memo"]);
        }

        #[test]
        fn optional_fields_offer_none_first() {
            let values: Vec<Option<usize>> = column_choices(&["Date".into()], false)
                .iter()
                .map(|c| c.value)
                .collect();
            assert_eq!(values, [None, Some(0)]);
        }
    }

    mod profiles {
        use txn_core::ImportProfileId;
        use txn_core::import::{ColumnMap, CsvOptions};

        use super::*;

        fn chase() -> ImportProfile {
            let mut columns = ColumnMap::default();
            columns.set(Field::Date, Some(0));
            columns.set(Field::Description, Some(1));
            columns.set(Field::Amount, Some(2));
            ImportProfile {
                id: ImportProfileId(3),
                name: "Chase".into(),
                options: CsvOptions {
                    has_header: true,
                    skip_rows: 1,
                },
                columns,
                default_account: "Checking".into(),
            }
        }

        const CHASE_FILE: &str = "When,What,How much\n\
            Account 1234,,\n\
            11/3/2026,STARBUCKS,-5.40\n";

        fn mount_with_profiles(
            cx: &mut TestAppContext,
        ) -> (Entity<ImportPage>, Events, &mut VisualTestContext) {
            let (page, events, cx) = mount(cx);
            page.update_in(cx, |page, window, cx| {
                let data = Snapshot {
                    import_profiles: vec![chase()],
                    ..Snapshot::default()
                };
                page.set_data(Rc::new(data), window, cx);
            });
            (page, events, cx)
        }

        #[gpui_kit::test]
        fn using_a_profile_loads_the_rows_with_its_default_account(cx: &mut TestAppContext) {
            let (page, events, cx) = mount_with_profiles(cx);
            open(&page, cx, CHASE_FILE);
            page.update_in(cx, |page, window, cx| page.use_profile("chase", window, cx));
            let (rows, account, picked) = page.read_with(cx, |page, cx| {
                (
                    page.session().map(|s| s.rows().len()),
                    page.default_account.input.read(cx).value().to_string(),
                    page.picked_profile().map(str::to_owned),
                )
            });
            assert_eq!(
                (rows, account.as_str(), picked.as_deref()),
                (Some(1), "Checking", Some("Chase"))
            );
            assert!(events.borrow().iter().any(|e| matches!(e,
                PageEvent::Notice(text) if *text == messages::profile_applied("Chase", "bank.csv"))));
        }

        #[gpui_kit::test]
        fn the_profile_reads_the_next_file_too(cx: &mut TestAppContext) {
            let (page, _, cx) = mount_with_profiles(cx);
            open(&page, cx, CHASE_FILE);
            page.update_in(cx, |page, window, cx| page.use_profile("Chase", window, cx));
            page.update_in(cx, ImportPage::discard);
            open(&page, cx, CHASE_FILE);
            assert_eq!(
                page.read_with(cx, |page, _| page.session().map(|s| s.rows().len())),
                Some(1)
            );
        }

        #[gpui_kit::test]
        fn save_sends_the_current_settings(cx: &mut TestAppContext) {
            let (page, _, cx) = mount_with_profiles(cx);
            open(&page, cx, BANK);
            page.update_in(cx, |page, window, cx| {
                page.profile_name
                    .update(cx, |input, cx| input.set_value("Amex", window, cx));
            });
            let command = page.update_in(cx, ImportPage::save_profile);
            let expected = page.read_with(cx, |page, _| {
                let flow = page.flow().unwrap();
                ImportProfileDraft::new("Amex", flow.options(), flow.columns(), "")
            });
            assert_eq!(command, Some(Command::SaveImportProfile(expected)));
        }

        #[gpui_kit::test]
        fn a_blank_name_is_an_error(cx: &mut TestAppContext) {
            let (page, events, cx) = mount_with_profiles(cx);
            open(&page, cx, BANK);
            let command = page.update_in(cx, ImportPage::save_profile);
            assert_eq!(command, None);
            assert!(events.borrow().iter().any(|e| matches!(e,
                PageEvent::Error(text) if text == messages::PROFILE_NAME_MISSING)));
        }

        #[gpui_kit::test]
        fn a_deleted_profile_is_no_longer_used(cx: &mut TestAppContext) {
            let (page, _, cx) = mount_with_profiles(cx);
            open(&page, cx, CHASE_FILE);
            page.update_in(cx, |page, window, cx| page.use_profile("Chase", window, cx));
            page.update_in(cx, |page, window, cx| {
                page.set_data(Rc::new(Snapshot::default()), window, cx);
            });
            assert_eq!(
                page.read_with(cx, |page, _| page.picked_profile().map(str::to_owned)),
                None
            );
        }
    }
}
