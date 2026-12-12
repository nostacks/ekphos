use ratatui::{
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Clear, Paragraph},
    Frame,
};

use super::panel::popup_block;
use crate::app::App;

const DIALOG_WIDTH: u16 = 35;
const DIALOG_HEIGHT: u16 = 3;

pub fn render_search_dialog(f: &mut Frame, app: &App, content_area: Rect) {
    if !app.search.buffer_search.active {
        return;
    }
    let theme = &app.state.theme;
    let dialog_x = content_area.x.saturating_add(content_area.width).saturating_sub(DIALOG_WIDTH + 1);
    let dialog_y = content_area.y + app.state.config.style.top_inset();
    let dialog_width = DIALOG_WIDTH.min(content_area.width.saturating_sub(2));
    let dialog_area = Rect::new(dialog_x, dialog_y, dialog_width, DIALOG_HEIGHT);
    if app.state.config.style.is_flat() {
        let frame_area = f.area();
        let left = dialog_area.x.saturating_sub(1).max(frame_area.x);
        let top = dialog_area.y.saturating_sub(1).max(frame_area.y);
        let right = dialog_area.right().saturating_add(1).min(frame_area.right());
        let bottom = dialog_area.bottom().saturating_add(1).min(frame_area.bottom());
        let card_area = Rect::new(left, top, right.saturating_sub(left), bottom.saturating_sub(top));
        f.render_widget(Clear, card_area);
        f.render_widget(Block::default().style(Style::default().bg(theme.flat.surface_raised)), card_area);
    } else {
        f.render_widget(Clear, dialog_area);
    }
    let query = &app.search.buffer_search.query;
    let cursor = "_";
    let match_count = app.search.buffer_search.matches.len();
    let current_idx = if match_count > 0 { app.search.buffer_search.current_match_index + 1 } else { 0 };
    let count_text = if match_count > 0 {
        format!("{}/{}", current_idx, match_count)
    } else if !query.is_empty() {
        "0".to_string()
    } else {
        String::new()
    };
    let available_width = (dialog_width as usize).saturating_sub(4 + count_text.len() + 2);
    let query_char_count = query.chars().count();
    let display_query = if query_char_count > available_width {
        let skip_count = query_char_count.saturating_sub(available_width);
        let truncated: String = query.chars().skip(skip_count).collect();
        format!("...{}", truncated)
    } else {
        query.clone()
    };
    let input_line = Line::from(vec![Span::styled(" ", Style::default()), Span::styled(&display_query, Style::default().fg(theme.search.input)), Span::styled(cursor, Style::default().fg(theme.primary).add_modifier(Modifier::SLOW_BLINK)), Span::styled(" ", Style::default())]);
    let hint_text = if count_text.is_empty() { " ↑↓/Tab: nav, Esc: close ".to_string() } else { format!(" {} ↑↓ ", count_text) };
    let border_color = if match_count > 0 {
        theme.success
    } else if !query.is_empty() {
        theme.error
    } else {
        theme.search.border
    };
    let block = popup_block(app.state.config.style, theme, Some(Line::from(" Find ")), Some(Line::from(Span::styled(hint_text, Style::default().fg(theme.search.match_count))).right_aligned()), border_color, theme.search.background, false);
    let dialog = Paragraph::new(vec![input_line]).block(block);
    f.render_widget(dialog, dialog_area);
}
