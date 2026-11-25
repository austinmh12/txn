//! Details page: per-category income and debit for the chosen month (with
//! share bars) or across its year, one table at a time.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Cell, Paragraph, Row, Table, TableState};
use txn_core::details::{Details, Section, Totals};
use txn_core::{MONTH_NAMES, Money};

use crate::app::App;
use crate::pages::details::DetailsView;
use crate::pages::month_picker;
use crate::ui::{panel, render_prompt, rgb_bytes};

const CATEGORY_WIDTH: u16 = 18;
const MONEY_WIDTH: u16 = 13;
const BAR_WIDTH: u16 = 20;
/// Year view: narrower columns so thirteen fit in 160 columns.
const YEAR_CATEGORY_WIDTH: u16 = 14;
const YEAR_MONEY_WIDTH: u16 = 10;

/// Draws the Details page.
pub fn render(app: &App, frame: &mut Frame, area: Rect) {
    let page = &app.details;
    let details = app.data.details(page.picker.month, app.today);

    let [picker_area, table_area] =
        Layout::vertical([Constraint::Length(2), Constraint::Fill(1)]).areas(area);
    let view = match page.view {
        DetailsView::Month => "[Month] Year",
        DetailsView::Year => "Month [Year]",
    };
    let picker = Line::from(vec![
        Span::raw(" "),
        Span::styled(
            format!("◀ {} ▶", page.picker.month),
            Style::new().add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!("    {view} (Tab)"),
            Style::new().fg(Color::DarkGray),
        ),
    ]);
    frame.render_widget(Paragraph::new(picker), picker_area);

    let active = page.picker.prompt.is_none();
    let table = match page.view {
        DetailsView::Month => month_table(&details, active),
        DetailsView::Year => year_table(&details, active),
    };
    let mut state = TableState::default().with_offset(page.scroll);
    frame.render_stateful_widget(table, table_area, &mut state);

    if let Some(prompt) = &page.picker.prompt {
        render_prompt(frame, area, month_picker::PROMPT_TITLE, &prompt.text);
    }
}

/// Category | Month | YTD | All Time | share bar, per section.
fn month_table(details: &Details, active: bool) -> Table<'_> {
    let mut rows = Vec::new();
    for section in details.sections() {
        rows.push(section_header(
            section,
            ["Month", "YTD", "All Time", "Share of month"],
        ));
        let color = section_color(section);
        for line in &section.lines {
            let share = line.totals.share_of(section.total.month);
            rows.push(Row::new([
                Cell::from(line.category.name.as_str()),
                money(line.totals.month),
                money(line.totals.year_to_date),
                money(line.totals.all_time),
                Cell::from(Span::styled(
                    bar(share, usize::from(BAR_WIDTH)),
                    Style::new().fg(color),
                )),
            ]));
        }
        rows.push(
            Row::new([
                Cell::from("Total"),
                money(section.total.month),
                money(section.total.year_to_date),
                money(section.total.all_time),
                Cell::from(""),
            ])
            .style(Style::new().add_modifier(Modifier::BOLD)),
        );
    }
    Table::new(
        rows,
        [
            Constraint::Length(CATEGORY_WIDTH),
            Constraint::Length(MONEY_WIDTH),
            Constraint::Length(MONEY_WIDTH),
            Constraint::Length(MONEY_WIDTH + 1),
            Constraint::Length(BAR_WIDTH),
        ],
    )
    .block(panel(&format!("Month to Date · {}", details.month), active))
}

/// Category | Jan … Dec | Total, per section; larger months in bold.
fn year_table(details: &Details, active: bool) -> Table<'_> {
    let mut header: Vec<&str> = MONTH_NAMES.iter().map(|name| &name[..3]).collect();
    header.push("Total");
    let mut rows = Vec::new();
    for section in details.sections() {
        rows.push(section_header(section, header.iter().copied()));
        let color = section_color(section);
        for line in &section.lines {
            let mut cells = vec![Cell::from(line.category.name.as_str())];
            cells.extend(line.totals.by_month.iter().map(|amount| {
                let mut style = Style::new();
                if amount.is_positive() {
                    style = style.fg(color);
                    if section.intensity(*amount) >= 0.5 {
                        style = style.add_modifier(Modifier::BOLD);
                    }
                }
                plain(*amount).style(style)
            }));
            cells.push(plain(line.totals.year()).style(Style::new().add_modifier(Modifier::BOLD)));
            rows.push(Row::new(cells));
        }
        rows.push(total_row(&section.total));
    }
    let mut widths = vec![Constraint::Length(YEAR_CATEGORY_WIDTH)];
    widths.extend(std::iter::repeat_n(
        Constraint::Length(YEAR_MONEY_WIDTH),
        13,
    ));
    Table::new(rows, widths).block(panel(
        &format!("Year to Date · {}", details.month.year()),
        active,
    ))
}

fn total_row(total: &Totals) -> Row<'static> {
    let mut cells = vec![Cell::from("Total")];
    cells.extend(total.by_month.iter().map(|amount| plain(*amount)));
    cells.push(plain(total.year()));
    Row::new(cells).style(Style::new().add_modifier(Modifier::BOLD))
}

/// The section name in the first column and `labels` over the others, in a
/// grey header band.
fn section_header<'a>(section: &Section, labels: impl IntoIterator<Item = &'a str>) -> Row<'a> {
    let mut cells = vec![Cell::from(section.flow.label())];
    cells.extend(
        labels
            .into_iter()
            .map(|label| Cell::from(Line::from(label).right_aligned())),
    );
    Row::new(cells).style(
        Style::new()
            .add_modifier(Modifier::BOLD)
            .bg(Color::DarkGray)
            .fg(Color::White),
    )
}

fn section_color(section: &Section) -> Color {
    let [r, g, b] = rgb_bytes(section.flow.color());
    Color::Rgb(r, g, b)
}

/// A right-aligned amount, "-" for zero as in the sheet.
fn money(amount: Money) -> Cell<'static> {
    let text = if amount == Money::ZERO {
        "-".to_owned()
    } else {
        amount.to_string()
    };
    Cell::from(Line::from(text).right_aligned())
}

/// Like [`money`] without the `$`, so a year of months fits on screen.
fn plain(amount: Money) -> Cell<'static> {
    let text = if amount == Money::ZERO {
        "-".to_owned()
    } else {
        amount.to_string().replacen('$', "", 1)
    };
    Cell::from(Line::from(text).right_aligned())
}

/// A horizontal bar `fraction` of `width` cells long, in eighths of a cell.
fn bar(fraction: f64, width: usize) -> String {
    const PARTIAL: [char; 8] = [' ', '▏', '▎', '▍', '▌', '▋', '▊', '▉'];
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "clamped to 0..=width*8, a few hundred at most"
    )]
    let eighths = (fraction.clamp(0.0, 1.0) * (width * 8) as f64).round() as usize;
    let mut text = "█".repeat(eighths / 8);
    if !eighths.is_multiple_of(8) {
        text.push(PARTIAL[eighths % 8]);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_bar_fills_width() {
        assert_eq!(bar(1.0, 4), "████");
    }

    #[test]
    fn half_bar_fills_half() {
        assert_eq!(bar(0.5, 4), "██");
    }

    #[test]
    fn partial_cells_use_eighth_blocks() {
        assert_eq!(bar(0.25, 2), "▌");
    }

    #[test]
    fn empty_share_draws_nothing() {
        assert_eq!(bar(0.0, 4), "");
    }

    #[test]
    fn plain_drops_the_dollar_sign() {
        assert_eq!(
            plain(Money::from_cents(122_925)),
            Cell::from(Line::from("1,229.25").right_aligned())
        );
    }
}
