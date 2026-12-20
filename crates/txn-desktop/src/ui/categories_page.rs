//! Categories page: list, add, rename and delete categories, with each
//! category's budget for this month and a Budget… dialog. The protected
//! "Other" category is shown locked (it can still have a budget). Groups
//! are listed with their categories under them: a category's Group… dialog
//! moves it (a new name makes a group), and a group row has Budget…,
//! Rename and Delete.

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
use txn_core::budgets::{BudgetTarget, can_budget, current, group_current};
use txn_core::empty;
use txn_core::groups::{CategoryRow, GroupForm, category_rows, find_group};
use txn_core::messages::{
    BUDGET_BUTTON, BUDGET_COLUMN, DELETE_GROUP_BUTTON, GROUP_BUTTON, GROUP_HINT, GROUP_LABEL,
    budget_title, confirm_delete_category, confirm_delete_group, group_budget_title, group_title,
};
use txn_core::{Category, CategoryGroup, CategoryGroupId, CategoryId, OTHER_CATEGORY, Snapshot};

use crate::command::Command;
use crate::dates::today;
use crate::grid::Align;
use crate::ui::budget_dialog::{BudgetDialog, BudgetEvent};
use crate::ui::style::{empty_state, field, header_cell, panel, sheet_row, text_cell};
use crate::ui::{PageEvent, row_id};

/// Width of the Budget column.
const BUDGET_WIDTH: f32 = 110.;
/// Width of the actions column (Budget…, Group…, Rename, Delete).
const ACTIONS_WIDTH: f32 = 300.;

/// The Categories page view.
pub struct CategoriesPage {
    data: Rc<Snapshot>,
    new_name: Entity<InputState>,
    filter: Entity<InputState>,
    filter_text: String,
    renaming: Option<CategoryId>,
    /// The group being renamed inline (shares `rename_input`).
    renaming_group: Option<CategoryGroupId>,
    rename_input: Entity<InputState>,
    /// The open Budget dialog and the category or group it is for.
    budgeting: Option<(BudgetTarget, Entity<BudgetDialog>)>,
    /// The category whose Group… dialog is open.
    grouping: Option<Category>,
    group_input: Entity<InputState>,
    budget_subscription: Option<Subscription>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<PageEvent> for CategoriesPage {}

impl CategoriesPage {
    /// Creates the page.
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let new_name = cx.new(|cx| InputState::new(window, cx).placeholder("New category name"));
        let rename_input = cx.new(|cx| InputState::new(window, cx));
        let group_input = cx.new(|cx| InputState::new(window, cx).placeholder(GROUP_HINT));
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
            cx.subscribe_in(
                &group_input,
                window,
                |this, _, event: &InputEvent, window, cx| {
                    if matches!(event, InputEvent::PressEnter { .. }) {
                        this.save_group(window, cx);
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
            renaming_group: None,
            rename_input,
            budgeting: None,
            grouping: None,
            group_input,
            budget_subscription: None,
            _subscriptions: subscriptions,
        }
    }

    /// Shows freshly loaded data.
    pub fn set_data(&mut self, data: Rc<Snapshot>, _: &mut Window, cx: &mut Context<Self>) {
        self.data = data;
        if let Some((_, dialog)) = &self.budgeting {
            let data = Rc::clone(&self.data);
            dialog.update(cx, |dialog, cx| dialog.set_data(&data, cx));
        }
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
            // Saving closes the Budget dialog; removing an entry keeps it open
            // so the history shows the change.
            Command::RenameGroup { id, .. } if self.renaming_group == Some(*id) => {
                self.renaming_group = None;
            }
            Command::SetBudget { category, change }
                if change.amount.is_some()
                    && self.budgeting_is(BudgetTarget::Category(category.id)) =>
            {
                self.close_budget_dialog(window, cx);
            }
            Command::SetGroupBudget { group, change }
                if change.amount.is_some() && self.budgeting_is(BudgetTarget::Group(group.id)) =>
            {
                self.close_budget_dialog(window, cx);
            }
            Command::DeleteCategory(category)
                if self.budgeting_is(BudgetTarget::Category(category.id)) =>
            {
                self.close_budget_dialog(window, cx);
            }
            Command::DeleteGroup(group) if self.budgeting_is(BudgetTarget::Group(group.id)) => {
                self.close_budget_dialog(window, cx);
            }
            Command::SetCategoryGroup { category, .. }
                if self.grouping.as_ref().is_some_and(|c| c.id == category.id) =>
            {
                self.grouping = None;
                window.close_dialog(cx);
            }
            _ => return,
        }
        cx.notify();
    }

    /// Whether the open Budget dialog is for `target`.
    fn budgeting_is(&self, target: BudgetTarget) -> bool {
        self.budgeting.as_ref().is_some_and(|(t, _)| *t == target)
    }

    /// Labels of the rows the filter lets through (groups with their
    /// categories under them).
    #[cfg(test)]
    pub fn shown(&self) -> Vec<String> {
        category_rows(
            &self.data.categories,
            &self.data.category_groups,
            &self.filter_text,
        )
        .iter()
        .map(|row| row.label().trim_start_matches('\u{a0}').to_owned())
        .collect()
    }

    /// The category being renamed, if any.
    #[cfg(test)]
    pub fn renaming(&self) -> Option<CategoryId> {
        self.renaming
    }

    /// The category whose Budget dialog is open.
    #[cfg(test)]
    pub fn budgeting(&self) -> Option<CategoryId> {
        match self.budgeting.as_ref().map(|(target, _)| *target) {
            Some(BudgetTarget::Category(id)) => Some(id),
            _ => None,
        }
    }

    /// What the open Budget dialog is for.
    #[cfg(test)]
    pub fn budget_target(&self) -> Option<BudgetTarget> {
        self.budgeting.as_ref().map(|(target, _)| *target)
    }

    /// The category whose Group… dialog is open.
    #[cfg(test)]
    pub fn grouping(&self) -> Option<CategoryId> {
        self.grouping.as_ref().map(|c| c.id)
    }

    /// The group being renamed, if any.
    #[cfg(test)]
    pub fn renaming_group(&self) -> Option<CategoryGroupId> {
        self.renaming_group
    }

    /// The open Budget dialog.
    #[cfg(test)]
    pub fn budget_dialog(&self) -> Option<Entity<BudgetDialog>> {
        self.budgeting.as_ref().map(|(_, dialog)| dialog.clone())
    }

    /// The Budget column text of the listed category (blank when none).
    pub fn budget_text(&self, category: &Category) -> String {
        current(&self.data.budgets, category.id, today())
            .map(|amount| amount.to_string())
            .unwrap_or_default()
    }

    /// Opens the Budget dialog of a category ("Start" can't have one).
    pub fn open_budget(&mut self, id: CategoryId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(category) = self
            .data
            .categories
            .iter()
            .find(|c| c.id == id && can_budget(c))
            .cloned()
        else {
            return;
        };
        let title = budget_title(&category.name);
        self.open_budget_dialog(
            BudgetTarget::Category(id),
            title,
            move |change| Command::SetBudget {
                category: category.clone(),
                change,
            },
            window,
            cx,
        );
    }

    /// Opens the Budget dialog of a group.
    pub fn open_group_budget(
        &mut self,
        id: CategoryGroupId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(group) = find_group(&self.data.category_groups, id).cloned() else {
            return;
        };
        let title = group_budget_title(&group.name);
        self.open_budget_dialog(
            BudgetTarget::Group(id),
            title,
            move |change| Command::SetGroupBudget {
                group: group.clone(),
                change,
            },
            window,
            cx,
        );
    }

    /// Opens a Budget dialog whose Save and Remove become `command(change)`.
    fn open_budget_dialog(
        &mut self,
        target: BudgetTarget,
        title: String,
        command: impl Fn(txn_core::api::BudgetChange) -> Command + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let data = Rc::clone(&self.data);
        let dialog = cx.new(|cx| BudgetDialog::new(target, &data, window, cx));
        self.budget_subscription =
            Some(cx.subscribe(&dialog, move |_, _, event: &BudgetEvent, cx| {
                let change = match event {
                    BudgetEvent::Submit(change) | BudgetEvent::Remove(change) => *change,
                };
                cx.emit(PageEvent::Run(command(change)));
            }));
        self.budgeting = Some((target, dialog.clone()));
        let page = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog_box, _, _| {
            let page = page.clone();
            dialog_box
                .title(title.clone())
                .w(px(440.))
                .child(dialog.clone())
                .on_close(move |_, _, cx| {
                    let _ = page.update(cx, |page, _| page.forget_budget_dialog());
                })
        });
        cx.notify();
    }

    /// Opens the Group… dialog of a category (the built-ins too), prefilled
    /// with its group's name.
    pub fn open_group(&mut self, id: CategoryId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(category) = self.data.categories.iter().find(|c| c.id == id).cloned() else {
            return;
        };
        let form = GroupForm::new(id, &self.data.category_groups);
        self.group_input.update(cx, |input, cx| {
            input.set_value(form.name, window, cx);
            input.focus(window, cx);
        });
        let title = group_title(&category.name);
        self.grouping = Some(category);
        let input = self.group_input.clone();
        let page = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog_box, _, cx| {
            let save_page = page.clone();
            let close_page = page.clone();
            dialog_box
                .title(title.clone())
                .w(px(400.))
                .child(
                    v_flex()
                        .gap_2()
                        .p_2()
                        .child(field(GROUP_LABEL, Input::new(&input)))
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(GROUP_HINT),
                        )
                        .child(h_flex().justify_end().child(
                            Button::new("save-group").label("Save").primary().on_click(
                                move |_, window, cx| {
                                    let _ = save_page
                                        .update(cx, |page, cx| page.save_group(window, cx));
                                },
                            ),
                        )),
                )
                .on_close(move |_, _, cx| {
                    let _ = close_page.update(cx, |page, _| page.grouping = None);
                })
        });
        cx.notify();
    }

    /// Asks the app to move the category of the open Group… dialog into the
    /// typed group (blank = no group).
    pub fn save_group(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let Some(category) = self.grouping.clone() else {
            return;
        };
        let form = GroupForm {
            category: category.id,
            name: self.group_input.read(cx).value().to_string(),
        };
        cx.emit(PageEvent::Run(Command::SetCategoryGroup {
            category,
            change: form.to_change(),
        }));
    }

    /// Switches a group row to an inline rename box.
    pub fn start_group_rename(
        &mut self,
        id: CategoryGroupId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(group) = find_group(&self.data.category_groups, id) else {
            return;
        };
        let name = group.name.clone();
        self.renaming = None;
        self.renaming_group = Some(id);
        self.rename_input.update(cx, |input, cx| {
            input.set_value(name, window, cx);
            input.focus(window, cx);
        });
        cx.notify();
    }

    /// Asks for confirmation before deleting a group.
    pub fn request_group_delete(
        &mut self,
        id: CategoryGroupId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(group) = find_group(&self.data.category_groups, id).cloned() else {
            return;
        };
        let has_budget = self.data.group_budgets.iter().any(|b| b.group == id);
        let prompt = confirm_delete_group(&group, has_budget);
        let page = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let page = page.clone();
            let group = group.clone();
            alert
                .title(DELETE_GROUP_BUTTON)
                .description(prompt.clone())
                .show_cancel(true)
                .ok_text("Delete")
                .on_ok(move |_, _, cx| {
                    let group = group.clone();
                    page.update(cx, |_, cx| {
                        cx.emit(PageEvent::Run(Command::DeleteGroup(group)));
                    })
                    .is_ok()
                })
        });
    }

    fn forget_budget_dialog(&mut self) {
        self.budgeting = None;
        self.budget_subscription = None;
    }

    fn close_budget_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.forget_budget_dialog();
        window.close_dialog(cx);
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
        self.renaming_group = None;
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
        self.renaming_group = None;
        cx.notify();
    }

    /// Asks the app to rename the category (or group) being edited.
    pub fn save_rename(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(group) = self
            .renaming_group
            .and_then(|id| find_group(&self.data.category_groups, id))
        {
            let command = Command::RenameGroup {
                id: group.id,
                old_name: group.name.clone(),
                name: self.rename_input.read(cx).value().trim().to_owned(),
            };
            cx.emit(PageEvent::Run(command));
            return;
        }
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

    /// The inline rename box and its Save / Cancel buttons.
    fn render_rename(&self, row: Div, cx: &mut Context<Self>) -> Div {
        row.child(
            div()
                .flex_1()
                .px_1()
                .child(Input::new(&self.rename_input).small()),
        )
        .child(
            h_flex()
                .w(px(ACTIONS_WIDTH))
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
        )
    }

    /// A group row: its name with the number of categories, the group's
    /// budget this month, and Budget…, Rename and Delete.
    fn render_group_row(
        &self,
        row: &CategoryRow<'_>,
        group: &CategoryGroup,
        cx: &mut Context<Self>,
    ) -> Div {
        let id = group.id;
        let sheet = sheet_row(cx);
        if self.renaming_group == Some(id) {
            return self.render_rename(sheet, cx);
        }
        let budget = group_current(&self.data.group_budgets, id, today())
            .map(|amount| amount.to_string())
            .unwrap_or_default();
        sheet
            .font_weight(gpui_kit::FontWeight::BOLD)
            .child(text_cell(row.label(), None, Align::Left))
            .child(text_cell(String::new(), Some(110.), Align::Right))
            .child(text_cell(budget, Some(BUDGET_WIDTH), Align::Right))
            .child(
                h_flex()
                    .w(px(ACTIONS_WIDTH))
                    .gap_1()
                    .px_1()
                    .child(
                        Button::new(row_id("budget-group", id))
                            .label(BUDGET_BUTTON)
                            .xsmall()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_group_budget(id, window, cx);
                            })),
                    )
                    .child(
                        Button::new(row_id("rename-group", id))
                            .label("Rename")
                            .xsmall()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.start_group_rename(id, window, cx);
                            })),
                    )
                    .child(
                        Button::new(row_id("delete-group", id))
                            .label("Delete")
                            .xsmall()
                            .danger()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.request_group_delete(id, window, cx);
                            })),
                    ),
            )
    }

    fn render_row(&self, label: String, category: &Category, cx: &mut Context<Self>) -> Div {
        let id = category.id;
        let usage = self.data.category_usage(id).transactions;
        let row = sheet_row(cx);
        if self.renaming == Some(id) {
            return self.render_rename(row, cx);
        }
        let budget_button = can_budget(category).then(|| {
            Button::new(row_id("budget-category", id))
                .label(BUDGET_BUTTON)
                .xsmall()
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_budget(id, window, cx);
                }))
        });
        let group_button = Button::new(row_id("group-category", id))
            .label(GROUP_BUTTON)
            .xsmall()
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_group(id, window, cx);
            }));
        let actions = if category.is_protected {
            h_flex()
                .w(px(ACTIONS_WIDTH))
                .gap_1()
                .px_1()
                .items_center()
                .children(budget_button)
                .child(group_button)
                .child(
                    div()
                        .px_1()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child("🔒 Locked"),
                )
        } else {
            h_flex()
                .w(px(ACTIONS_WIDTH))
                .gap_1()
                .px_1()
                .children(budget_button)
                .child(group_button)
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
        row.child(text_cell(label, None, Align::Left))
            .child(text_cell(usage.to_string(), Some(110.), Align::Right))
            .child(text_cell(
                self.budget_text(category),
                Some(BUDGET_WIDTH),
                Align::Right,
            ))
            .child(actions)
    }
}

impl Render for CategoriesPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let can_add = !self.new_name.read(cx).value().trim().is_empty();
        let header = sheet_row(cx)
            .child(header_cell("Category", None, Align::Left, cx))
            .child(header_cell("Transactions", Some(110.), Align::Right, cx))
            .child(header_cell(
                BUDGET_COLUMN,
                Some(BUDGET_WIDTH),
                Align::Right,
                cx,
            ))
            .child(header_cell("", Some(ACTIONS_WIDTH), Align::Left, cx));
        let categories = Rc::clone(&self.data);
        let rows: Vec<Div> = category_rows(
            &categories.categories,
            &categories.category_groups,
            &self.filter_text,
        )
        .iter()
        .map(|row| match row {
            CategoryRow::Group(group) => self.render_group_row(row, group, cx),
            CategoryRow::Category { category, .. } => self.render_row(row.label(), category, cx),
        })
        .collect();
        let body = if rows.is_empty() {
            v_flex().child(empty_state(empty::categories(), "empty-categories", cx))
        } else {
            v_flex().children(rows)
        };
        v_flex().size_full().p_3().items_start().child(
            panel("Categories", cx)
                .w(px(720.))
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
                .children(
                    empty::own_categories(&categories)
                        .map(|state| empty_state(state, "empty-own-categories", cx)),
                )
                .child(
                    div()
                        .p_2()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(format!(
                            "Deleting a category moves its transactions to \"{OTHER_CATEGORY}\"."
                        )),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use gpui_kit::{TestAppContext, VisualTestContext, WindowOptions};
    use txn_core::Month;
    use txn_core::api::BudgetChange;

    use super::*;
    use crate::fixtures::{budget, category};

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

    /// The page in a window (dialogs need one), with budgets for Gas and Other.
    fn mount_with_budgets(
        cx: &mut TestAppContext,
    ) -> (
        Entity<CategoriesPage>,
        Rc<RefCell<Vec<PageEvent>>>,
        &mut VisualTestContext,
    ) {
        cx.update(gpui_kit::init);
        let (window, page) = cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| CategoriesPage::new(window, cx))
            })
            .unwrap()
        });
        let cx = VisualTestContext::from_window(window, cx).into_mut();
        let first = Month::containing(today()).first_day();
        let data = Rc::new(Snapshot {
            categories: vec![
                category(4, "Gas"),
                category(1, "Other"),
                category(2, "Start"),
            ],
            budgets: vec![budget(1, &category(4, "Gas"), first, 25_000)],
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
    fn budget_column_shows_this_months_budget_or_blank(cx: &mut TestAppContext) {
        let (page, _, cx) = mount_with_budgets(cx);
        let texts = page.read_with(cx, |page, _| {
            [category(4, "Gas"), category(1, "Other")].map(|c| page.budget_text(&c))
        });
        assert_eq!(texts, ["$250.00".to_owned(), String::new()]);
    }

    #[gpui_kit::test]
    fn budget_opens_a_dialog_for_the_category(cx: &mut TestAppContext) {
        let (page, _, cx) = mount_with_budgets(cx);
        page.update_in(cx, |page, window, cx| {
            page.open_budget(CategoryId(4), window, cx);
        });
        assert_eq!(
            (
                page.read_with(cx, |page, _| page.budgeting()),
                cx.update(gpui_kit::component::WindowExt::has_active_dialog),
            ),
            (Some(CategoryId(4)), true)
        );
    }

    #[gpui_kit::test]
    fn start_has_no_budget_dialog(cx: &mut TestAppContext) {
        let (page, _, cx) = mount_with_budgets(cx);
        page.update_in(cx, |page, window, cx| {
            page.open_budget(CategoryId(2), window, cx);
        });
        assert_eq!(page.read_with(cx, |page, _| page.budgeting()), None);
    }

    #[gpui_kit::test]
    fn other_can_have_a_budget(cx: &mut TestAppContext) {
        let (page, _, cx) = mount_with_budgets(cx);
        page.update_in(cx, |page, window, cx| {
            page.open_budget(CategoryId(1), window, cx);
        });
        assert_eq!(
            page.read_with(cx, |page, _| page.budgeting()),
            Some(CategoryId(1))
        );
    }

    mod groups {
        use super::*;
        use txn_core::api::CategoryGroupChange;
        use txn_core::{CategoryGroup, CategoryGroupId};

        fn food() -> CategoryGroup {
            CategoryGroup {
                id: CategoryGroupId(8),
                name: "Car".into(),
                categories: vec![CategoryId(4)],
            }
        }

        fn mount_grouped(
            cx: &mut TestAppContext,
        ) -> (
            Entity<CategoriesPage>,
            Rc<RefCell<Vec<PageEvent>>>,
            &mut VisualTestContext,
        ) {
            let (page, events, cx) = mount_with_budgets(cx);
            let data = Rc::new(Snapshot {
                categories: vec![category(4, "Gas"), category(1, "Other")],
                category_groups: vec![food()],
                ..Snapshot::default()
            });
            page.update_in(cx, |page, window, cx| page.set_data(data, window, cx));
            (page, events, cx)
        }

        #[gpui_kit::test]
        fn lists_the_group_over_its_category(cx: &mut TestAppContext) {
            let (page, _, cx) = mount_grouped(cx);
            assert_eq!(
                page.read_with(cx, |page, _| page.shown()),
                ["Car (1 category)", "Gas", "Other"]
            );
        }

        #[gpui_kit::test]
        fn the_group_dialog_moves_the_category_into_the_typed_group(cx: &mut TestAppContext) {
            let (page, events, cx) = mount_grouped(cx);
            page.update_in(cx, |page, window, cx| {
                page.open_group(CategoryId(1), window, cx);
                page.group_input
                    .update(cx, |input, cx| input.replace_all("Misc", window, cx));
                page.save_group(window, cx);
            });
            cx.run_until_parked();
            assert_eq!(
                events.borrow().as_slice(),
                [PageEvent::Run(Command::SetCategoryGroup {
                    category: category(1, "Other"),
                    change: CategoryGroupChange {
                        group: Some("Misc".into())
                    },
                })]
            );
        }

        #[gpui_kit::test]
        fn the_group_dialog_closes_after_saving(cx: &mut TestAppContext) {
            let (page, _, cx) = mount_grouped(cx);
            page.update_in(cx, |page, window, cx| {
                page.open_group(CategoryId(4), window, cx);
                page.command_succeeded(
                    &Command::SetCategoryGroup {
                        category: category(4, "Gas"),
                        change: CategoryGroupChange { group: None },
                    },
                    window,
                    cx,
                );
            });
            assert_eq!(page.read_with(cx, |page, _| page.grouping()), None);
        }

        #[gpui_kit::test]
        fn renaming_a_group_emits_rename_group(cx: &mut TestAppContext) {
            let (page, events, cx) = mount_grouped(cx);
            page.update_in(cx, |page, window, cx| {
                page.start_group_rename(CategoryGroupId(8), window, cx);
                page.rename_input
                    .update(cx, |input, cx| input.replace_all("Auto", window, cx));
                page.save_rename(window, cx);
            });
            cx.run_until_parked();
            assert_eq!(
                (
                    page.read_with(cx, |page, _| page.renaming_group()),
                    events.borrow().as_slice()
                ),
                (
                    Some(CategoryGroupId(8)),
                    [PageEvent::Run(Command::RenameGroup {
                        id: CategoryGroupId(8),
                        old_name: "Car".into(),
                        name: "Auto".into(),
                    })]
                    .as_slice()
                )
            );
        }

        #[gpui_kit::test]
        fn the_group_budget_dialog_targets_the_group(cx: &mut TestAppContext) {
            let (page, _, cx) = mount_grouped(cx);
            page.update_in(cx, |page, window, cx| {
                page.open_group_budget(CategoryGroupId(8), window, cx);
            });
            assert_eq!(
                page.read_with(cx, |page, _| page.budget_target()),
                Some(BudgetTarget::Group(CategoryGroupId(8)))
            );
        }
    }

    #[gpui_kit::test]
    fn saving_the_dialog_emits_set_budget(cx: &mut TestAppContext) {
        let (page, events, cx) = mount_with_budgets(cx);
        page.update_in(cx, |page, window, cx| {
            page.open_budget(CategoryId(4), window, cx);
        });
        let dialog = page.read_with(cx, |page, _| page.budget_dialog().unwrap());
        dialog.update_in(cx, |dialog, window, cx| {
            dialog.set_amount("300", window, cx);
            dialog.submit(window, cx);
        });
        cx.run_until_parked();
        assert_eq!(
            events.borrow().as_slice(),
            [PageEvent::Run(Command::SetBudget {
                category: category(4, "Gas"),
                change: BudgetChange {
                    from_month: Month::containing(today()).first_day(),
                    amount: Some(txn_core::Money::from_cents(30_000)),
                },
            })]
        );
    }

    #[gpui_kit::test]
    fn a_saved_budget_closes_the_dialog(cx: &mut TestAppContext) {
        let (page, _, cx) = mount_with_budgets(cx);
        page.update_in(cx, |page, window, cx| {
            page.open_budget(CategoryId(4), window, cx);
            page.command_succeeded(
                &Command::SetBudget {
                    category: category(4, "Gas"),
                    change: BudgetChange {
                        from_month: today(),
                        amount: Some(txn_core::Money::ZERO),
                    },
                },
                window,
                cx,
            );
        });
        assert_eq!(page.read_with(cx, |page, _| page.budgeting()), None);
    }

    #[gpui_kit::test]
    fn a_removed_entry_keeps_the_dialog_open(cx: &mut TestAppContext) {
        let (page, _, cx) = mount_with_budgets(cx);
        page.update_in(cx, |page, window, cx| {
            page.open_budget(CategoryId(4), window, cx);
            page.command_succeeded(
                &Command::SetBudget {
                    category: category(4, "Gas"),
                    change: BudgetChange {
                        from_month: today(),
                        amount: None,
                    },
                },
                window,
                cx,
            );
        });
        assert_eq!(
            page.read_with(cx, |page, _| page.budgeting()),
            Some(CategoryId(4))
        );
    }
}
