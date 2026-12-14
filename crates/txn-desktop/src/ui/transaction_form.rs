//! The "New Transaction" form, shared by the Entry page and the Transactions
//! page's edit dialog. Field state lives in [`EntryForm`]; this view only
//! mirrors it into gpui-component inputs.

use chrono::NaiveDate;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::date_picker::{DatePicker, DatePickerEvent, DatePickerState};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, IntoElement, ParentElement as _, Render,
    Styled as _, Subscription, Window, div, px,
};
use txn_core::schedule::Interval;
use txn_core::{Bill, EntryForm, EntrySave, RepeatDraft, Snapshot, TransactionDraft, messages};

use crate::dates::{PICKER_DATE_FORMAT, from_civil, to_civil, today};
use crate::ui::choice::{Choice, repeat_choices};
use crate::ui::name_input::{AccountInput, CategoryInput};
use crate::ui::style::{field, save_hint};

type RepeatSelect = SelectState<Vec<Choice<Option<Interval>>>>;

/// What the form reports to the page that owns it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FormEvent {
    /// Save was pressed and the values form a valid draft.
    Submit(TransactionDraft),
    /// Save was pressed on a repeating entry.
    SubmitRepeat(RepeatDraft),
    /// Save was pressed but the values were rejected; the message says why.
    Invalid(String),
}

/// Date, Description, Amount, Category, From and To inputs plus a Save
/// button, and optionally a Clear button beside it.
pub struct TransactionForm {
    form: EntryForm,
    bills: Vec<Bill>,
    date: Entity<DatePickerState>,
    memo: Entity<InputState>,
    amount: Entity<InputState>,
    category: CategoryInput,
    from: AccountInput,
    to: AccountInput,
    repeatable: bool,
    clearable: bool,
    editing: bool,
    repeat: Entity<RepeatSelect>,
    every: Entity<InputState>,
    until: Entity<InputState>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<FormEvent> for TransactionForm {}

impl TransactionForm {
    /// An empty form dated `date`.
    pub fn new(date: NaiveDate, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let date_picker =
            cx.new(|cx| DatePickerState::new(window, cx).date_format(PICKER_DATE_FORMAT));
        let memo = cx.new(|cx| InputState::new(window, cx).placeholder("Description"));
        let amount = cx.new(|cx| InputState::new(window, cx).placeholder("0.00"));
        let category = CategoryInput::new("Other", window, cx);
        let from = AccountInput::new("From account", window, cx);
        let to = AccountInput::new("To account", window, cx);
        let repeat = cx.new(|cx| {
            SelectState::new(
                repeat_choices(),
                Some(gpui_kit::component::IndexPath::default()),
                window,
                cx,
            )
        });
        let every = cx.new(|cx| InputState::new(window, cx).default_value("1"));
        let until = cx.new(|cx| InputState::new(window, cx).placeholder("No end"));

        let subscriptions = vec![
            cx.subscribe_in(
                &repeat,
                window,
                |this, _, event: &SelectEvent<Vec<Choice<Option<Interval>>>>, _, cx| {
                    let SelectEvent::Confirm(choice) = event;
                    this.form.repeat = choice.flatten();
                    cx.notify();
                },
            ),
            cx.subscribe_in(&every, window, |this, input, event, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.form.repeat_every = input.read(cx).value().to_string();
                    cx.notify();
                }
            }),
            cx.subscribe_in(&until, window, |this, input, event, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.form.repeat_until = input.read(cx).value().to_string();
                    cx.notify();
                }
            }),
            cx.subscribe_in(&date_picker, window, Self::on_date_event),
            cx.subscribe_in(&memo, window, Self::on_memo_event),
            cx.subscribe_in(&amount, window, Self::on_amount_event),
            cx.subscribe_in(&category.input, window, |this, input, event, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.form.category = input.read(cx).value().to_string();
                    cx.notify();
                }
            }),
            cx.subscribe_in(&from.input, window, |this, input, event, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.form.from_account = input.read(cx).value().to_string();
                    cx.notify();
                }
            }),
            cx.subscribe_in(&to.input, window, |this, input, event, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.form.to_account = input.read(cx).value().to_string();
                    cx.notify();
                }
            }),
        ];

        let mut this = Self {
            form: EntryForm::new(date),
            bills: Vec::new(),
            date: date_picker,
            memo,
            amount,
            category,
            from,
            to,
            repeatable: false,
            clearable: false,
            editing: false,
            repeat,
            every,
            until,
            _subscriptions: subscriptions,
        };
        this.sync_date(window, cx);
        this
    }

    /// Offers the Repeat, Every and Until fields (new entries only).
    #[must_use]
    pub fn repeatable(mut self) -> Self {
        self.repeatable = true;
        self
    }

    /// Offers a Clear button beside Save that calls [`Self::reset`]
    /// (Entry page only; the edit dialog has its own Cancel).
    #[must_use]
    pub fn clearable(mut self) -> Self {
        self.clearable = true;
        self
    }

    /// Offers the "Cleared on <From>" / "Cleared on <To>" checkboxes (the
    /// Transactions edit dialog only; a new transaction starts uncleared).
    #[must_use]
    pub fn editing(mut self) -> Self {
        self.editing = true;
        self
    }

    /// Sets the cleared mark of the From side (`to == false`) or To side.
    pub fn set_cleared(&mut self, to: bool, cleared: bool, cx: &mut Context<Self>) {
        if to {
            self.form.to_cleared = cleared;
        } else {
            self.form.from_cleared = cleared;
        }
        cx.notify();
    }

    /// The cleared checkboxes, one per side whose account is filled in.
    fn render_cleared(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let side = |to: bool, account: &str, cleared: bool, cx: &mut Context<Self>| {
            (!account.trim().is_empty()).then(|| {
                Checkbox::new(if to { "cleared-to" } else { "cleared-from" })
                    .checked(cleared)
                    .label(messages::cleared_on(account))
                    .on_click(cx.listener(move |this, checked: &bool, _, cx| {
                        this.set_cleared(to, *checked, cx);
                    }))
            })
        };
        let from = side(false, &self.form.from_account, self.form.from_cleared, cx);
        let to = side(true, &self.form.to_account, self.form.to_cleared, cx);
        v_flex().gap_1().children(from).children(to)
    }

    /// Whether the Clear button is shown.
    #[cfg(test)]
    pub fn is_clearable(&self) -> bool {
        self.clearable
    }

    /// The current field values.
    pub fn form(&self) -> &EntryForm {
        &self.form
    }

    /// Updates the bills, categories and accounts the form offers.
    pub fn set_data(&mut self, data: &Snapshot, cx: &mut Context<Self>) {
        self.bills.clone_from(&data.bills);
        self.category.set_items(&data.categories, cx);
        self.from.set_items(&data.accounts, cx);
        self.to.set_items(&data.accounts, cx);
    }

    /// Replaces every field, e.g. with [`EntryForm::from_transaction`] for editing.
    pub fn load(&mut self, form: EntryForm, window: &mut Window, cx: &mut Context<Self>) {
        self.form = form;
        self.sync_date(window, cx);
        self.sync_fields(window, cx);
    }

    /// Clears every field except the date, after a successful save.
    pub fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.form.clear();
        self.sync_fields(window, cx);
    }

    /// Starts over with a blank form dated today, exactly as when the page
    /// opened. Unlike [`Self::clear`] it does not keep the date.
    pub fn reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.load(EntryForm::new(today()), window, cx);
    }

    /// Validates the form and emits [`FormEvent::Submit`] or [`FormEvent::Invalid`].
    pub fn submit(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.form.round_amount();
        let saved = if self.repeatable {
            self.form.to_save()
        } else {
            self.form.to_draft().map(EntrySave::One)
        };
        let event = match saved {
            Ok(EntrySave::One(draft)) => FormEvent::Submit(draft),
            Ok(EntrySave::Repeat(draft)) => FormEvent::SubmitRepeat(draft),
            Err(error) => FormEvent::Invalid(capitalize(&error.to_string())),
        };
        cx.emit(event);
    }

    fn on_date_event(
        &mut self,
        _: &Entity<DatePickerState>,
        event: &DatePickerEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let DatePickerEvent::Change(value) = event;
        if let Some(date) = value.start().and_then(|d| from_civil(d.date())) {
            self.form.date = date;
            cx.notify();
        }
    }

    fn on_memo_event(
        &mut self,
        input: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !matches!(event, InputEvent::Change) {
            return;
        }
        let text = input.read(cx).value().to_string();
        if self.form.set_memo(text, &self.bills).is_some() {
            self.sync_fields(window, cx);
        }
        cx.notify();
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

    /// Pushes memo, amount, category and accounts into their inputs.
    fn sync_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let memo = self.form.memo.clone();
        let amount = self.form.amount.clone();
        self.memo
            .update(cx, |input, cx| input.set_value(memo, window, cx));
        self.amount
            .update(cx, |input, cx| input.set_value(amount, window, cx));
        self.from.set_text(&self.form.from_account, window, cx);
        self.to.set_text(&self.form.to_account, window, cx);
        self.category.set_text(&self.form.category, window, cx);
        let repeat = self.form.repeat;
        self.repeat.update(cx, |select, cx| {
            select.set_selected_value(&repeat, window, cx);
        });
        let every = self.form.repeat_every.clone();
        let until = self.form.repeat_until.clone();
        self.every
            .update(cx, |input, cx| input.set_value(every, window, cx));
        self.until
            .update(cx, |input, cx| input.set_value(until, window, cx));
        cx.notify();
    }

    /// Repeat, Every and Until fields plus the note saying what Save creates.
    fn render_repeat(&self, cx: &Context<Self>) -> impl IntoElement {
        let mut section = v_flex()
            .gap_2()
            .child(field("Repeat", Select::new(&self.repeat).small()));
        if let Some(interval) = self.form.repeat {
            let unit = interval.label().to_lowercase();
            let plural = if self.form.repeat_every.trim() == "1" {
                ""
            } else {
                "s"
            };
            // Bold label with core's hint, like the other fields; the input
            // itself is blank for "no end".
            let until_hint = format!("Until ({})", messages::REPEAT_UNTIL_HINT);
            section = section
                .child(field(
                    "Every",
                    h_flex()
                        .gap_2()
                        .child(div().w(px(80.)).child(Input::new(&self.every).small()))
                        .child(div().text_sm().child(format!("{unit}{plural}"))),
                ))
                .child(
                    v_flex()
                        .gap_1()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(gpui_kit::FontWeight::BOLD)
                                .child(until_hint),
                        )
                        .child(Input::new(&self.until).small()),
                );
        }
        if let Some(note) = self.form.repeat_note(today()) {
            let (text, color) = match note {
                Ok(text) => (text, cx.theme().muted_foreground),
                Err(text) => (text, cx.theme().danger),
            };
            section = section.child(div().text_xs().text_color(color).child(text));
        }
        section
    }

    fn sync_date(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(date) = to_civil(self.form.date) {
            self.date
                .update(cx, |picker, cx| picker.set_date(date, window, cx));
        }
    }
}

/// Upper-cases the first letter of an error message for the status bar.
fn capitalize(message: &str) -> String {
    let mut chars = message.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

impl Render for TransactionForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let hint = self.form.save_hint();
        v_flex()
            .gap_2()
            .p_2()
            .child(field("Date", DatePicker::new(&self.date)))
            .child(field("Description", Input::new(&self.memo)))
            .child(field("Amount", Input::new(&self.amount)))
            .child(field("Category", self.category.element()))
            .child(field("From", self.from.element()))
            .child(field("To", self.to.element()))
            .children(self.repeatable.then(|| self.render_repeat(cx)))
            .children(self.editing.then(|| self.render_cleared(cx)))
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("save-transaction")
                            .primary()
                            .label("Save")
                            .disabled(hint.is_some())
                            .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx))),
                    )
                    .children(self.clearable.then(|| {
                        Button::new("clear-transaction")
                            .label("Clear")
                            .on_click(cx.listener(|this, _, window, cx| this.reset(window, cx)))
                    })),
            )
            .children(save_hint(hint, cx))
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gpui_kit::{Focusable as _, TestAppContext, VisualTestContext};
    use txn_core::Money;

    use super::*;
    use crate::fixtures::{account, category, date, spotify_bill};

    fn data() -> Snapshot {
        Snapshot {
            categories: vec![category(1, "Other"), category(5, "Subscription")],
            accounts: vec![
                account(1, "Empower Checking", true),
                account(9, "Spotify", false),
            ],
            bills: vec![spotify_bill()],
            transactions: Vec::new(),
            repeats: Vec::new(),
            reconciliations: Vec::new(),
        }
    }

    struct Harness<'a> {
        form: Entity<TransactionForm>,
        events: Rc<RefCell<Vec<FormEvent>>>,
        cx: &'a mut VisualTestContext,
    }

    impl Harness<'_> {
        fn type_into(&mut self, pick: fn(&TransactionForm) -> Entity<InputState>, text: &str) {
            let input = self.form.read_with(self.cx, |form, _| pick(form));
            // Focus and blur events are derived from a drawn frame.
            self.draw();
            self.cx
                .update(|window, cx| input.focus_handle(cx).focus(window, cx));
            self.draw();
            self.cx.simulate_input(text);
            self.draw();
        }

        fn draw(&mut self) {
            self.cx.run_until_parked();
            self.cx.update(|window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            });
            self.cx.run_until_parked();
        }

        fn value(&mut self, pick: fn(&TransactionForm) -> Entity<InputState>) -> String {
            let input = self.form.read_with(self.cx, |form, _| pick(form));
            input.read_with(self.cx, |input, _| input.value().to_string())
        }

        fn form_state(&mut self) -> EntryForm {
            self.form.read_with(self.cx, |form, _| form.form().clone())
        }
    }

    fn mount(cx: &mut TestAppContext) -> Harness<'_> {
        cx.update(gpui_kit::init);
        let (form, cx) =
            cx.add_window_view(|window, cx| TransactionForm::new(date(2026, 11, 24), window, cx));
        form.update(cx, |form, cx| form.set_data(&data(), cx));
        cx.update(|window, _| window.activate_window());
        let events = Rc::new(RefCell::new(Vec::new()));
        let sink = events.clone();
        cx.update(|_, cx| {
            cx.subscribe(&form, move |_, event: &FormEvent, _| {
                sink.borrow_mut().push(event.clone());
            })
            .detach();
        });
        Harness { form, events, cx }
    }

    fn memo(form: &TransactionForm) -> Entity<InputState> {
        form.memo.clone()
    }

    fn amount(form: &TransactionForm) -> Entity<InputState> {
        form.amount.clone()
    }

    fn category_field(form: &TransactionForm) -> Entity<InputState> {
        form.category.input.clone()
    }

    fn from(form: &TransactionForm) -> Entity<InputState> {
        form.from.input.clone()
    }

    fn to(form: &TransactionForm) -> Entity<InputState> {
        form.to.input.clone()
    }

    mod typing_a_bill_memo {
        use super::*;

        #[gpui_kit::test]
        fn fills_the_amount_input(cx: &mut TestAppContext) {
            let mut h = mount(cx);
            h.type_into(memo, "spotify");
            assert_eq!(h.value(amount), "21.99");
        }

        #[gpui_kit::test]
        fn fills_the_account_inputs(cx: &mut TestAppContext) {
            let mut h = mount(cx);
            h.type_into(memo, "spotify");
            assert_eq!(
                (h.value(from), h.value(to)),
                ("Empower Checking".to_owned(), "Spotify".to_owned())
            );
        }

        #[gpui_kit::test]
        fn fills_the_category_input(cx: &mut TestAppContext) {
            let mut h = mount(cx);
            h.type_into(memo, "spotify");
            assert_eq!(h.value(category_field), "Subscription");
        }

        #[gpui_kit::test]
        fn fills_the_form_category(cx: &mut TestAppContext) {
            let mut h = mount(cx);
            h.type_into(memo, "spotify");
            assert_eq!(h.form_state().category, "Subscription");
        }
    }

    /// A sync pushes fresh data while the user is half way through the form.
    mod sync_mid_edit {
        use super::*;

        /// Types a half-filled transaction, leaving the caret in the amount.
        fn half_filled(cx: &mut TestAppContext) -> Harness<'_> {
            let mut h = mount(cx);
            h.type_into(memo, "Groceries");
            h.type_into(from, "Cash");
            h.type_into(amount, "12");
            h
        }

        fn sync(h: &mut Harness<'_>) {
            let mut fresh = data();
            fresh.accounts.push(account(30, "Added Elsewhere", false));
            h.form.update(h.cx, |form, cx| form.set_data(&fresh, cx));
            h.draw();
        }

        #[gpui_kit::test]
        fn keeps_the_typed_inputs(cx: &mut TestAppContext) {
            let mut h = half_filled(cx);
            sync(&mut h);
            assert_eq!(
                (h.value(memo), h.value(from), h.value(amount)),
                ("Groceries".to_owned(), "Cash".to_owned(), "12".to_owned())
            );
        }

        #[gpui_kit::test]
        fn keeps_the_form_state(cx: &mut TestAppContext) {
            let mut h = half_filled(cx);
            let before = h.form_state();
            sync(&mut h);
            assert_eq!(h.form_state(), before);
        }

        #[gpui_kit::test]
        fn keeps_focus_so_typing_carries_on(cx: &mut TestAppContext) {
            let mut h = half_filled(cx);
            sync(&mut h);
            h.cx.simulate_input(".50");
            h.draw();
            assert_eq!(h.value(amount), "12.50");
        }
    }

    mod typing_fields {
        use super::*;

        #[gpui_kit::test]
        fn enables_save_once_amount_and_accounts_are_filled(cx: &mut TestAppContext) {
            let mut h = mount(cx);
            h.type_into(amount, "12");
            h.type_into(from, "Cash");
            h.type_into(to, "Store");
            assert!(h.form_state().can_save());
        }

        #[gpui_kit::test]
        fn leaves_save_disabled_without_to_account(cx: &mut TestAppContext) {
            let mut h = mount(cx);
            h.type_into(amount, "12");
            h.type_into(from, "Cash");
            assert!(!h.form_state().can_save());
        }

        #[gpui_kit::test]
        fn save_hint_names_the_missing_to_account(cx: &mut TestAppContext) {
            let mut h = mount(cx);
            h.type_into(amount, "12");
            h.type_into(from, "Cash");
            assert_eq!(
                h.form_state().save_hint().as_deref(),
                Some("Fill in to account to save")
            );
        }

        #[gpui_kit::test]
        fn rounds_the_amount_when_it_loses_focus(cx: &mut TestAppContext) {
            let mut h = mount(cx);
            h.type_into(amount, "12.345");
            h.type_into(memo, "x");
            assert_eq!(h.value(amount), "12.35");
        }
    }

    mod account_suggestions {
        use super::*;

        #[gpui_kit::test]
        fn choosing_one_fills_the_input_and_form(cx: &mut TestAppContext) {
            let mut h = mount(cx);
            h.type_into(from, "emp");
            h.cx.simulate_keystrokes("down");
            h.cx.simulate_keystrokes("enter");
            h.cx.run_until_parked();
            assert_eq!(h.form_state().from_account, "Empower Checking");
        }
    }

    mod category_input {
        use super::*;

        #[gpui_kit::test]
        fn typing_sets_the_form_category(cx: &mut TestAppContext) {
            let mut h = mount(cx);
            h.type_into(category_field, "Brand New");
            assert_eq!(h.form_state().category, "Brand New");
        }

        #[gpui_kit::test]
        fn choosing_a_suggestion_fills_the_input_and_form(cx: &mut TestAppContext) {
            let mut h = mount(cx);
            h.type_into(category_field, "sub");
            h.cx.simulate_keystrokes("down");
            h.cx.simulate_keystrokes("enter");
            h.cx.run_until_parked();
            assert_eq!(h.form_state().category, "Subscription");
        }

        #[gpui_kit::test]
        fn load_fills_the_category_input(cx: &mut TestAppContext) {
            let mut h = mount(cx);
            let mut loaded = EntryForm::new(date(2026, 11, 24));
            loaded.category = "Groceries".into();
            h.form
                .update_in(h.cx, |form, window, cx| form.load(loaded, window, cx));
            assert_eq!(h.value(category_field), "Groceries");
        }
    }

    mod submit {
        use super::*;

        #[gpui_kit::test]
        fn emits_draft_with_blank_category_when_none_typed(cx: &mut TestAppContext) {
            let mut h = mount(cx);
            h.type_into(amount, "7.5");
            h.type_into(from, "Cash");
            h.type_into(to, "Store");
            h.form
                .update_in(h.cx, super::super::TransactionForm::submit);
            h.cx.run_until_parked();
            let events = h.events.borrow();
            assert_eq!(
                events.as_slice(),
                [FormEvent::Submit(TransactionDraft {
                    date: date(2026, 11, 24),
                    memo: String::new(),
                    amount: Money::from_cents(750),
                    category: String::new(),
                    from_account: "Cash".into(),
                    to_account: "Store".into(),
                    from_cleared: false,
                    to_cleared: false,
                })]
            );
        }

        #[gpui_kit::test]
        fn emits_draft_with_the_typed_new_category(cx: &mut TestAppContext) {
            let mut h = mount(cx);
            h.type_into(amount, "7.5");
            h.type_into(category_field, " Brand New ");
            h.type_into(from, "Cash");
            h.type_into(to, "Store");
            h.form
                .update_in(h.cx, super::super::TransactionForm::submit);
            h.cx.run_until_parked();
            assert!(matches!(
                h.events.borrow().as_slice(),
                [FormEvent::Submit(draft)] if draft.category == "Brand New"
            ));
        }

        #[gpui_kit::test]
        fn reports_same_account_as_invalid(cx: &mut TestAppContext) {
            let mut h = mount(cx);
            h.type_into(amount, "7.5");
            h.type_into(from, "Cash");
            h.type_into(to, "cash");
            h.form
                .update_in(h.cx, super::super::TransactionForm::submit);
            h.cx.run_until_parked();
            assert_eq!(
                h.events.borrow().as_slice(),
                [FormEvent::Invalid(
                    "From and to must be different accounts".into()
                )]
            );
        }
    }

    mod repeating {
        use super::*;

        fn mount_repeatable(cx: &mut TestAppContext) -> Harness<'_> {
            cx.update(gpui_kit::init);
            let (form, cx) = cx.add_window_view(|window, cx| {
                TransactionForm::new(date(2026, 12, 10), window, cx).repeatable()
            });
            form.update(cx, |form, cx| form.set_data(&data(), cx));
            cx.update(|window, _| window.activate_window());
            let events = Rc::new(RefCell::new(Vec::new()));
            let sink = events.clone();
            cx.update(|_, cx| {
                cx.subscribe(&form, move |_, event: &FormEvent, _| {
                    sink.borrow_mut().push(event.clone());
                })
                .detach();
            });
            Harness { form, events, cx }
        }

        fn every(form: &TransactionForm) -> Entity<InputState> {
            form.every.clone()
        }

        fn weekly(h: &mut Harness<'_>) {
            h.type_into(amount, "5");
            h.type_into(from, "Cash");
            h.type_into(to, "Store");
            h.form.update_in(h.cx, |form, window, cx| {
                let mut loaded = form.form().clone();
                loaded.repeat = Some(Interval::Week);
                form.load(loaded, window, cx);
            });
        }

        #[gpui_kit::test]
        fn weekly_submit_emits_a_repeat(cx: &mut TestAppContext) {
            let mut h = mount_repeatable(cx);
            weekly(&mut h);
            h.form
                .update_in(h.cx, super::super::TransactionForm::submit);
            h.cx.run_until_parked();
            assert!(matches!(
                h.events.borrow().as_slice(),
                [FormEvent::SubmitRepeat(draft)] if draft.rule.interval == Interval::Week
            ));
        }

        #[gpui_kit::test]
        fn typing_every_updates_the_form(cx: &mut TestAppContext) {
            let mut h = mount_repeatable(cx);
            weekly(&mut h);
            h.type_into(every, "2");
            assert_eq!(h.form_state().repeat_every, "12");
        }

        #[gpui_kit::test]
        fn clear_turns_repeat_off(cx: &mut TestAppContext) {
            let mut h = mount_repeatable(cx);
            weekly(&mut h);
            h.form.update_in(h.cx, super::super::TransactionForm::clear);
            assert_eq!(h.form_state().repeat, None);
        }

        #[gpui_kit::test]
        fn edit_form_ignores_repeat(cx: &mut TestAppContext) {
            let mut h = mount(cx);
            weekly(&mut h);
            h.form
                .update_in(h.cx, super::super::TransactionForm::submit);
            h.cx.run_until_parked();
            assert!(matches!(
                h.events.borrow().as_slice(),
                [FormEvent::Submit(_)]
            ));
        }
    }

    mod clear {
        use super::*;

        #[gpui_kit::test]
        fn empties_the_inputs(cx: &mut TestAppContext) {
            let mut h = mount(cx);
            h.type_into(memo, "spotify");
            h.form.update_in(h.cx, super::super::TransactionForm::clear);
            assert_eq!(
                (h.value(memo), h.value(amount)),
                (String::new(), String::new())
            );
        }

        #[gpui_kit::test]
        fn after_save_keeps_the_date(cx: &mut TestAppContext) {
            let mut h = mount(cx);
            let later = date(2026, 12, 1);
            h.form.update_in(h.cx, |form, window, cx| {
                form.load(EntryForm::new(later), window, cx);
                form.clear(window, cx);
            });
            assert_eq!(h.form_state().date, later);
        }
    }

    mod reset {
        use super::*;

        /// Fills every field, applies a bill, picks another date and turns
        /// weekly repeat on, so a reset has something to undo everywhere.
        fn fill_everything(h: &mut Harness<'_>) {
            h.type_into(memo, "spotify");
            h.type_into(category_field, "Brand New");
            h.form.update_in(h.cx, |form, window, cx| {
                let mut loaded = form.form().clone();
                loaded.date = date(2026, 12, 25);
                loaded.repeat = Some(Interval::Week);
                loaded.repeat_every = "3".into();
                loaded.repeat_until = "1/31/2027".into();
                form.load(loaded, window, cx);
            });
        }

        fn reset(h: &mut Harness<'_>) {
            h.form.update_in(h.cx, super::super::TransactionForm::reset);
            h.cx.run_until_parked();
        }

        #[gpui_kit::test]
        fn matches_a_fresh_form_dated_today(cx: &mut TestAppContext) {
            let mut h = mount(cx);
            fill_everything(&mut h);
            reset(&mut h);
            assert_eq!(h.form_state(), EntryForm::new(today()));
        }

        #[gpui_kit::test]
        fn empties_every_text_input(cx: &mut TestAppContext) {
            let mut h = mount(cx);
            fill_everything(&mut h);
            reset(&mut h);
            assert_eq!(
                [
                    h.value(memo),
                    h.value(amount),
                    h.value(category_field),
                    h.value(from),
                    h.value(to),
                ],
                [const { String::new() }; 5]
            );
        }

        #[gpui_kit::test]
        fn restores_the_repeat_inputs(cx: &mut TestAppContext) {
            let mut h = mount(cx);
            fill_everything(&mut h);
            reset(&mut h);
            let (every, until) = h
                .form
                .read_with(h.cx, |form, _| (form.every.clone(), form.until.clone()));
            let values = (
                every.read_with(h.cx, |input, _| input.value().to_string()),
                until.read_with(h.cx, |input, _| input.value().to_string()),
            );
            assert_eq!(values, ("1".to_owned(), String::new()));
        }

        #[gpui_kit::test]
        fn sets_the_date_picker_to_today(cx: &mut TestAppContext) {
            let mut h = mount(cx);
            fill_everything(&mut h);
            reset(&mut h);
            let picker = h.form.read_with(h.cx, |form, _| form.date.clone());
            let shown =
                picker.read_with(h.cx, |picker, _| picker.date().start().and_then(from_civil));
            assert_eq!(shown, Some(today()));
        }

        #[gpui_kit::test]
        fn lets_the_same_bill_fill_the_form_again(cx: &mut TestAppContext) {
            let mut h = mount(cx);
            fill_everything(&mut h);
            reset(&mut h);
            h.type_into(memo, "spotify");
            assert_eq!(h.value(amount), "21.99");
        }

        #[gpui_kit::test]
        fn emits_no_event(cx: &mut TestAppContext) {
            let mut h = mount(cx);
            fill_everything(&mut h);
            reset(&mut h);
            assert!(h.events.borrow().is_empty());
        }
    }

    mod cleared_marks {
        use super::*;

        #[gpui_kit::test]
        fn editing_is_off_by_default(cx: &mut TestAppContext) {
            let h = mount(cx);
            assert!(!h.form.read_with(h.cx, |form, _| form.editing));
        }

        #[gpui_kit::test]
        fn ticking_the_to_side_goes_into_the_draft(cx: &mut TestAppContext) {
            let mut h = mount(cx);
            h.type_into(amount, "7.5");
            h.type_into(from, "Cash");
            h.type_into(to, "Store");
            h.form
                .update(h.cx, |form, cx| form.set_cleared(true, true, cx));
            h.form
                .update_in(h.cx, super::super::TransactionForm::submit);
            h.cx.run_until_parked();
            assert!(matches!(
                h.events.borrow().as_slice(),
                [FormEvent::Submit(draft)] if draft.to_cleared && !draft.from_cleared
            ));
        }

        #[gpui_kit::test]
        fn loading_a_cleared_transaction_keeps_its_marks(cx: &mut TestAppContext) {
            let mut h = mount(cx);
            let mut txn = crate::fixtures::txn(
                1,
                date(2026, 11, 24),
                500,
                &account(1, "Empower Checking", true),
                &account(9, "Spotify", false),
            );
            txn.from_cleared = true;
            h.form.update_in(h.cx, |form, window, cx| {
                form.load(EntryForm::from_transaction(&txn), window, cx);
            });
            let form = h.form_state();
            assert_eq!((form.from_cleared, form.to_cleared), (true, false));
        }
    }

    mod clear_button {
        use super::*;

        #[gpui_kit::test]
        fn is_off_by_default(cx: &mut TestAppContext) {
            let h = mount(cx);
            assert!(!h.form.read_with(h.cx, |form, _| form.clearable));
        }

        #[gpui_kit::test]
        fn is_offered_when_clearable(cx: &mut TestAppContext) {
            cx.update(gpui_kit::init);
            let (form, cx) = cx.add_window_view(|window, cx| {
                TransactionForm::new(date(2026, 11, 24), window, cx).clearable()
            });
            assert!(form.read_with(cx, |form, _| form.clearable));
        }
    }
}
