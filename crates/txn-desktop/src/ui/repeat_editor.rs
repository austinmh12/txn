//! The repeat editor shown in a dialog from the Bills page's Repeats table.
//! Field state lives in [`RepeatForm`]; this view only mirrors it into
//! gpui-component inputs.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, IndexPath, Sizable as _, h_flex, v_flex,
};
use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, IntoElement, ParentElement as _, Render,
    Styled as _, Subscription, Window, div, px,
};
use txn_core::schedule::Interval;
use txn_core::{Account, Category, Repeat, RepeatDraft, RepeatForm, format_date, messages};

use crate::dates::today;
use crate::ui::choice::{Choice, interval_choices};
use crate::ui::name_input::{AccountInput, CategoryInput};
use crate::ui::style::{field, save_hint};

type UnitSelect = SelectState<Vec<Choice<Interval>>>;

/// What the editor reports to the page that opened it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RepeatEvent {
    /// Save was pressed and the values form a valid draft.
    Submit(RepeatDraft),
    /// Save was pressed but the values were rejected; the message says why.
    Invalid(String),
}

/// Memo, Amount, Category, From, To, Every, unit and Until inputs plus a
/// Save button for one repeat.
pub struct RepeatEditor {
    form: RepeatForm,
    memo: Entity<InputState>,
    amount: Entity<InputState>,
    category: CategoryInput,
    from: AccountInput,
    to: AccountInput,
    every: Entity<InputState>,
    unit: Entity<UnitSelect>,
    until: Entity<InputState>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<RepeatEvent> for RepeatEditor {}

impl RepeatEditor {
    /// An editor showing `repeat`.
    pub fn new(repeat: &Repeat, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let form = RepeatForm::from_repeat(repeat);
        let text = |value: &str, window: &mut Window, cx: &mut Context<Self>| {
            let value = value.to_owned();
            cx.new(|cx| InputState::new(window, cx).default_value(value))
        };
        let memo = text(&form.memo, window, cx);
        let amount = text(&form.amount, window, cx);
        let every = text(&form.every, window, cx);
        let until = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("No end")
                .default_value(form.until.clone())
        });
        let category = CategoryInput::new("Other", window, cx);
        let from = AccountInput::new("From account", window, cx);
        let to = AccountInput::new("To account", window, cx);
        category.set_text(&form.category, window, cx);
        from.set_text(&form.from_account, window, cx);
        to.set_text(&form.to_account, window, cx);
        let selected = Interval::ALL
            .iter()
            .position(|interval| *interval == form.unit)
            .map(|row| IndexPath::default().row(row));
        let unit = cx.new(|cx| SelectState::new(interval_choices(), selected, window, cx));

        let text_field = |set: fn(&mut RepeatForm, String)| {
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
            cx.subscribe_in(&category.input, window, text_field(|f, v| f.category = v)),
            cx.subscribe_in(&from.input, window, text_field(|f, v| f.from_account = v)),
            cx.subscribe_in(&to.input, window, text_field(|f, v| f.to_account = v)),
            cx.subscribe_in(&every, window, text_field(|f, v| f.every = v)),
            cx.subscribe_in(&until, window, text_field(|f, v| f.until = v)),
            cx.subscribe_in(
                &unit,
                window,
                |this, _, event: &SelectEvent<Vec<Choice<Interval>>>, _, cx| {
                    let SelectEvent::Confirm(choice) = event;
                    if let Some(interval) = choice {
                        this.form.unit = *interval;
                        cx.notify();
                    }
                },
            ),
        ];
        Self {
            form,
            memo,
            amount,
            category,
            from,
            to,
            every,
            unit,
            until,
            _subscriptions: subscriptions,
        }
    }

    /// Replaces the names offered as suggestions (the inputs are untouched).
    pub fn set_items(&self, categories: &[Category], accounts: &[Account], cx: &mut Context<Self>) {
        self.category.set_items(categories, cx);
        self.from.set_items(accounts, cx);
        self.to.set_items(accounts, cx);
    }

    /// The form being edited.
    #[cfg(test)]
    pub const fn form(&self) -> &RepeatForm {
        &self.form
    }

    /// Types `text` over the Every input, as the user would.
    #[cfg(test)]
    pub fn set_every(&self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let text = text.to_owned();
        self.every
            .update(cx, |input, cx| input.replace_all(text, window, cx));
    }

    /// Validates the form and emits [`RepeatEvent::Submit`] or
    /// [`RepeatEvent::Invalid`].
    pub fn submit(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.form.round_amount();
        let event = match self.form.to_draft() {
            Ok(draft) => RepeatEvent::Submit(draft),
            Err(error) => RepeatEvent::Invalid(messages::capitalise(&error.to_string())),
        };
        cx.emit(event);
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
}

impl Render for RepeatEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let hint = self.form.save_hint();
        let plural = if self.form.every.trim() == "1" {
            ""
        } else {
            "s"
        };
        let unit_note = format!("{}{plural}", self.form.unit.label().to_lowercase());
        let until_label = format!("Until ({})", messages::REPEAT_UNTIL_HINT);
        let note = self.form.note(today());
        let note = match &note {
            Ok(text) => (text.clone(), cx.theme().muted_foreground),
            Err(text) => (text.clone(), cx.theme().danger),
        };
        v_flex()
            .gap_2()
            .p_2()
            .child(field("Description", Input::new(&self.memo)))
            .child(field("Amount", Input::new(&self.amount)))
            .child(field("Category", self.category.element()))
            .child(field("From", self.from.element()))
            .child(field("To", self.to.element()))
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(format!("Starts {}", format_date(self.form.start))),
            )
            .child(field(
                "Every",
                h_flex()
                    .gap_2()
                    .child(div().w(px(80.)).child(Input::new(&self.every).small()))
                    .child(div().w(px(110.)).child(Select::new(&self.unit).small()))
                    .child(div().text_sm().child(unit_note)),
            ))
            .child(field_dynamic(until_label, Input::new(&self.until)))
            .child(div().text_xs().text_color(note.1).child(note.0))
            .child(
                Button::new("save-repeat")
                    .primary()
                    .label("Save")
                    .disabled(hint.is_some())
                    .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx))),
            )
            .children(save_hint(hint, cx))
    }
}

/// [`field`] with a label built at run time.
fn field_dynamic(label: String, control: impl IntoElement) -> impl IntoElement {
    v_flex()
        .gap_1()
        .child(
            div()
                .text_sm()
                .font_weight(gpui_kit::FontWeight::BOLD)
                .child(label),
        )
        .child(control)
}
