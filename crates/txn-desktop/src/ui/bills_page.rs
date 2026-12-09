//! Bills page: a table of recurring payment templates and a New/Edit form.

use std::rc::Rc;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::{
    App, AppContext as _, Context, Div, Entity, EventEmitter, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _, Subscription, Window,
    div, px,
};
use txn_core::messages::confirm_delete_bill;
use txn_core::{Bill, BillColumn, BillForm, BillId, BillView, Snapshot};

use crate::command::Command;
use crate::grid::Align;
use crate::ui::name_input::{AccountInput, CategoryInput};
use crate::ui::style::{
    empty_note, field, header_cell, money_cell, panel, save_hint, sheet_row, sort_header, text_cell,
};
use crate::ui::{PageEvent, row_id};

/// The Bills page view.
pub struct BillsPage {
    data: Rc<Snapshot>,
    form: BillForm,
    editing: Option<BillId>,
    view: BillView,
    memo: Entity<InputState>,
    amount: Entity<InputState>,
    category: CategoryInput,
    from: AccountInput,
    to: AccountInput,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<PageEvent> for BillsPage {}

impl BillsPage {
    /// Creates the page with an empty "New Bill" form.
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let memo = cx.new(|cx| InputState::new(window, cx).placeholder("Memo"));
        let amount = cx.new(|cx| InputState::new(window, cx).placeholder("0.00"));
        let category = CategoryInput::new("Other", window, cx);
        let from = AccountInput::new("From account (optional)", window, cx);
        let to = AccountInput::new("To account (optional)", window, cx);
        let text_field = |set: fn(&mut BillForm, String)| {
            move |this: &mut Self,
                  input: &Entity<InputState>,
                  event: &InputEvent,
                  _: &mut Window,
                  cx: &mut Context<Self>| {
                if matches!(event, InputEvent::Change) {
                    set(&mut this.form, input.read(cx).value().to_string());
                    cx.notify();
                }
            }
        };
        let subscriptions = vec![
            cx.subscribe_in(&memo, window, text_field(|f, v| f.memo = v)),
            cx.subscribe_in(&amount, window, Self::on_amount_event),
            cx.subscribe_in(&from.input, window, text_field(|f, v| f.from_account = v)),
            cx.subscribe_in(&to.input, window, text_field(|f, v| f.to_account = v)),
            cx.subscribe_in(&category.input, window, text_field(|f, v| f.category = v)),
        ];
        Self {
            data: Rc::default(),
            form: BillForm::default(),
            editing: None,
            view: BillView::default(),
            memo,
            amount,
            category,
            from,
            to,
            _subscriptions: subscriptions,
        }
    }

    /// Shows freshly loaded data.
    ///
    /// The form's inputs are left alone: they already show the form, and
    /// rewriting them would move the caret and clear undo history while the
    /// user is typing (a sync can arrive at any moment). If the bill being
    /// edited was deleted elsewhere, the typed form stays as a new bill.
    pub fn set_data(&mut self, data: Rc<Snapshot>, _: &mut Window, cx: &mut Context<Self>) {
        self.category.set_items(&data.categories, cx);
        self.from.set_items(&data.accounts, cx);
        self.to.set_items(&data.accounts, cx);
        if let Some(id) = self.editing
            && !data.bills.iter().any(|b| b.id == id)
        {
            self.editing = None;
        }
        self.data = data;
        cx.notify();
    }

    /// Resets the form after a bill was saved, or after the edited bill was deleted.
    pub fn command_succeeded(
        &mut self,
        command: &Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let reset = match command {
            Command::CreateBill(_) | Command::UpdateBill(..) => true,
            Command::DeleteBill(bill) => self.editing == Some(bill.id),
            _ => false,
        };
        if reset {
            self.new_bill(window, cx);
        }
    }

    /// Sorts by `column`, or reverses the order when it already is.
    pub fn toggle_sort(&mut self, column: BillColumn, cx: &mut Context<Self>) {
        self.view.toggle_sort(column);
        cx.notify();
    }

    /// Memos of the bills in display order.
    #[cfg(test)]
    pub fn memos(&self) -> Vec<String> {
        self.view
            .apply(&self.data.bills)
            .iter()
            .map(|b| b.memo.clone())
            .collect()
    }

    /// The bill being edited, if any.
    #[cfg(test)]
    pub fn editing(&self) -> Option<BillId> {
        self.editing
    }

    /// Loads a bill into the form for editing.
    pub fn edit(&mut self, id: BillId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(bill) = self.data.bills.iter().find(|b| b.id == id) else {
            return;
        };
        self.form = BillForm::from_bill(bill);
        self.editing = Some(id);
        self.sync_inputs(window, cx);
    }

    /// Empties the form for a new bill.
    pub fn new_bill(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.form = BillForm::default();
        self.editing = None;
        self.sync_inputs(window, cx);
    }

    /// Validates the form and asks the app to create or update the bill.
    pub fn save(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.form.round_amount();
        match self.form.to_draft() {
            Ok(draft) => cx.emit(PageEvent::Run(match self.editing {
                Some(id) => Command::UpdateBill(id, draft),
                None => Command::CreateBill(draft),
            })),
            Err(error) => cx.emit(PageEvent::Error(error.to_string())),
        }
    }

    /// Asks for confirmation before deleting a bill.
    pub fn request_delete(&mut self, id: BillId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(bill) = self.data.bills.iter().find(|b| b.id == id) else {
            return;
        };
        let bill = bill.clone();
        let description = confirm_delete_bill(&bill);
        let page = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let page = page.clone();
            let bill = bill.clone();
            alert
                .title("Delete bill")
                .description(description.clone())
                .show_cancel(true)
                .ok_text("Delete")
                .on_ok(move |_, _, cx| {
                    let bill = bill.clone();
                    page.update(cx, |_, cx| Self::confirm_delete(bill, cx))
                        .is_ok()
                })
        });
    }

    /// Asks the app to delete the bill (after the user confirmed).
    pub fn confirm_delete(bill: Bill, cx: &mut Context<Self>) {
        cx.emit(PageEvent::Run(Command::DeleteBill(bill)));
    }

    fn on_amount_event(
        &mut self,
        input: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Change => {
                self.form.amount = input.read(cx).value().to_string();
                cx.notify();
            }
            InputEvent::Blur => {
                self.form.round_amount();
                if input.read(cx).value() != self.form.amount.as_str() {
                    let text = self.form.amount.clone();
                    input.update(cx, |input, cx| input.set_value(text, window, cx));
                }
            }
            InputEvent::PressEnter { .. } | InputEvent::Focus => {}
        }
    }

    fn sync_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let memo = self.form.memo.clone();
        let amount = self.form.amount.clone();
        self.memo
            .update(cx, |input, cx| input.set_value(memo, window, cx));
        self.amount
            .update(cx, |input, cx| input.set_value(amount, window, cx));
        self.from.set_text(&self.form.from_account, window, cx);
        self.to.set_text(&self.form.to_account, window, cx);
        self.category.set_text(&self.form.category, window, cx);
        cx.notify();
    }

    fn render_table(&self, cx: &mut Context<Self>) -> Div {
        let widths = [None, Some(100.), Some(130.), Some(160.), Some(160.)];
        let mut header = sheet_row(cx);
        for (column, width) in BillColumn::ALL.into_iter().zip(widths) {
            let arrow = (self.view.sort == column).then(|| self.view.direction.indicator());
            let align = if column == BillColumn::Amount {
                Align::Right
            } else {
                Align::Left
            };
            header = header.child(
                sort_header(
                    row_id("sort-bills", column.label()),
                    column.label(),
                    arrow,
                    width,
                    align,
                    cx,
                )
                .on_click(cx.listener(move |this, _, _, cx| this.toggle_sort(column, cx))),
            );
        }
        let header = header.child(header_cell("", Some(130.), Align::Left, cx));
        let name = |account: Option<&txn_core::Account>| {
            account.map(|a| a.name.clone()).unwrap_or_default()
        };
        let rows: Vec<Div> = self
            .view
            .apply(&self.data.bills)
            .into_iter()
            .map(|bill| {
                let id = bill.id;
                let selected = self.editing == Some(id);
                sheet_row(cx)
                    .when_selected(selected, cx)
                    .child(text_cell(bill.memo.clone(), None, Align::Left))
                    .child(money_cell(bill.amount, Some(100.), false, cx))
                    .child(text_cell(
                        bill.category.name.clone(),
                        Some(130.),
                        Align::Left,
                    ))
                    .child(text_cell(name(bill.from.as_ref()), Some(160.), Align::Left))
                    .child(text_cell(name(bill.to.as_ref()), Some(160.), Align::Left))
                    .child(
                        h_flex()
                            .w(px(130.))
                            .gap_1()
                            .px_1()
                            .child(
                                Button::new(row_id("edit-bill", id))
                                    .label("Edit")
                                    .xsmall()
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.edit(id, window, cx);
                                    })),
                            )
                            .child(
                                Button::new(row_id("delete-bill", id))
                                    .label("Delete")
                                    .xsmall()
                                    .danger()
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.request_delete(id, window, cx);
                                    })),
                            ),
                    )
            })
            .collect();
        let body = if rows.is_empty() {
            v_flex().child(empty_note("No bills yet", cx))
        } else {
            v_flex().children(rows)
        };
        panel("Bills", cx).flex_1().h_full().child(header).child(
            div()
                .id("bills-rows")
                .flex_1()
                .min_h_0()
                .child(body)
                .overflow_y_scrollbar(),
        )
    }

    fn render_form(&self, cx: &mut Context<Self>) -> Div {
        let title = if self.editing.is_some() {
            "Edit Bill"
        } else {
            "New Bill"
        };
        let hint = self.form.save_hint();
        panel(title, cx).w(px(320.)).child(
            v_flex()
                .gap_2()
                .p_2()
                .child(field("Memo", Input::new(&self.memo)))
                .child(field("Amount", Input::new(&self.amount)))
                .child(field("Category", self.category.element()))
                .child(field("From", self.from.element()))
                .child(field("To", self.to.element()))
                .child(
                    h_flex()
                        .gap_2()
                        .child(
                            Button::new("save-bill")
                                .primary()
                                .label("Save")
                                .disabled(hint.is_some())
                                .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
                        )
                        .child(
                            Button::new("new-bill")
                                .label(if self.editing.is_some() {
                                    "Cancel"
                                } else {
                                    "Clear"
                                })
                                .on_click(
                                    cx.listener(|this, _, window, cx| this.new_bill(window, cx)),
                                ),
                        ),
                )
                .children(save_hint(hint, cx)),
        )
    }
}

/// Highlights the row being edited.
trait SelectedRow {
    fn when_selected(self, selected: bool, cx: &App) -> Self;
}

impl SelectedRow for Div {
    fn when_selected(self, selected: bool, cx: &App) -> Self {
        if selected {
            self.bg(cx.theme().table_active)
        } else {
            self
        }
    }
}

impl Render for BillsPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        h_flex()
            .size_full()
            .items_start()
            .gap_3()
            .p_3()
            .child(self.render_table(cx))
            .child(self.render_form(cx))
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use gpui_kit::{TestAppContext, VisualTestContext};
    use txn_core::Money;

    use super::*;
    use crate::fixtures::{category, spotify_bill};

    fn data() -> Rc<Snapshot> {
        Rc::new(Snapshot {
            categories: vec![category(1, "Other"), category(5, "Subscription")],
            bills: vec![spotify_bill()],
            ..Snapshot::default()
        })
    }

    fn mount(
        cx: &mut TestAppContext,
    ) -> (
        Entity<BillsPage>,
        Rc<RefCell<Vec<PageEvent>>>,
        &mut VisualTestContext,
    ) {
        cx.update(gpui_kit::init);
        let (page, cx) = cx.add_window_view(BillsPage::new);
        page.update_in(cx, |page, window, cx| page.set_data(data(), window, cx));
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
    fn edit_loads_the_bill_into_the_inputs(cx: &mut TestAppContext) {
        let (page, _, cx) = mount(cx);
        page.update_in(cx, |page, window, cx| page.edit(BillId(7), window, cx));
        let amount = page.read_with(cx, |page, cx| page.amount.read(cx).value().to_string());
        assert_eq!(amount, "21.99");
    }

    #[gpui_kit::test]
    fn save_while_editing_emits_update(cx: &mut TestAppContext) {
        let (page, events, cx) = mount(cx);
        page.update_in(cx, |page, window, cx| {
            page.edit(BillId(7), window, cx);
            page.save(window, cx);
        });
        cx.run_until_parked();
        assert!(matches!(
            events.borrow().as_slice(),
            [PageEvent::Run(Command::UpdateBill(BillId(7), draft))] if draft.amount == Money::from_cents(2199)
        ));
    }

    #[gpui_kit::test]
    fn save_without_editing_emits_create(cx: &mut TestAppContext) {
        let (page, events, cx) = mount(cx);
        page.update_in(cx, |page, window, cx| {
            page.form.memo = "Rent".into();
            page.form.amount = "1500".into();
            page.save(window, cx);
        });
        cx.run_until_parked();
        assert!(matches!(
            events.borrow().as_slice(),
            [PageEvent::Run(Command::CreateBill(draft))] if draft.category_name() == "Other"
        ));
    }

    #[gpui_kit::test]
    fn edit_loads_the_category_into_its_input(cx: &mut TestAppContext) {
        let (page, _, cx) = mount(cx);
        page.update_in(cx, |page, window, cx| page.edit(BillId(7), window, cx));
        let category = page.read_with(cx, |page, cx| {
            page.category.input.read(cx).value().to_string()
        });
        assert_eq!(category, "Subscription");
    }

    #[gpui_kit::test]
    fn typing_a_category_sets_the_form(cx: &mut TestAppContext) {
        let (page, _, cx) = mount(cx);
        let input = page.read_with(cx, |page, _| page.category.input.clone());
        input.update_in(cx, |input, window, cx| {
            input.replace_all("Brand New", window, cx);
        });
        cx.run_until_parked();
        assert_eq!(
            page.read_with(cx, |page, _| page.form.category.clone()),
            "Brand New"
        );
    }

    #[gpui_kit::test]
    fn save_keeps_a_typed_new_category(cx: &mut TestAppContext) {
        let (page, events, cx) = mount(cx);
        page.update_in(cx, |page, window, cx| {
            page.form.memo = "Rent".into();
            page.form.amount = "1500".into();
            page.form.category = "Housing".into();
            page.save(window, cx);
        });
        cx.run_until_parked();
        assert!(matches!(
            events.borrow().as_slice(),
            [PageEvent::Run(Command::CreateBill(draft))] if draft.category == "Housing"
        ));
    }

    #[gpui_kit::test]
    fn successful_update_resets_to_new_bill(cx: &mut TestAppContext) {
        let (page, _, cx) = mount(cx);
        page.update_in(cx, |page, window, cx| {
            page.edit(BillId(7), window, cx);
            page.save(window, cx);
        });
        let command = Command::UpdateBill(
            BillId(7),
            page.read_with(cx, |page, _| page.form.to_draft().unwrap()),
        );
        page.update_in(cx, |page, window, cx| {
            page.command_succeeded(&command, window, cx);
        });
        assert_eq!(page.read_with(cx, |page, _| page.editing()), None);
    }

    #[gpui_kit::test]
    fn confirm_delete_emits_delete_with_the_bill(cx: &mut TestAppContext) {
        let (page, events, cx) = mount(cx);
        page.update_in(cx, |_, _, cx| {
            BillsPage::confirm_delete(spotify_bill(), cx);
        });
        cx.run_until_parked();
        assert_eq!(
            events.borrow().as_slice(),
            [PageEvent::Run(Command::DeleteBill(spotify_bill()))]
        );
    }

    mod sorting {
        use super::*;

        fn with_amazon(page: &Entity<BillsPage>, cx: &mut VisualTestContext) {
            page.update_in(cx, |page, window, cx| {
                let mut amazon = spotify_bill();
                amazon.id = BillId(8);
                amazon.memo = "amazon".into();
                amazon.amount = Money::from_cents(99_999);
                let mut data = (*data()).clone();
                data.bills.push(amazon);
                page.set_data(Rc::new(data), window, cx);
            });
        }

        #[gpui_kit::test]
        fn bills_start_sorted_by_memo(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx);
            with_amazon(&page, cx);
            assert_eq!(
                page.read_with(cx, |page, _| page.memos()),
                ["amazon", "Spotify"]
            );
        }

        #[gpui_kit::test]
        fn clicking_memo_again_reverses(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx);
            with_amazon(&page, cx);
            page.update_in(cx, |page, _, cx| page.toggle_sort(BillColumn::Memo, cx));
            assert_eq!(
                page.read_with(cx, |page, _| page.memos()),
                ["Spotify", "amazon"]
            );
        }

        #[gpui_kit::test]
        fn clicking_amount_sorts_by_amount(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx);
            with_amazon(&page, cx);
            page.update_in(cx, |page, _, cx| page.toggle_sort(BillColumn::Amount, cx));
            assert_eq!(
                page.read_with(cx, |page, _| page.memos()),
                ["Spotify", "amazon"]
            );
        }
    }

    /// A sync pushes fresh data while the user is half way through a bill.
    mod sync_mid_edit {
        use gpui_kit::Focusable as _;

        use super::*;

        fn draw(cx: &mut VisualTestContext) {
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            });
            cx.run_until_parked();
        }

        /// Focuses `input` and types `text` at the caret.
        fn type_into(cx: &mut VisualTestContext, input: &Entity<InputState>, text: &str) {
            cx.update(|window, _| window.activate_window());
            draw(cx);
            cx.update(|window, cx| input.focus_handle(cx).focus(window, cx));
            draw(cx);
            cx.simulate_input(text);
            draw(cx);
        }

        fn memo_input(page: &Entity<BillsPage>, cx: &mut VisualTestContext) -> Entity<InputState> {
            page.read_with(cx, |page, _| page.memo.clone())
        }

        fn memo_text(page: &Entity<BillsPage>, cx: &mut VisualTestContext) -> String {
            let input = memo_input(page, cx);
            input.read_with(cx, |input, _| input.value().to_string())
        }

        /// Fresh data with a bill another interface added.
        fn sync(page: &Entity<BillsPage>, cx: &mut VisualTestContext) {
            page.update_in(cx, |page, window, cx| {
                let mut fresh = (*data()).clone();
                let mut water = spotify_bill();
                water.id = BillId(9);
                water.memo = "Water".into();
                fresh.bills.push(water);
                page.set_data(Rc::new(fresh), window, cx);
            });
            draw(cx);
        }

        #[gpui_kit::test]
        fn keeps_the_typed_memo(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx);
            let input = memo_input(&page, cx);
            type_into(cx, &input, "Rent");
            sync(&page, cx);
            assert_eq!(memo_text(&page, cx), "Rent");
        }

        #[gpui_kit::test]
        fn keeps_the_caret_where_the_user_left_it(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx);
            let input = memo_input(&page, cx);
            type_into(cx, &input, "Rnt");
            cx.simulate_keystrokes("left left");
            sync(&page, cx);
            cx.simulate_input("e");
            draw(cx);
            assert_eq!(memo_text(&page, cx), "Rent");
        }

        #[gpui_kit::test]
        fn keeps_editing_the_same_bill(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx);
            page.update_in(cx, |page, window, cx| page.edit(BillId(7), window, cx));
            let input = memo_input(&page, cx);
            type_into(cx, &input, " Family");
            sync(&page, cx);
            let state = page.read_with(cx, |page, _| (page.editing(), page.form.memo.clone()));
            assert_eq!(state, (Some(BillId(7)), "Spotify Family".to_owned()));
        }

        #[gpui_kit::test]
        fn keeps_the_sort(cx: &mut TestAppContext) {
            let (page, _, cx) = mount(cx);
            page.update_in(cx, |page, _, cx| page.toggle_sort(BillColumn::Memo, cx));
            sync(&page, cx);
            assert_eq!(
                page.read_with(cx, |page, _| page.memos()),
                ["Water", "Spotify"]
            );
        }
    }

    #[gpui_kit::test]
    fn save_hint_lists_missing_memo_and_amount(cx: &mut TestAppContext) {
        let (page, _, cx) = mount(cx);
        let hint = page.read_with(cx, |page, _| page.form.save_hint());
        assert_eq!(hint.as_deref(), Some("Fill in memo and amount to save"));
    }
}
