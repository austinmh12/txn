//! Entry page: form, balances, today's and upcoming transactions.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::widgets::{Cell, Row, Table};
use txn_core::{format_date, total};

use crate::app::App;
use crate::ui::form::render_form;
use crate::ui::{money_cell, panel, transaction_table};

/// Draws the Entry page.
pub fn render(app: &App, frame: &mut Frame, area: Rect) {
    let [form_area, balances_area, lists_area] = Layout::horizontal([
        Constraint::Length(44),
        Constraint::Length(32),
        Constraint::Fill(1),
    ])
    .areas(area);
    render_form(frame, form_area, &app.entry, &app.data, true);
    render_balances(app, frame, balances_area);

    let [day_area, upcoming_area] =
        Layout::vertical([Constraint::Fill(1), Constraint::Fill(1)]).areas(lists_area);
    let date = app.entry.form.date;
    let on_day = app.data.transactions_on(date);
    let heading = if date == app.today {
        "Today's Transactions".to_owned()
    } else {
        format!("Transactions on {}", format_date(date))
    };
    let title = format!("{heading} · {}", total(&on_day));
    frame.render_widget(transaction_table(&on_day, None, &title, false), day_area);

    let later = app.data.upcoming(app.today);
    let title = format!("Upcoming Transactions · {}", total(&later));
    frame.render_widget(
        transaction_table(&later, None, &title, false),
        upcoming_area,
    );
}

/// Tracked-account balances at the end of today, then their total.
fn render_balances(app: &App, frame: &mut Frame, area: Rect) {
    let sheet = &app.balances;
    let Some(today) = sheet.rows.first() else {
        frame.render_widget(panel("Balances", false), area);
        return;
    };
    let bold = Style::new().add_modifier(Modifier::BOLD);
    let rows = sheet
        .accounts
        .iter()
        .zip(&today.balances)
        .map(|(account, balance)| {
            Row::new([Cell::from(account.name.as_str()), money_cell(*balance)])
        })
        .chain(std::iter::once(
            Row::new([Cell::from("Total"), money_cell(today.total)])
                .style(bold)
                .top_margin(1),
        ));
    let table = Table::new(rows, [Constraint::Fill(1), Constraint::Length(14)])
        .block(panel("Balances", false));
    frame.render_widget(table, area);
}
