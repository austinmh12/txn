//! The Summary page's table parts: income and debit per category or per
//! tracked account for the chosen month (with a tiered pie per section) or
//! across its year, one table at a time.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Margin, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::symbols::Marker;
use ratatui::text::{Line, Span};
use ratatui::widgets::canvas::{Canvas, Points};
use ratatui::widgets::{Block, Cell, Clear, Paragraph, Row, Table, TableState, Wrap};
use txn_core::budgets::BudgetProgress;
use txn_core::colors::ColorRole;
use txn_core::details::{
    Compare, Details, DetailsView, Flow, Pie, REST_COLOR_DARK, RING_KEY, RowScope, Section,
    SectionLine, Totals,
};
use txn_core::{MONTH_NAMES, Money, Snapshot, empty, messages};

use crate::app::App;
use crate::pages::summary::SummaryPart;
use crate::ui::{SELECTED, panel, render_empty, rgb_bytes, series_color};

const CATEGORY_WIDTH: u16 = 18;
const MONEY_WIDTH: u16 = 13;
/// Width of the Budget and YTD Budget columns of the month table ("YTD
/// Budget" just fits).
const BUDGET_WIDTH: u16 = 10;
/// Width of the Left and YTD Left columns: "✗ -$1,200.00" is 12 characters.
const LEFT_WIDTH: u16 = 12;
/// Width of the comparison columns: "▲ $1,200.00" is 11 characters, and
/// "vs Dec 2025" too.
const COMPARE_WIDTH: u16 = 11;
/// Rows under the month table for the selected row's explanations: the two
/// comparisons and the month's and year to date's budget.
const EXPLAIN_HEIGHT: u16 = 4;
/// Rows kept under the tables for the note when there is nothing to detail.
const EMPTY_NOTE_HEIGHT: u16 = 4;
/// Width the pies need beside the month table.
const PIES_WIDTH: u16 = 50;
/// Rows the month table keeps when the pies go below it.
const MIN_TABLE_HEIGHT: u16 = 14;
/// Fewest rows worth giving to the pies below the table.
const MIN_PIES_HEIGHT: u16 = 10;
/// Year view: narrower columns so thirteen fit in 160 columns.
const YEAR_CATEGORY_WIDTH: u16 = 14;
const YEAR_MONEY_WIDTH: u16 = 10;

/// Draws the table `part` of the Summary page (month or year) in
/// `area`; the month, part line and controls are drawn by the page.
pub fn render(app: &App, frame: &mut Frame, area: Rect, part: SummaryPart) {
    let page = &app.summary;
    let details = app.data.details(page.picker.month, app.today, page.view);
    let active = page.picker.prompt.is_none();
    let limit = pie_limit(app);
    let mut area = area;
    let mut explain_area = None;
    if part != SummaryPart::Year && area.height >= MIN_TABLE_HEIGHT + EXPLAIN_HEIGHT {
        let [rest, explain] =
            Layout::vertical([Constraint::Fill(1), Constraint::Length(EXPLAIN_HEIGHT)]).areas(area);
        area = rest;
        explain_area = Some(explain);
    }
    // No income or debit lines: the note goes under the table.
    let mut note_area = None;
    if details.income.lines.is_empty() && details.debit.lines.is_empty() {
        let [rest, note] =
            Layout::vertical([Constraint::Fill(1), Constraint::Length(EMPTY_NOTE_HEIGHT)])
                .areas(area);
        area = rest;
        note_area = Some(note);
    }
    let mut selected_row = None;
    let mut section_rows = Vec::new();
    let (table, table_area, pie_area) = match part {
        SummaryPart::Year => (
            year_table(&details, page.scope, &app.data, active),
            area,
            None,
        ),
        SummaryPart::Balances | SummaryPart::Month => {
            let budgets = details.shows_budgets(&details.debit, &app.data.budgets);
            let columns = Columns::fit(area.width, budgets);
            let pies = details.sections().iter().any(|s| !s.pie(limit).is_empty());
            let (table_area, pie_area) = if pies {
                split_for_pies(area, columns.width())
            } else {
                (area, None)
            };
            let (table, row, headings) = month_table(
                &details,
                page.scope,
                &app.data,
                active,
                columns,
                page.selected,
            );
            selected_row = row;
            section_rows = headings;
            (table, table_area, pie_area)
        }
    };
    let mut state = if part == SummaryPart::Year {
        TableState::default().with_offset(page.scroll)
    } else {
        TableState::default()
            .with_offset(page.offset.get())
            .with_selected(selected_row)
    };
    frame.render_stateful_widget(table, table_area, &mut state);
    if part != SummaryPart::Year {
        page.offset.set(state.offset());
        render_section_lines(
            frame,
            table_area,
            state.offset(),
            &section_rows,
            &details,
            &app.data,
        );
    }
    if let Some(note) = note_area {
        render_empty(
            frame,
            note.inner(Margin::new(2, 0)),
            empty::details(&app.data),
            None,
        );
    }
    if let Some(explain_area) = explain_area {
        let lines = explanation(&details, page.scope, &app.data, page.selected);
        let text = Paragraph::new(lines)
            .style(Style::new().fg(Color::Gray))
            .wrap(Wrap { trim: true });
        frame.render_widget(text, explain_area.inner(Margin::new(1, 0)));
    }
    if let Some(pie_area) = pie_area {
        render_pies(frame, pie_area, &details, limit);
    }
}

/// Which optional columns the month table shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Columns {
    /// The two comparison columns after Month.
    compare: bool,
    /// Budget, Left, YTD Budget and YTD Left after All Time.
    budgets: bool,
}

impl Columns {
    /// The most columns that fit in `width`: the comparison columns are
    /// dropped before the Budget and Left ones (which only show when the
    /// user has budgets, `has_budgets`).
    fn fit(width: u16, has_budgets: bool) -> Self {
        [
            Self {
                compare: true,
                budgets: has_budgets,
            },
            Self {
                compare: false,
                budgets: has_budgets,
            },
            Self {
                compare: false,
                budgets: false,
            },
        ]
        .into_iter()
        .find(|columns| columns.width() <= width)
        .unwrap_or(Self {
            compare: false,
            budgets: false,
        })
    }

    /// Width of the table with these columns: the column widths, one
    /// space between each pair and the panel border.
    fn width(self) -> u16 {
        let widths = self.widths();
        let sum: u16 = widths.iter().sum();
        let gaps = u16::try_from(widths.len() - 1).unwrap_or(0);
        sum + gaps + 2
    }

    /// Name · Month · [vs prev · vs last year] · YTD · All Time ·
    /// [Budget · Left · YTD Budget · YTD Left].
    fn widths(self) -> Vec<u16> {
        let mut widths = vec![CATEGORY_WIDTH, MONEY_WIDTH];
        if self.compare {
            widths.extend([COMPARE_WIDTH; 2]);
        }
        widths.extend([MONEY_WIDTH, MONEY_WIDTH + 1]);
        if self.budgets {
            widths.extend([BUDGET_WIDTH, LEFT_WIDTH, BUDGET_WIDTH, LEFT_WIDTH]);
        }
        widths
    }
}

/// The "a: Category | Account  s: Show all [ ]" controls above the tables.
pub fn controls(app: &App) -> Line<'static> {
    let page = &app.summary;
    let hint = Style::new().fg(Color::DarkGray);
    let checkbox = if page.scope == RowScope::All {
        "[x]"
    } else {
        "[ ]"
    };
    let mut spans = vec![Span::raw(" ")];
    spans.extend(view_toggle(page.view));
    spans.push(Span::styled(
        format!("    s: {} {checkbox}", RowScope::toggle_label(page.view)),
        hint,
    ));
    Line::from(spans)
}

/// How many lines each pie shows: the user's `pie_slices` setting.
fn pie_limit(app: &App) -> usize {
    usize::try_from(app.preferences.pie_slices).unwrap_or(usize::MAX)
}

/// Colour of a pie slice or legend swatch: the shared grey for the combined
/// "Everything else" slice, otherwise the series colour of its `slot`.
fn slice_color(slot: usize, rest: bool) -> Color {
    if rest {
        let [r, g, b] = rgb_bytes(REST_COLOR_DARK);
        Color::Rgb(r, g, b)
    } else {
        series_color(slot)
    }
}

/// "Category | Account (a)" with the active view highlighted.
fn view_toggle(active: DetailsView) -> Vec<Span<'static>> {
    let hint = Style::new().fg(Color::DarkGray);
    let mut spans = Vec::new();
    for (i, view) in DetailsView::ALL.into_iter().enumerate() {
        if i > 0 {
            spans.push(Span::styled(" | ", hint));
        }
        let style = if view == active {
            Style::new().add_modifier(Modifier::REVERSED | Modifier::BOLD)
        } else {
            hint
        };
        spans.push(Span::styled(view.label(), style));
    }
    spans.push(Span::styled(" (a)", hint));
    spans
}

/// Category (or Account) | Month | vs prev | vs last year | YTD | All Time,
/// per section. With `columns.budgets`, Budget, Left, YTD Budget and YTD Left
/// columns follow All Time (blank outside budgeted Debit rows). Also gives
/// the table row (headings count) of the `selected` line or total, which
/// is highlighted.
fn month_table<'a>(
    details: &'a Details,
    scope: RowScope,
    data: &Snapshot,
    active: bool,
    columns: Columns,
    selected: usize,
) -> (Table<'a>, Option<usize>, Vec<usize>) {
    let mut labels = vec!["Month".to_owned()];
    if columns.compare {
        labels.extend(Compare::ALL.map(|compare| compare.heading(details.month)));
    }
    labels.extend(["YTD".to_owned(), "All Time".to_owned()]);
    if columns.budgets {
        labels.extend(
            [
                messages::BUDGET_COLUMN,
                messages::LEFT_COLUMN,
                messages::YTD_BUDGET_COLUMN,
                messages::YTD_LEFT_COLUMN,
            ]
            .map(str::to_owned),
        );
    }
    let header = column_header(details.view, labels);
    let mut rows = Vec::new();
    let mut selectable = 0;
    let mut selected_row = None;
    let mut headings = Vec::new();
    for section in details.sections() {
        headings.push(rows.len());
        rows.push(section_header(details, section));
        for line in details.rows(section, scope, &data.categories, &data.accounts) {
            let figures = details.line_budget(section, &line, &data.budgets);
            if selectable == selected {
                selected_row = Some(rows.len());
            }
            selectable += 1;
            rows.push(Row::new(month_cells(
                line.name,
                section.flow,
                &line.totals,
                columns,
                figures.map_or((None, None), |f| (f.month, f.year_to_date)),
            )));
        }
        let figures = details.total_budget(section, &data.budgets);
        if selectable == selected {
            selected_row = Some(rows.len());
        }
        selectable += 1;
        rows.push(
            Row::new(month_cells(
                "Total".to_owned(),
                section.flow,
                &section.total,
                columns,
                figures.map_or((None, None), |f| (f.month, f.year_to_date)),
            ))
            .style(Style::new().add_modifier(Modifier::BOLD)),
        );
    }
    // A selection past the end (rows shrank) falls on the last row.
    let selected_row = selected_row.or_else(|| rows.len().checked_sub(1));
    let widths = columns.widths().into_iter().map(Constraint::Length);
    let table = Table::new(rows, widths)
        .header(header)
        .row_highlight_style(SELECTED)
        .block(panel(&format!("Month to Date · {}", details.month), active));
    (table, selected_row, headings)
}

/// Draws each visible section's summary line over its heading row of the
/// month table in `table_area` (`headings` are the heading rows' indexes,
/// `offset` the first row shown). The heading cell is only as wide as the
/// first column, so the line goes over the whole row.
fn render_section_lines(
    frame: &mut Frame,
    table_area: Rect,
    offset: usize,
    headings: &[usize],
    details: &Details,
    data: &Snapshot,
) {
    let inner = Block::bordered().inner(table_area);
    for (section, &row) in details.sections().into_iter().zip(headings) {
        // One header row sits above the body rows.
        let Some(y) = row
            .checked_sub(offset)
            .and_then(|n| u16::try_from(n).ok())
            .and_then(|n| n.checked_add(inner.y + 1))
            .filter(|y| *y < inner.bottom())
        else {
            continue;
        };
        let line = section_line_spans(&details.section_line(section, &data.budgets));
        let rect = Rect::new(inner.x, y, inner.width, 1);
        frame.render_widget(Clear, rect);
        frame.render_widget(Paragraph::new(line).style(section_band()), rect);
    }
}

/// The grey band behind a section heading.
fn section_band() -> Style {
    Style::new()
        .add_modifier(Modifier::BOLD)
        .bg(Color::DarkGray)
        .fg(Color::White)
}

/// A section line as spans: the total plain, the change and budget pieces
/// coloured by their role like the change and Left cells, joined by " · ".
fn section_line_spans(line: &SectionLine) -> Line<'static> {
    let mut spans = Vec::new();
    for (i, (text, role)) in line.pieces().into_iter().enumerate() {
        if i > 0 {
            spans.push(Span::raw(messages::SECTION_LINE_SEPARATOR));
        }
        spans.push(Span::styled(text.to_owned(), role_style(role)));
    }
    Line::from(spans)
}

/// What the selected Month table row's figures mean: both comparisons and,
/// for a budgeted Debit line or total, the month's and year to date's budget.
fn explanation(
    details: &Details,
    scope: RowScope,
    data: &Snapshot,
    selected: usize,
) -> Vec<Line<'static>> {
    let mut remaining = selected;
    let mut last = None;
    for section in details.sections() {
        let lines = details.rows(section, scope, &data.categories, &data.accounts);
        let entries = lines.into_iter().map(Some).chain(std::iter::once(None));
        for line in entries {
            last = Some((section, line.clone()));
            if remaining == 0 {
                return explain_row(details, section, line.as_ref(), data);
            }
            remaining -= 1;
        }
    }
    // A selection past the end explains the last row.
    last.map_or_else(Vec::new, |(section, line)| {
        explain_row(details, section, line.as_ref(), data)
    })
}

/// The explanation lines of one line (`Some`) or total (`None`) of `section`.
fn explain_row(
    details: &Details,
    section: &Section,
    line: Option<&txn_core::details::Line>,
    data: &Snapshot,
) -> Vec<Line<'static>> {
    let totals = line.map_or(&section.total, |l| &l.totals);
    let mut texts: Vec<String> = Compare::ALL
        .into_iter()
        .map(|compare| {
            format!(
                "{}: {}",
                compare.heading(details.month),
                compare.explain(details.month, totals)
            )
        })
        .collect();
    let figures = match line {
        Some(line) => details.line_budget(section, line, &data.budgets),
        None => details.total_budget(section, &data.budgets),
    };
    if let Some(figures) = figures {
        texts.extend(figures.explain_month(details.month));
        texts.extend(figures.explain_year_to_date(details.month));
    }
    texts.into_iter().map(Line::from).collect()
}

/// The cells of one month-table row. `budgets` is the month's and the year
/// to date's progress (`None` = blank cells), used with `columns.budgets`.
fn month_cells(
    name: String,
    flow: Flow,
    totals: &Totals,
    columns: Columns,
    budgets: (Option<BudgetProgress>, Option<BudgetProgress>),
) -> Vec<Cell<'static>> {
    let mut cells = vec![Cell::from(name), money(totals.month)];
    if columns.compare {
        cells.extend(Compare::ALL.map(|compare| {
            let style = role_style(compare.role(flow, totals));
            Cell::from(Line::from(Span::styled(compare.text(totals), style)).right_aligned())
        }));
    }
    cells.push(money(totals.year_to_date));
    cells.push(money(totals.all_time));
    if columns.budgets {
        cells.extend(budget_cells(budgets.0.as_ref()));
        cells.extend(budget_cells(budgets.1.as_ref()));
    }
    cells
}

/// The Budget and Left cells; Left reads "✓ $304.83" in green within the
/// budget and "✗ -$45.00" in red over (text colour only, no fill).
fn budget_cells(progress: Option<&BudgetProgress>) -> [Cell<'static>; 2] {
    match progress {
        Some(p) => [
            Cell::from(Line::from(p.budget.to_string()).right_aligned()),
            Cell::from(
                Line::from(Span::styled(p.left_text(), role_style(p.role()))).right_aligned(),
            ),
        ],
        None => [Cell::default(), Cell::default()],
    }
}

/// Text colour of a budget [`ColorRole`]: green good, red bad.
fn role_style(role: ColorRole) -> Style {
    match role {
        ColorRole::Bad => Style::new().fg(Color::Red),
        ColorRole::Good => Style::new().fg(Color::Green),
        ColorRole::Accent | ColorRole::Neutral => Style::new(),
    }
}

/// The table and, when there is room, the area for the pies: beside the
/// table on a wide terminal, below it on a tall one.
fn split_for_pies(area: Rect, table_width: u16) -> (Rect, Option<Rect>) {
    if area.width >= table_width + PIES_WIDTH {
        let [table, pies] =
            Layout::horizontal([Constraint::Length(table_width), Constraint::Fill(1)]).areas(area);
        return (table, Some(pies));
    }
    let height = area
        .height
        .saturating_sub(MIN_TABLE_HEIGHT)
        .min(area.height / 2);
    if height < MIN_PIES_HEIGHT {
        return (area, None);
    }
    let [table, pies] =
        Layout::vertical([Constraint::Fill(1), Constraint::Length(height)]).areas(area);
    (table, Some(pies))
}

/// One bordered pie and legend per non-empty section, then the ring key.
fn render_pies(frame: &mut Frame, area: Rect, details: &Details, limit: usize) {
    let sections: Vec<&Section> = details
        .sections()
        .into_iter()
        .filter(|s| !s.pie(limit).is_empty())
        .collect();
    let mut constraints = vec![Constraint::Fill(1); sections.len()];
    constraints.push(Constraint::Length(2));
    let areas = Layout::vertical(constraints).split(area);
    for (section, area) in sections.iter().zip(areas.iter()) {
        let block = Block::bordered().title(details.heading(section));
        let inner = block.inner(*area);
        frame.render_widget(block, *area);
        render_pie(frame, inner, &section.pie(limit));
    }
    if let Some(key_area) = areas.last() {
        let key = RING_KEY;
        frame.render_widget(
            Paragraph::new(key)
                .style(Style::new().fg(Color::DarkGray))
                .wrap(Wrap { trim: true }),
            *key_area,
        );
    }
}

/// The pie at the left of `area` (as round as the cells allow) and its
/// legend to the right.
fn render_pie(frame: &mut Frame, area: Rect, pie: &Pie) {
    // A cell is about twice as tall as wide, so a round pie is twice as many
    // cells wide as tall.
    let width = area
        .width
        .saturating_sub(1)
        .min(area.height.saturating_mul(2))
        / 2
        * 2;
    let height = width / 2;
    let legend_x = width + 1;
    if height > 0 {
        let pie_area = Rect::new(area.x, area.y, width, height);
        let groups = pie_dots(pie, usize::from(width) * 2, usize::from(height) * 4);
        let canvas = Canvas::default()
            .marker(Marker::Braille)
            .x_bounds([-1.0, 1.0])
            .y_bounds([-1.0, 1.0])
            .paint(|ctx| {
                for ((slot, rest), coords) in &groups {
                    ctx.draw(&Points {
                        coords,
                        color: slice_color(*slot, *rest),
                    });
                }
            });
        frame.render_widget(canvas, pie_area);
    }
    if area.width > legend_x {
        let legend_area = Rect::new(
            area.x + legend_x,
            area.y,
            area.width - legend_x,
            area.height,
        );
        frame.render_widget(Paragraph::new(legend_lines(pie)), legend_area);
    }
}

/// A slice's colour: its slot and whether it is the "Everything else" slice.
type PieKey = (usize, bool);

/// Every Braille dot of a `dots_w` x `dots_h` canvas covering the pie's
/// square, grouped by the colour (see [`PieKey`]) of the slice it falls in, as canvas
/// coordinates (x right, y up, both -1..=1). The dots are square, so a canvas
/// twice as many cells wide as tall draws a circle.
fn pie_dots(pie: &Pie, dots_w: usize, dots_h: usize) -> Vec<(PieKey, Vec<(f64, f64)>)> {
    let mut groups: Vec<(PieKey, Vec<(f64, f64)>)> = Vec::new();
    if dots_w < 2 || dots_h < 2 {
        return groups;
    }
    #[expect(
        clippy::cast_precision_loss,
        reason = "dot counts are a few hundred at most"
    )]
    let (span_x, span_y) = ((dots_w - 1) as f64, (dots_h - 1) as f64);
    for j in 0..dots_h {
        for i in 0..dots_w {
            // A quarter dot in, so the canvas's truncation lands on this dot.
            #[expect(
                clippy::cast_precision_loss,
                reason = "dot indexes are a few hundred at most"
            )]
            let (x, y_down) = (
                (i as f64 + 0.25) / span_x * 2.0 - 1.0,
                (j as f64 + 0.25) / span_y * 2.0 - 1.0,
            );
            let Some((_, slice)) = pie.slice_at(x, y_down) else {
                continue;
            };
            let key = (slice.slot, slice.rest);
            match groups.iter_mut().find(|(group, _)| *group == key) {
                Some((_, coords)) => coords.push((x, -y_down)),
                None => groups.push((key, vec![(x, -y_down)])),
            }
        }
    }
    groups
}

/// "● Groceries  M 40% · YTD 35% · All 20%" per line of the pie.
fn legend_lines(pie: &Pie) -> Vec<Line<'static>> {
    let entries = pie.legend();
    let width = entries
        .iter()
        .map(|e| e.name.chars().count())
        .max()
        .unwrap_or(0)
        .min(18);
    entries
        .into_iter()
        .map(|entry| {
            let shares = entry.shares_text();
            Line::from(vec![
                Span::styled("● ", Style::new().fg(slice_color(entry.slot, entry.rest))),
                Span::raw(format!("{:<width$}  {shares}", entry.name)),
            ])
        })
        .collect()
}

/// Category (or Account) | Jan … Dec | Total, per section; larger months in
/// bold.
fn year_table<'a>(
    details: &'a Details,
    scope: RowScope,
    data: &Snapshot,
    active: bool,
) -> Table<'a> {
    let labels = MONTH_NAMES
        .iter()
        .map(|name| name[..3].to_owned())
        .chain(std::iter::once("Total".to_owned()));
    let header = column_header(details.view, labels);
    let mut rows = Vec::new();
    for section in details.sections() {
        rows.push(section_header(details, section));
        let color = section_color(section);
        for line in details.rows(section, scope, &data.categories, &data.accounts) {
            let figures = details.line_budget(section, &line, &data.budgets);
            let mut cells = vec![Cell::from(line.name)];
            cells.extend(line.totals.by_month.iter().enumerate().map(|(i, amount)| {
                if let Some(p) = figures.as_ref().and_then(|f| f.by_month[i].as_ref()) {
                    return plain(*amount).style(role_style(p.role()));
                }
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
        let figures = details.total_budget(section, &data.budgets);
        rows.push(total_row(
            &section.total,
            figures.as_ref().map(|f| &f.by_month),
        ));
    }
    let mut widths = vec![Constraint::Length(YEAR_CATEGORY_WIDTH)];
    widths.extend(std::iter::repeat_n(
        Constraint::Length(YEAR_MONEY_WIDTH),
        13,
    ));
    Table::new(rows, widths).header(header).block(panel(
        &format!("Year to Date · {}", details.month.year()),
        active,
    ))
}

/// The Total row; a month with a budget is coloured by it.
fn total_row(total: &Totals, budgets: Option<&[Option<BudgetProgress>; 12]>) -> Row<'static> {
    let mut cells = vec![Cell::from("Total")];
    cells.extend(total.by_month.iter().enumerate().map(|(i, amount)| {
        let cell = plain(*amount);
        match budgets.and_then(|b| b[i].as_ref()) {
            Some(p) => cell.style(role_style(p.role())),
            None => cell,
        }
    }));
    cells.push(plain(total.year()));
    Row::new(cells).style(Style::new().add_modifier(Modifier::BOLD))
}

/// The view's name ("Category" or "Account") over the first column and
/// `labels` over the others, fixed above the scrolling rows.
fn column_header(view: DetailsView, labels: impl IntoIterator<Item = String>) -> Row<'static> {
    let mut cells = vec![Cell::from(view.label())];
    cells.extend(
        labels
            .into_iter()
            .map(|label| Cell::from(Line::from(label).right_aligned())),
    );
    Row::new(cells).style(Style::new().add_modifier(Modifier::BOLD))
}

/// The section's heading across a grey band.
fn section_header(details: &Details, section: &Section) -> Row<'static> {
    Row::new([Cell::from(details.heading(section))]).style(
        Style::new()
            .add_modifier(Modifier::BOLD)
            .bg(Color::DarkGray)
            .fg(Color::White),
    )
}

/// Colour of the larger months of the Jan-Dec grid: the flow's shade
/// (never red; red means bad only).
fn section_color(section: &Section) -> Color {
    let [r, g, b] = rgb_bytes(section.flow.shade_color());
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::today;
    use txn_core::Month;

    fn debit_pie() -> Pie {
        let details = crate::test_support::data().details(
            Month::new(2026, 11).unwrap(),
            today(),
            DetailsView::Category,
        );
        details.debit.pie(usize::MAX)
    }

    /// The November debit pie with three spending categories, showing
    /// only the top `limit` lines.
    fn three_category_pie(limit: usize) -> Pie {
        use crate::test_support::{account, category, date, transaction};
        let (bank, shop) = (account(1, "Bank", true), account(2, "Shop", false));
        let mut data = crate::test_support::data();
        data.transactions = [("Food", 30_000), ("Fuel", 20_000), ("Fun", 10_000)]
            .into_iter()
            .zip(1..)
            .map(|((name, cents), id)| {
                let mut t = transaction(id, date(2026, 11, 3), name, cents, &bank, &shop);
                t.category = category(10 + id, name);
                t
            })
            .collect();
        data.categories = vec![
            category(11, "Food"),
            category(12, "Fuel"),
            category(13, "Fun"),
        ];
        data.details(
            Month::new(2026, 11).unwrap(),
            today(),
            DetailsView::Category,
        )
        .debit
        .pie(limit)
    }

    #[test]
    fn pie_dots_fill_a_disc_not_the_corners() {
        let groups = pie_dots(&debit_pie(), 32, 32);
        let dots: Vec<(f64, f64)> = groups.into_iter().flat_map(|(_, c)| c).collect();
        assert!(!dots.is_empty() && dots.iter().all(|(x, y)| x.hypot(*y) <= 1.0));
    }

    #[test]
    fn pie_dots_of_a_zero_size_canvas_are_empty() {
        assert_eq!(pie_dots(&debit_pie(), 0, 0).len(), 0);
    }

    #[test]
    fn legend_lists_each_share() {
        let text: String = legend_lines(&debit_pie())[0]
            .spans
            .iter()
            .map(|s| s.content.as_ref())
            .collect();
        assert_eq!(text, "● Groceries  M 100% · YTD 100% · All 100%");
    }

    #[test]
    fn plain_drops_the_dollar_sign() {
        assert_eq!(
            plain(Money::from_cents(122_925)),
            Cell::from(Line::from("1,229.25").right_aligned())
        );
    }

    fn legend_text(pie: &Pie) -> Vec<String> {
        legend_lines(pie)
            .iter()
            .map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect())
            .collect()
    }

    #[test]
    fn limit_combines_the_rest_in_the_legend() {
        let text = legend_text(&three_category_pie(2));
        assert!(
            text.last().unwrap().contains(txn_core::details::REST_NAME),
            "{text:?}"
        );
    }

    #[test]
    fn rest_swatch_uses_the_rest_colour() {
        let line = &legend_lines(&three_category_pie(2)).pop().unwrap();
        assert_eq!(line.spans[0].style.fg, Some(slice_color(0, true)));
    }

    #[test]
    fn limit_keeps_the_top_lines_in_the_legend() {
        assert_eq!(legend_text(&three_category_pie(2)).len(), 3);
    }

    #[test]
    fn no_rest_entry_when_all_lines_fit() {
        assert!(
            !legend_text(&three_category_pie(3))
                .iter()
                .any(|l| l.contains(txn_core::details::REST_NAME))
        );
    }

    #[test]
    fn rest_colour_differs_from_the_first_series() {
        assert_ne!(slice_color(0, true), slice_color(0, false));
    }

    #[test]
    fn rest_dots_are_grouped_apart_from_slot_zero() {
        let groups = pie_dots(&three_category_pie(2), 32, 32);
        assert!(groups.iter().any(|((_, rest), _)| *rest));
    }

    #[test]
    fn page_limit_comes_from_the_user_setting() {
        let app = crate::app::App::new(today()).with_settings(txn_core::UserSettings {
            pie_slices: 3,
            ..txn_core::UserSettings::default()
        });
        assert_eq!(pie_limit(&app), 3);
    }
}
