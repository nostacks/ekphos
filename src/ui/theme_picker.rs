use ratatui::{
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph},
    Frame,
};

use crate::app::ThemePicker;
use crate::config::{Appearance, StyleMode, Theme};

const MAX_VISIBLE: usize = 12;
const MIN_WIDTH: u16 = 58;
const MAX_WIDTH: u16 = 60;
const TAG_WIDTH: usize = 8; // width of the widest tag ("official")

/// Centered theme selector modal. The highlighted theme is already applied to
/// the live UI (see `App::preview_selected_theme`), so this popup is just the
/// list of names; the rest of the screen *is* the preview.
pub struct ThemePickerView<'a> {
    pub theme: &'a Theme,
    pub picker: &'a ThemePicker,
    pub syntax_label: &'a str,
    pub mode: Option<Appearance>,
}

pub fn render_theme_picker(f: &mut Frame, view: ThemePickerView<'_>) -> Option<usize> {
    let picker = view.picker;
    let len = picker.themes.len();
    if len == 0 {
        return None;
    }
    let selected = picker.selected.min(len - 1);
    let visible = len.min(MAX_VISIBLE);
    let mut scroll = picker.scroll_offset;
    if selected < scroll {
        scroll = selected;
    } else if selected >= scroll + visible {
        scroll = selected + 1 - visible;
    }
    let theme = view.theme;
    let area = f.area();
    let longest = picker.themes.iter().map(|t| t.name.chars().count()).max().unwrap_or(0) as u16;
    let content_width = longest + 2 + 1 + TAG_WIDTH as u16 + 2;
    let popup_width = content_width.clamp(MIN_WIDTH, MAX_WIDTH).min(area.width.saturating_sub(4));
    let popup_height = (visible as u16 + 7).min(area.height.saturating_sub(4));
    let popup_x = (area.width.saturating_sub(popup_width)) / 2;
    let popup_y = (area.height.saturating_sub(popup_height)) / 2;
    let popup_area = Rect::new(popup_x, popup_y, popup_width, popup_height);
    f.render_widget(Clear, popup_area);
    let title = view.mode.map_or_else(|| " Themes ".to_string(), |mode| format!(" Theme for {} mode ", mode.label()));
    let block = Block::default()
        .title(Line::from(Span::styled(title, Style::default().fg(theme.dialog.title).add_modifier(Modifier::BOLD))))
        .title_bottom(Line::from(Span::styled(" ↑↓ theme · ←→ style · s syntax · ⏎ apply · esc cancel ", Style::default().fg(theme.muted))).right_aligned())
        .borders(Borders::ALL)
        .border_style(Style::default().fg(theme.dialog.border))
        .style(Style::default().bg(theme.dialog.background));
    f.render_widget(block, popup_area);
    let inner_w = popup_width.saturating_sub(2) as usize;
    let mut lines: Vec<Line> = Vec::with_capacity(visible + 4);
    lines.push(Line::from("")); // top padding
    lines.push(style_row(theme, picker.style));
    lines.push(syntax_row(theme, view.syntax_label));
    lines.push(Line::from(Span::styled("─".repeat(inner_w), Style::default().fg(theme.border))));
    for (row, entry) in picker.themes.iter().enumerate().skip(scroll).take(visible) {
        let is_sel = row == selected;
        let marker = if is_sel { "▶ " } else { "  " };
        let tag = if entry.bundled { "official" } else { "custom" };
        let used = marker.chars().count() + entry.name.chars().count() + tag.chars().count();
        let gap = inner_w.saturating_sub(used).max(1);
        let name_style = if is_sel { Style::default().fg(theme.dialog.title).add_modifier(Modifier::BOLD) } else { Style::default().fg(theme.dialog.text) };
        let tag_style = Style::default().fg(if entry.bundled { theme.info } else { theme.muted });
        let line_style = if is_sel { Style::default().bg(theme.selection) } else { Style::default() };
        let line = Line::from(vec![Span::styled(marker, Style::default().fg(theme.dialog.title)), Span::styled(entry.name.clone(), name_style), Span::raw(" ".repeat(gap)), Span::styled(tag, tag_style)]).style(line_style);
        lines.push(line);
    }
    lines.push(Line::from("")); // bottom padding
    let inner = Rect::new(popup_area.x + 1, popup_area.y + 1, popup_area.width.saturating_sub(2), popup_area.height.saturating_sub(2));
    f.render_widget(Paragraph::new(lines), inner);
    Some(scroll)
}

fn style_row(theme: &Theme, current: StyleMode) -> Line<'static> {
    let mut spans = vec![Span::styled("  Style  ", Style::default().fg(theme.dialog.text))];
    for mode in [StyleMode::Outlined, StyleMode::Flat] {
        let active = mode == current;
        let label = format!(" {} ", mode.display_name());
        let style = if active { Style::default().fg(theme.background).bg(theme.dialog.title).add_modifier(Modifier::BOLD) } else { Style::default().fg(theme.muted) };
        spans.push(Span::styled(label, style));
        spans.push(Span::raw(" "));
    }
    Line::from(spans)
}

fn syntax_row(theme: &Theme, label: &str) -> Line<'static> {
    let chip = Style::default().fg(theme.background).bg(theme.dialog.title).add_modifier(Modifier::BOLD);
    Line::from(vec![Span::styled("  Syntax ", Style::default().fg(theme.dialog.text)), Span::styled(format!(" {label} "), chip)])
}
