//! A gpui-component `DataTable` delegate that draws a [`Grid`] model with
//! spreadsheet styling, optional clickable headers and Edit/Delete buttons.

use std::rc::Rc;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::table::{Column, TableDelegate, TableState};
use gpui_kit::component::{Sizable as _, h_flex};
use gpui_kit::{
    App, Context, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    prelude::FluentBuilder as _, px,
};

use txn_core::colors::ColorRole;

use crate::grid::{Align, Grid};
use crate::ui::palette::{active_palette, cell_colors};
use crate::ui::style::{paint_cell, tone_background};

/// Which row button was pressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowAction {
    /// The Edit button.
    Edit,
    /// The Delete button.
    Delete,
}

/// Called with the column index when a header is clicked.
pub type HeaderHandler = Rc<dyn Fn(usize, &mut Window, &mut App)>;
/// Called with the action and the row's [`GridRow::id`](crate::grid::GridRow::id).
pub type RowHandler = Rc<dyn Fn(RowAction, i64, &mut Window, &mut App)>;

/// Width of the trailing Edit/Delete column.
const ACTIONS_WIDTH: f32 = 130.;

/// Draws a [`Grid`].
pub struct GridDelegate {
    /// The table contents. Call [`TableState::refresh`] after replacing it
    /// with different columns.
    pub grid: Grid,
    on_header_click: Option<HeaderHandler>,
    on_row_action: Option<RowHandler>,
}

impl GridDelegate {
    /// An empty table with no interactions.
    pub fn new() -> Self {
        Self {
            grid: Grid::default(),
            on_header_click: None,
            on_row_action: None,
        }
    }

    /// Makes headers clickable.
    pub fn on_header_click(mut self, handler: HeaderHandler) -> Self {
        self.on_header_click = Some(handler);
        self
    }

    /// Adds an Edit/Delete column.
    pub fn on_row_action(mut self, handler: RowHandler) -> Self {
        self.on_row_action = Some(handler);
        self
    }

    fn is_actions_column(&self, col_ix: usize) -> bool {
        self.on_row_action.is_some() && col_ix == self.grid.columns.len()
    }

    fn render_actions(&self, row_ix: usize) -> impl IntoElement {
        let id = self.grid.rows.get(row_ix).map_or(0, |row| row.id);
        let handler = self.on_row_action.clone();
        let button = move |action: RowAction, label: &'static str| {
            let handler = handler.clone();
            Button::new((label, row_ix))
                .label(label)
                .xsmall()
                .when(action == RowAction::Delete, ButtonVariants::danger)
                .on_click(move |_, window, cx| {
                    if let Some(handler) = &handler {
                        handler(action, id, window, cx);
                    }
                })
        };
        h_flex()
            .size_full()
            .gap_1()
            .px_1()
            .child(button(RowAction::Edit, "Edit"))
            .child(button(RowAction::Delete, "Delete"))
    }
}

impl TableDelegate for GridDelegate {
    fn columns_count(&self, _: &App) -> usize {
        self.grid.columns.len() + usize::from(self.on_row_action.is_some())
    }

    fn rows_count(&self, _: &App) -> usize {
        self.grid.rows.len()
    }

    fn column(&self, col_ix: usize, _: &App) -> Column {
        let Some(column) = self.grid.columns.get(col_ix) else {
            return Column::new("actions", "").width(px(ACTIONS_WIDTH)).p_0();
        };
        Column::new(
            SharedString::from(format!("col-{col_ix}")),
            column.name.clone(),
        )
        .width(px(f32::from(column.width)))
        .p_0()
        .when(column.align == Align::Right, Column::text_right)
        .when(column.sticky, Column::fixed_left)
    }

    fn render_th(
        &mut self,
        col_ix: usize,
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let column = self.grid.columns.get(col_ix);
        let name = column.map(|c| c.name.clone()).unwrap_or_default();
        let right = column.is_some_and(|c| c.align == Align::Right);
        let handler = self
            .on_header_click
            .clone()
            .filter(|_| !self.is_actions_column(col_ix));
        h_flex()
            .id(("th", col_ix))
            .size_full()
            .px_2()
            .font_weight(FontWeight::BOLD)
            .when(right, gpui_kit::Styled::justify_end)
            .child(name)
            .when_some(handler, |th, handler| {
                th.cursor_pointer()
                    .on_click(move |_, window, cx| handler(col_ix, window, cx))
            })
    }

    fn render_td(
        &mut self,
        row_ix: usize,
        col_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        if self.is_actions_column(col_ix) {
            return self.render_actions(row_ix).into_any_element();
        }
        let right = self
            .grid
            .columns
            .get(col_ix)
            .is_some_and(|c| c.align == Align::Right);
        let cell = self
            .grid
            .rows
            .get(row_ix)
            .and_then(|row| row.cells.get(col_ix));
        let palette = active_palette(cx);
        let low = cell.is_some_and(|c| c.low);
        let colors = if low {
            Some(cell_colors(&palette, ColorRole::Bad))
        } else {
            cell.and_then(|c| c.tone)
                .and_then(|tone| tone_background(tone, &palette))
        };
        h_flex()
            .size_full()
            .px_2()
            .overflow_hidden()
            .whitespace_nowrap()
            .when(right, gpui_kit::Styled::justify_end)
            .when_some(colors, paint_cell)
            .when(low, |cell| cell.font_weight(FontWeight::BOLD))
            .child(cell.map(|c| c.text.clone()).unwrap_or_default())
            .into_any_element()
    }

    fn cell_text(&self, row_ix: usize, col_ix: usize, _: &App) -> String {
        self.grid
            .rows
            .get(row_ix)
            .and_then(|row| row.cells.get(col_ix))
            .map(|c| c.text.clone())
            .unwrap_or_default()
    }
}
