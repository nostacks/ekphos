use std::path::Path;

use ratatui::{
    layout::{Alignment, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::Paragraph,
    Frame,
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::app::{App, VaultScanStatus};

pub fn render_loading_screen(f: &mut Frame, app: &App, status: VaultScanStatus) {
    let area = f.area();
    if area.width == 0 || area.height == 0 {
        return;
    }
    let theme = &app.state.theme;
    let label = match status.documents {
        0 => "Loading directory...".to_string(),
        1 => "Loading 1 note...".to_string(),
        count => format!("Loading {count} notes..."),
    };
    let status_line = Line::from(vec![
        Span::styled(format!("{} ", status.spinner), Style::default().fg(theme.primary).add_modifier(Modifier::BOLD)),
        Span::styled(label, Style::default().fg(theme.foreground)),
    ]);

    let mut lines = vec![status_line];
    if area.height >= 2 {
        let max_path_width = area.width.saturating_sub(4).max(1) as usize;
        let path_label = format_loading_path(&app.state.config.notes_path(), &app.state.config.notes_dir_label(), max_path_width);
        if !path_label.is_empty() {
            lines.push(Line::from(Span::styled(path_label, Style::default().fg(theme.muted))));
        }
    }
    if area.height >= 3 {
        if area.height >= 4 {
            lines.push(Line::from(""));
        }
        lines.push(Line::from(vec![
            Span::styled("Press ", Style::default().fg(theme.muted)),
            Span::styled("Esc", Style::default().fg(theme.foreground).add_modifier(Modifier::BOLD)),
            Span::styled(" to cancel", Style::default().fg(theme.muted)),
        ]));
    }

    let content_height = lines.len() as u16;
    let start_y = area.y + area.height.saturating_sub(content_height) / 2;
    let centered = Rect::new(area.x, start_y, area.width, content_height.min(area.height));
    f.render_widget(Paragraph::new(lines).alignment(Alignment::Center), centered);
}

fn format_loading_path(path: &Path, fallback_label: &str, max_width: usize) -> String {
    let path_str = path.to_string_lossy().to_string();
    let raw = if path_str.is_empty() {
        fallback_label.to_string()
    } else if let Some(home) = dirs::home_dir() {
        let home_str = home.to_string_lossy().to_string();
        if path_str == home_str {
            "~".to_string()
        } else if let Some(rest) = path_str.strip_prefix(&home_str).filter(|rest| rest.starts_with(std::path::MAIN_SEPARATOR)) {
            format!("~{rest}")
        } else {
            path_str
        }
    } else {
        path_str
    };
    truncate_left(&raw, max_width)
}

fn truncate_left(text: &str, max_width: usize) -> String {
    if max_width == 0 {
        return String::new();
    }
    if text.width() <= max_width {
        return text.to_string();
    }
    if max_width == 1 {
        return "…".to_string();
    }
    let budget = max_width - 1;
    let mut used = 0usize;
    let mut start = text.len();
    for (idx, ch) in text.char_indices().rev() {
        let width = ch.width().unwrap_or(0);
        if used + width > budget {
            break;
        }
        used += width;
        start = idx;
    }
    format!("…{}", &text[start..])
}
