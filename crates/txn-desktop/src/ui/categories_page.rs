//! Categories page: list, add, rename and delete categories. The protected
//! "Other" category is shown locked.

use std::rc::Rc;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::{
    AppContext as _, Context, Div, Entity, EventEmitter, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, Styled as _, Subscription, Window, div, px,
};
use txn_core::messages::confirm_delete_category;
use txn_core::{Category, CategoryId, OTHER_CATEGORY, Snapshot, filter_by_name};

use crate::command::Command;
use crate::grid::Align;
use crate::ui::style::{empty_note, header_cell, panel, sheet_row, text_cell};
use crate::ui::{PageEvent, row_id};

/// The Categories page view.
pub struct CategoriesPage {
    data: Rc<Snapshot>,
    new_name: Entity<InputState>,
    filter: Entity<InputState>,
    filter_text: String,
    renaming: Option<CategoryId>,
    rename_input: Entity<InputState>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<PageEvent> for CategoriesPage {}

impl CategoriesPage {
    /// Creates the page.
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let new_name = cx.new(|cx| InputState::new(window, cx).placeholder("New category name"));
        let rename_input = cx.new(|cx| InputState::new(window, cx));
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Filter categories"));
        let subscriptions = vec![
            cx.subscribe_in(&filter, window, |this, input, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.filter_text = input.read(cx).value().to_string();
                    cx.notify();
                }
            }),
            cx.subscribe_in(
                &new_name,
                window,
                |this, _, event: &InputEvent, window, cx| match event {
                    InputEvent::PressEnter { .. } => this.add(window, cx),
                    InputEvent::Change => cx.notify(),
                    InputEvent::Focus | InputEvent::Blur => {}
                },
            ),
            cx.subscribe_in(
                &rename_input,
                window,
                |this, _, event: &InputEvent, window, cx| {
                    if matches!(event, InputEvent::PressEnter { .. }) {
                        this.save_rename(window, cx);
                    }
                },
            ),
        ];
        Self {
            data: Rc::default(),
            new_name,
            filter,
            filter_text: String::new(),
            renaming: None,
            rename_input,
            _subscriptions: subscriptions,
        }
    }

    /// Shows freshly loaded data.
    pub fn set_data(&mut self, data: Rc<Snapshot>, _: &mut Window, cx: &mut Context<Self>) {
        self.data = data;
        cx.notify();
    }

    /// Clears the add box or leaves rename mode after success.
    pub fn command_succeeded(
        &mut self,
        command: &Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match command {
            Command::CreateCategory(_) => {
                self.new_name
                    .update(cx, |input, cx| input.set_value("", window, cx));
            }
            Command::RenameCategory { id, .. } if self.renaming == Some(*id) => {
                self.renaming = None;
            }
            _ => return,
        }
        cx.notify();
    }

    /// Names of the categories the filter lets through.
    #[cfg(test)]
    pub fn shown(&self) -> Vec<String> {
        filter_by_name(&self.data.categories, &self.filter_text)
            .iter()
            .map(|c| c.name.clone())
            .collect()
    }

    /// The category being renamed, if any.
    #[cfg(test)]
    pub fn renaming(&self) -> Option<CategoryId> {
        self.renaming
    }

    /// Asks the app to add the typed category.
    pub fn add(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let name = self.new_name.read(cx).value().trim().to_owned();
        if !name.is_empty() {
            cx.emit(PageEvent::Run(Command::CreateCategory(name)));
        }
    }

    /// Switches a row to an inline rename box. "Other" cannot be renamed.
    pub fn start_rename(&mut self, id: CategoryId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(category) = self.editable(id) else {
            return;
        };
        let name = category.name.clone();
        self.renaming = Some(id);
        self.rename_input.update(cx, |input, cx| {
            input.set_value(name, window, cx);
            input.focus(window, cx);
        });
        cx.notify();
    }

    /// Leaves rename mode without saving.
    pub fn cancel_rename(&mut self, cx: &mut Context<Self>) {
        self.renaming = None;
        cx.notify();
    }

    /// Asks the app to rename the category being edited.
    pub fn save_rename(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let Some(category) = self.renaming.and_then(|id| self.editable(id)) else {
            return;
        };
        let command = Command::RenameCategory {
            id: category.id,
            old_name: category.name.clone(),
            name: self.rename_input.read(cx).value().trim().to_owned(),
        };
        cx.emit(PageEvent::Run(command));
    }

    /// Asks for confirmation before deleting a category.
    pub fn request_delete(&mut self, id: CategoryId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(category) = self.editable(id) else {
            return;
        };
        let category = category.clone();
        let prompt = confirm_delete_category(&category, self.data.category_usage(id));
        let page = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let page = page.clone();
            let category = category.clone();
            alert
                .title("Delete category")
                .description(prompt.clone())
                .show_cancel(true)
                .ok_text("Delete")
                .on_ok(move |_, _, cx| {
                    let category = category.clone();
                    page.update(cx, |_, cx| Self::confirm_delete(category, cx))
                        .is_ok()
                })
        });
    }

    /// Asks the app to delete the category (after the user confirmed).
    pub fn confirm_delete(category: Category, cx: &mut Context<Self>) {
        cx.emit(PageEvent::Run(Command::DeleteCategory(category)));
    }

    /// The category with `id` unless it is the protected "Other".
    fn editable(&self, id: CategoryId) -> Option<&Category> {
        self.data
            .categories
            .iter()
            .find(|c| c.id == id && !c.is_protected)
    }

    fn render_row(&self, category: &Category, cx: &mut Context<Self>) -> Div {
        let id = category.id;
        let usage = self.data.category_usage(id).transactions;
        let row = sheet_row(cx);
        if self.renaming == Some(id) {
            return row
                .child(
                    div()
                        .flex_1()
                        .px_1()
                        .child(Input::new(&self.rename_input).small()),
                )
                .child(
                    h_flex()
                        .w(px(170.))
                        .gap_1()
                        .px_1()
                        .child(
                            Button::new("save-rename")
                                .label("Save")
                                .xsmall()
                                .primary()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.save_rename(window, cx);
                                })),
                        )
                        .child(
                            Button::new("cancel-rename")
                                .label("Cancel")
                                .xsmall()
                                .on_click(cx.listener(|this, _, _, cx| this.cancel_rename(cx))),
                        ),
                );
        }
        let actions = if category.is_protected {
            h_flex()
                .w(px(170.))
                .px_2()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child("🔒 Locked")
        } else {
            h_flex()
                .w(px(170.))
                .gap_1()
                .px_1()
                .child(
                    Button::new(row_id("rename-category", id))
                        .label("Rename")
                        .xsmall()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.start_rename(id, window, cx);
                        })),
                )
                .child(
                    Button::new(row_id("delete-category", id))
                        .label("Delete")
                        .xsmall()
                        .danger()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.request_delete(id, window, cx);
                        })),
                )
        };
        row.child(text_cell(category.name.clone(), None, Align::Left))
            .child(text_cell(usage.to_string(), Some(110.), Align::Right))
            .child(actions)
    }
}

impl Render for CategoriesPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let can_add = !self.new_name.read(cx).value().trim().is_empty();
        let header = sheet_row(cx)
            .child(header_cell("Category", None, Align::Left, cx))
            .child(header_cell("Transactions", Some(110.), Align::Right, cx))
            .child(header_cell("", Some(170.), Align::Left, cx));
        let categories = Rc::clone(&self.data);
        let rows: Vec<Div> = filter_by_name(&categories.categories, &self.filter_text)
            .into_iter()
            .map(|category| self.render_row(category, cx))
            .collect();
        let body = if rows.is_empty() {
            v_flex().child(empty_note("No matching categories", cx))
        } else {
            v_flex().children(rows)
        };
        v_flex().size_full().p_3().items_start().child(
            panel("Categories", cx)
                .w(px(560.))
                .max_h_full()
                .child(
                    h_flex()
                        .gap_2()
                        .p_2()
                        .child(div().flex_1().child(Input::new(&self.new_name)))
                        .child(
                            Button::new("add-category")
                                .primary()
                                .label("Add")
                                .disabled(!can_add)
                                .on_click(cx.listener(|this, _, window, cx| this.add(window, cx))),
                        ),
                )
                .child(
                    div()
                        .px_2()
                        .pb_2()
                        .child(Input::new(&self.filter).cleanable(true)),
                )
                .child(header)
                .child(
                    div()
                        .id("category-rows")
                        .flex_1()
                        .min_h_0()
                        .child(body)
                        .overflow_y_scrollbar(),
                )
                .child(
                    div()
                        .p_2()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(format!(
                            "Deleting a category moves its transactions and bills to \"{OTHER_CATEGORY}\"."
                        )),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use gpui_kit::{TestAppContext, VisualTestContext};

    use super::*;
    use crate::fixtures::category;

    fn mount(
        cx: &mut TestAppContext,
    ) -> (
        Entity<CategoriesPage>,
        Rc<RefCell<Vec<PageEvent>>>,
        &mut VisualTestContext,
    ) {
        cx.update(gpui_kit::init);
        let (page, cx) = cx.add_window_view(CategoriesPage::new);
        let data = Rc::new(Snapshot {
            categories: vec![category(4, "Gas"), category(1, "Other")],
            ..Snapshot::default()
        });
        page.update_in(cx, |page, window, cx| page.set_data(data, window, cx));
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

    #[gpui_kit::test]
    fn typing_a_filter_hides_other_categories(cx: &mut TestAppContext) {
        let (page, _, cx) = mount(cx);
        page.update_in(cx, |page, window, cx| {
            page.filter
                .update(cx, |input, cx| input.replace_all("ga", window, cx));
        });
        cx.run_until_parked();
        assert_eq!(page.read_with(cx, |page, _| page.shown()), ["Gas"]);
    }

    #[gpui_kit::test]
    fn other_cannot_be_renamed(cx: &mut TestAppContext) {
        let (page, _, cx) = mount(cx);
        page.update_in(cx, |page, window, cx| {
            page.start_rename(CategoryId(1), window, cx);
        });
        assert_eq!(page.read_with(cx, |page, _| page.renaming()), None);
    }

    #[gpui_kit::test]
    fn rename_emits_old_and_trimmed_new_name(cx: &mut TestAppContext) {
        let (page, events, cx) = mount(cx);
        page.update_in(cx, |page, window, cx| {
            page.start_rename(CategoryId(4), window, cx);
            page.rename_input
                .update(cx, |input, cx| input.set_value(" Fuel ", window, cx));
            page.save_rename(window, cx);
        });
        cx.run_until_parked();
        assert_eq!(
            events.borrow().as_slice(),
            [PageEvent::Run(Command::RenameCategory {
                id: CategoryId(4),
                old_name: "Gas".into(),
                name: "Fuel".into()
            })]
        );
    }

    #[gpui_kit::test]
    fn add_ignores_blank_name(cx: &mut TestAppContext) {
        let (page, events, cx) = mount(cx);
        page.update_in(cx, super::CategoriesPage::add);
        cx.run_until_parked();
        assert!(events.borrow().is_empty());
    }

    #[gpui_kit::test]
    fn confirm_delete_emits_delete(cx: &mut TestAppContext) {
        let (page, events, cx) = mount(cx);
        page.update_in(cx, |_, _, cx| {
            CategoriesPage::confirm_delete(category(4, "Gas"), cx);
        });
        cx.run_until_parked();
        assert_eq!(
            events.borrow().as_slice(),
            [PageEvent::Run(Command::DeleteCategory(category(4, "Gas")))]
        );
    }
}
