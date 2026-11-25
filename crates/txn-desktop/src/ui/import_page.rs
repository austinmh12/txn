//! Import page: choose a CSV file, pick a default account, answer for rows
//! still missing an account (or skip them to use their descriptions), then
//! import everything in one go.

use std::path::Path;
use std::rc::Rc;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::InputEvent;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::{
    App, Context, Div, EventEmitter, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, PathPromptOptions, Render, Styled as _, Subscription, Window, div,
    prelude::FluentBuilder as _, px, rgb,
};
use txn_core::import::{Answer, Filled, ImportError, ImportSession, Side, parse_csv};
use txn_core::messages::plural;
use txn_core::{Snapshot, format_date};

use crate::command::Command;
use crate::grid::Align;
use crate::ui::PageEvent;
use crate::ui::name_input::AccountInput;
use crate::ui::style::{SHEET_TEXT, empty_note, field, header_cell, panel, sheet_row, text_cell};

/// Highlight of a missing account in the preview.
const MISSING_BG: u32 = 0x00fc_e8b2;

/// The Import page view.
pub struct ImportPage {
    data: Rc<Snapshot>,
    file_name: Option<String>,
    session: Option<ImportSession>,
    problems: Vec<String>,
    default_account: AccountInput,
    answer: AccountInput,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<PageEvent> for ImportPage {}

impl ImportPage {
    /// Creates the page with no file loaded.
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let default_account = AccountInput::new("None", window, cx);
        let answer = AccountInput::new("Type an account", window, cx);
        let subscriptions = vec![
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
        ];
        Self {
            data: Rc::default(),
            file_name: None,
            session: None,
            problems: Vec::new(),
            default_account,
            answer,
            _subscriptions: subscriptions,
        }
    }

    /// Shows freshly loaded data (for account suggestions and duplicates).
    pub fn set_data(&mut self, data: Rc<Snapshot>, _: &mut Window, cx: &mut Context<Self>) {
        self.default_account.set_items(&data.accounts, cx);
        self.answer.set_items(&data.accounts, cx);
        self.data = data;
        cx.notify();
    }

    /// Clears the loaded file after a successful import.
    pub fn command_succeeded(&mut self, command: &Command, _: &mut Window, cx: &mut Context<Self>) {
        if matches!(command, Command::ImportTransactions { .. }) {
            self.session = None;
            self.file_name = None;
            self.problems.clear();
            cx.notify();
        }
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
            let _ = this.update(cx, |this, cx| match text {
                Ok(text) => this.load_text(name, &text, cx),
                Err(error) => {
                    this.session = None;
                    this.problems = vec![format!("Could not read \"{name}\": {error}")];
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Parses `text` (from the file called `name`) and starts a new session,
    /// or lists the file's problems.
    pub fn load_text(&mut self, name: String, text: &str, cx: &mut Context<Self>) {
        self.file_name = Some(name);
        match parse_csv(text) {
            Ok(rows) => {
                let mut session = ImportSession::new(rows);
                session.set_default_account(&self.default_account.input.read(cx).value());
                self.session = Some(session);
                self.problems.clear();
            }
            Err(error) => {
                self.session = None;
                self.problems = problems(&error);
            }
        }
        cx.notify();
    }

    /// Fills sides the default account applies to.
    pub fn set_default_account(&mut self, name: &str, cx: &mut Context<Self>) {
        if let Some(session) = &mut self.session {
            session.set_default_account(name);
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
        if let Some(session) = &mut self.session {
            session.skip_all();
        }
        cx.notify();
    }

    /// Asks the app to save the import, or shows why it cannot.
    pub fn import(&mut self, cx: &mut Context<Self>) {
        let Some(session) = &self.session else {
            return;
        };
        match session.plan(&self.data.transactions) {
            Ok(plan) => {
                self.problems.clear();
                cx.emit(PageEvent::Run(Command::ImportTransactions {
                    batch: plan.batch,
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

    /// The loaded rows and answers, if a file is loaded.
    #[cfg(test)]
    pub fn session(&self) -> Option<&ImportSession> {
        self.session.as_ref()
    }

    /// Why the file cannot be imported, one line per problem.
    #[cfg(test)]
    pub fn problems(&self) -> &[String] {
        &self.problems
    }

    /// Records `answer` for the current question; `true` if accepted.
    fn answer_current(&mut self, answer: Answer, cx: &mut Context<Self>) -> bool {
        let Some(session) = &mut self.session else {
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
        cx.notify();
        accepted
    }

    fn render_controls(&self, session: &ImportSession, cx: &mut Context<Self>) -> Div {
        let missing = session.missing_count();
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
                v_flex()
                    .gap_2()
                    .p_2()
                    .bg(rgb(MISSING_BG))
                    .text_color(rgb(SHEET_TEXT))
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
                    .text_color(rgb(0x0018_7a3d))
                    .child("Every row has both accounts."),
            );
        }
        controls.child(
            h_flex()
                .gap_3()
                .items_center()
                .child(
                    Button::new("import")
                        .label(format!(
                            "Import {}",
                            plural(session.rows().len(), "transaction")
                        ))
                        .primary()
                        .disabled(missing > 0)
                        .on_click(cx.listener(|this, _, _, cx| this.import(cx))),
                )
                .when(missing > 0, |row| {
                    row.child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(format!("{} still needed", plural(missing, "account"))),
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

fn capitalise(text: &str) -> String {
    let mut chars = text.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// A From/To cell: "?" on yellow when missing, descriptions in italics.
fn account_cell(filled: Filled, asked: bool) -> Div {
    match filled {
        Filled::Missing => text_cell("?", None, Align::Left)
            .bg(rgb(MISSING_BG))
            .text_color(rgb(SHEET_TEXT))
            .font_weight(FontWeight::BOLD)
            .when(asked, |cell| cell.border_2().border_color(rgb(0x00e3_9b00))),
        Filled::Memo(name) => text_cell(name, None, Align::Left).italic(),
        Filled::File(name) | Filled::Default(name) | Filled::Typed(name) => {
            text_cell(name, None, Align::Left)
        }
    }
}

/// Line | Date | Description | Amount | Category | From | To for every row.
fn preview(session: &ImportSession, cx: &App) -> Div {
    let question = session.next_question();
    let header = sheet_row(cx)
        .child(header_cell("Line", Some(55.), Align::Right))
        .child(header_cell("Date", Some(95.), Align::Left))
        .child(header_cell("Description", None, Align::Left))
        .child(header_cell("Amount", Some(110.), Align::Right))
        .child(header_cell("Category", Some(130.), Align::Left))
        .child(header_cell("From", None, Align::Left))
        .child(header_cell("To", None, Align::Left));
    let rows = session.rows().iter().enumerate().map(|(index, row)| {
        let asked = |side| question == Some((index, side));
        sheet_row(cx)
            .child(text_cell(row.line.to_string(), Some(55.), Align::Right))
            .child(text_cell(format_date(row.date), Some(95.), Align::Left))
            .child(text_cell(row.memo.clone(), None, Align::Left))
            .child(text_cell(row.amount.to_string(), Some(110.), Align::Right))
            .child(text_cell(row.category.clone(), Some(130.), Align::Left))
            .child(account_cell(
                session.account(index, Side::From),
                asked(Side::From),
            ))
            .child(account_cell(
                session.account(index, Side::To),
                asked(Side::To),
            ))
    });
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
        let chooser = h_flex()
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
                    .child(self.file_name.clone().unwrap_or_else(|| {
                        "Needs Date, Description (or Memo) and Amount columns; \
                         Category, From and To are optional."
                            .to_owned()
                    })),
            );
        let mut form = v_flex().gap_3().p_3().child(chooser);
        if let Some(session) = self.session.clone() {
            form = form.child(self.render_controls(&session, cx));
        }
        let problems = v_flex()
            .gap_1()
            .text_sm()
            .text_color(cx.theme().danger)
            .children(self.problems.iter().map(|p| div().child(p.clone())));
        let body = match &self.session {
            Some(session) => panel(
                format!("Preview · {}", plural(session.rows().len(), "row")),
                cx,
            )
            .flex_1()
            .min_h_0()
            .child(preview(session, cx)),
            None => div().child(empty_note("Choose a CSV file to preview it here.", cx)),
        };
        v_flex()
            .size_full()
            .gap_3()
            .p_3()
            .child(panel("Import CSV", cx).child(form))
            .when(!self.problems.is_empty(), |page| page.child(problems))
            .child(body)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use gpui_kit::{Entity, TestAppContext, VisualTestContext};

    use super::*;

    const BANK: &str = "Date,Description,Amount,Balance\n\
        11/3/2026,STARBUCKS,-5.40,100.00\n\
        11/4/2026,PAYROLL,1500.00,1600.00\n";

    type Events = Rc<RefCell<Vec<PageEvent>>>;

    fn mount(cx: &mut TestAppContext) -> (Entity<ImportPage>, Events, &mut VisualTestContext) {
        cx.update(gpui_kit::init);
        let (page, cx) = cx.add_window_view(ImportPage::new);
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

    fn load(page: &Entity<ImportPage>, cx: &mut VisualTestContext, text: &str) {
        page.update_in(cx, |page, _, cx| {
            page.load_text("bank.csv".into(), text, cx);
        });
    }

    fn missing(page: &Entity<ImportPage>, cx: &mut VisualTestContext) -> Option<usize> {
        page.read_with(cx, |page, _| {
            page.session().map(ImportSession::missing_count)
        })
    }

    #[gpui_kit::test]
    fn loading_a_file_starts_a_session(cx: &mut TestAppContext) {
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

    #[gpui_kit::test]
    fn successful_import_clears_the_file(cx: &mut TestAppContext) {
        let (page, _, cx) = mount(cx);
        load(&page, cx, BANK);
        page.update_in(cx, |page, window, cx| {
            let command = Command::ImportTransactions {
                batch: txn_core::import::ImportBatch::default(),
                duplicates: 0,
            };
            page.command_succeeded(&command, window, cx);
        });
        assert_eq!(missing(&page, cx), None);
    }
}
