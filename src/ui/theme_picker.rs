use ratatui::{
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::Paragraph,
    Frame,
};

use super::panel::{dialog_block, dialog_list_rail_area, prepare_modal_dialog};
use crate::app::ThemePicker;
use crate::config::{Appearance, StyleMode, Theme};

const MAX_VISIBLE: usize = 12;
const MIN_WIDTH: u16 = 60;
const MAX_WIDTH: u16 = 64;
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
    let theme = view.theme;
    let area = f.area();
    const CHROME_ROWS: u16 = 9;
    let max_visible = (area.height.saturating_sub(CHROME_ROWS + 4) as usize).clamp(1, MAX_VISIBLE);
    let selected = picker.selected.min(len - 1);
    let visible = len.min(max_visible);
    let mut scroll = picker.scroll_offset;
    if selected < scroll {
        scroll = selected;
    } else if selected >= scroll + visible {
        scroll = selected + 1 - visible;
    }
    let longest = picker.themes.iter().map(|t| t.name.chars().count()).max().unwrap_or(0) as u16;
    let content_width = longest + 4 + 2 + TAG_WIDTH as u16 + 4;
    let popup_width = content_width.clamp(MIN_WIDTH, MAX_WIDTH).min(area.width.saturating_sub(4));
    let popup_height = (visible as u16 + CHROME_ROWS).min(area.height.saturating_sub(4));
    let popup_x = (area.width.saturating_sub(popup_width)) / 2;
    let popup_y = (area.height.saturating_sub(popup_height)) / 2;
    let popup_area = Rect::new(popup_x, popup_y, popup_width, popup_height);
    let card_area = prepare_modal_dialog(f, picker.style, theme, popup_area, true);
    let title = view.mode.map_or_else(|| " Themes ".to_string(), |mode| format!(" Theme for {} mode ", mode.label()));
    let footer = Line::from(Span::styled(" ↑↓ theme   ←→ style   s syntax   ⏎ apply ", Style::default().fg(theme.muted)));
    let block = dialog_block(
        picker.style,
        theme,
        Line::from(title),
        Some(footer),
        theme.dialog.border,
        Some(theme.dialog.background),
        false,
    );
    let inner = block.inner(popup_area);
    f.render_widget(block, popup_area);
    let inner_w = inner.width as usize;

    let section_style = Style::default().fg(theme.dialog.title).add_modifier(Modifier::BOLD);
    let mut header_lines: Vec<Line> = Vec::with_capacity(6);
    header_lines.push(Line::from(""));
    header_lines.push(Line::from(Span::styled("Appearance", section_style)));
    header_lines.push(style_row(theme, picker.style));
    header_lines.push(syntax_row(theme, view.syntax_label));
    header_lines.push(Line::from(""));
    if len > visible {
        let count = format!("{}/{}", selected + 1, len);
        let gap = inner_w.saturating_sub("Themes".len() + count.len()).max(1);
        header_lines.push(Line::from(vec![
            Span::styled("Themes", section_style),
            Span::raw(" ".repeat(gap)),
            Span::styled(count, Style::default().fg(theme.muted)),
        ]));
    } else {
        header_lines.push(Line::from(Span::styled("Themes", section_style)));
    }
    let header_height = (header_lines.len() as u16).min(inner.height);
    f.render_widget(Paragraph::new(header_lines), Rect::new(inner.x, inner.y, inner.width, header_height));

    let list_y = inner.y.saturating_add(header_height);
    let list_height = inner.bottom().saturating_sub(list_y).saturating_sub(1).min(visible as u16);
    let (rail_area, pad_x) = dialog_list_rail_area(picker.style, card_area, popup_area, inner, list_y, list_height);
    let pad = " ".repeat(pad_x);
    let mut list_lines: Vec<Line> = Vec::with_capacity(visible);
    for (row, entry) in picker.themes.iter().enumerate().skip(scroll).take(list_height as usize) {
        let is_sel = row == selected;
        let tag = if entry.bundled { "official" } else { "custom" };
        let used = pad_x * 2 + entry.name.chars().count() + tag.chars().count();
        let gap = (rail_area.width as usize).saturating_sub(used).max(1);
        if is_sel {
            let bar = Style::default().fg(theme.background).bg(theme.primary);
            list_lines.push(Line::from(vec![
                Span::styled(pad.clone(), bar),
                Span::styled(entry.name.clone(), bar.add_modifier(Modifier::BOLD)),
                Span::styled(" ".repeat(gap), bar),
                Span::styled(tag, bar),
                Span::styled(pad.clone(), bar),
            ]));
        } else {
            list_lines.push(Line::from(vec![
                Span::raw(pad.clone()),
                Span::styled(entry.name.clone(), Style::default().fg(theme.dialog.text)),
                Span::raw(" ".repeat(gap)),
                Span::styled(tag, Style::default().fg(theme.muted)),
                Span::raw(pad.clone()),
            ]));
        }
    }
    f.render_widget(Paragraph::new(list_lines), rail_area);
    Some(scroll)
}

fn style_row(theme: &Theme, current: StyleMode) -> Line<'static> {
    let mut spans = vec![Span::styled("Style   ", Style::default().fg(theme.muted))];
    for (idx, mode) in [StyleMode::Outlined, StyleMode::Flat].into_iter().enumerate() {
        if idx > 0 {
            spans.push(Span::raw("   "));
        }
        let active = mode == current;
        let style = if active { Style::default().fg(theme.primary).add_modifier(Modifier::BOLD) } else { Style::default().fg(theme.muted) };
        spans.push(Span::styled(mode.display_name(), style));
    }
    Line::from(spans)
}

fn syntax_row(theme: &Theme, label: &str) -> Line<'static> {
    Line::from(vec![
        Span::styled("Syntax  ", Style::default().fg(theme.muted)),
        Span::styled(label.to_string(), Style::default().fg(theme.dialog.text)),
    ])
}
