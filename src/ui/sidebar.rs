use ratatui::{
    layout::{Alignment, Constraint, Direction, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, List, ListItem, ListState, Paragraph},
    Frame,
};

use super::panel::{flat_input_surface, panel_surface, render_panel, PanelFrame, SurfaceKind};
use super::tree_guides::{plain_indents, tree_guides};
use crate::app::{CutItem, EncryptionState, Focus, Mode, SearchState, SidebarItemKind, VaultState};
use crate::config::{Config, Theme};

pub struct SidebarView<'a> {
    pub theme: &'a Theme,
    pub config: &'a Config,
    pub vault: &'a VaultState,
    pub search: &'a SearchState,
    pub encryption: &'a EncryptionState,
    pub focus: Focus,
    pub mode: Mode,
    pub minimized: bool,
}

pub fn render_sidebar(f: &mut Frame, view: SidebarView<'_>, area: Rect) -> Rect {
    if area.width == 0 || area.height == 0 {
        return Rect::default();
    }
    let theme = view.theme;
    let sidebar_theme = &theme.sidebar;
    if view.minimized {
        render_collapsed_sidebar(f, &view, area);
        return Rect::default();
    }
    let style = view.config.style;
    let is_searching = view.search.search_active && !view.search.search_query.is_empty();
    let search_color = if view.search.search_active {
        let has_query = !view.search.search_query.is_empty();
        let has_results = !view.search.search_matched_notes.is_empty();
        if has_query && !has_results {
            theme.error
        } else if has_query && has_results {
            theme.success
        } else {
            theme.warning
        }
    } else {
        theme.primary
    };
    let (search_area, list_area) = if view.search.search_active && !style.is_flat() {
        let chunks = Layout::default().direction(Direction::Vertical).constraints([Constraint::Length(3), Constraint::Min(0)]).split(area);
        (Some(chunks[0]), chunks[1])
    } else {
        (None, area)
    };
    if let Some(search_area) = search_area {
        let search_line = Line::from(vec![Span::styled("/", Style::default().fg(theme.foreground)), Span::styled(&view.search.search_query, Style::default().fg(theme.foreground)), Span::styled("_", Style::default().fg(search_color))]);
        let search_block = Block::default().borders(Borders::ALL).border_style(Style::default().fg(search_color)).title(" Search ");
        f.render_widget(Paragraph::new(search_line).block(search_block), search_area);
    }
    let guide_style = Style::default().fg(theme.muted);
    let tree_lines = view.config.show_tree_lines;
    let depths: Vec<usize> = view.vault.sidebar_items.iter().map(|item| item.depth).collect();
    let guides = if tree_lines { tree_guides(&depths) } else { plain_indents(&depths) };
    let items: Vec<ListItem> = view
        .vault
        .sidebar_items
        .iter()
        .zip(guides)
        .enumerate()
        .map(|(idx, (item, guide))| {
            let is_selected = idx == view.vault.selected_sidebar_index;
            let is_cut = match (&view.vault.cut_buffer, &item.kind) {
                (Some(CutItem::Note { source_path, .. }), SidebarItemKind::Note { note_id }) => view.vault.note_by_id(*note_id).and_then(|note| note.file_path.as_ref()).map(|path| path == source_path).unwrap_or(false),
                (Some(CutItem::Folder { source_path, .. }), SidebarItemKind::Folder(folder)) => &folder.path == source_path,
                _ => false,
            };
            let (icon, icon_color_override, mut style) = match &item.kind {
                SidebarItemKind::Folder(folder) => {
                    let icon = if folder.expanded { Some("▼ ") } else { Some("▶ ") };
                    let folder_color = if folder.expanded { sidebar_theme.folder_expanded } else { sidebar_theme.folder };
                    let style = if is_selected { Style::default().fg(folder_color).add_modifier(Modifier::BOLD) } else { Style::default().fg(folder_color) };
                    (icon, None, style)
                }
                SidebarItemKind::Note { note_id } => {
                    let note = view.vault.note_by_id(*note_id);
                    let encrypted = note.is_some_and(|note| note.encrypted);
                    let unlocked = encrypted && !view.encryption.mismatch_notes.contains(note_id) && (view.encryption.note_passphrases.contains_key(note_id) || view.encryption.session_passphrase.is_some());
                    let enc_color = if unlocked { theme.success } else { theme.warning };
                    let (icon, icon_color) = match note.map(|note| note.kind) {
                        Some(crate::vault::VaultFileKind::Base) => (Some("▦ "), encrypted.then_some(enc_color)),
                        Some(crate::vault::VaultFileKind::Canvas) => (Some("◇ "), encrypted.then_some(enc_color)),
                        Some(crate::vault::VaultFileKind::Markdown) if encrypted => (Some("◈ "), Some(enc_color)),
                        Some(crate::vault::VaultFileKind::Markdown) | None => (None, None),
                    };
                    let is_match = is_searching && view.vault.note_position(*note_id).is_some_and(|index| view.search.search_matched_notes.contains(&index));
                    let style = if is_selected {
                        Style::default().fg(sidebar_theme.item_selected).add_modifier(Modifier::BOLD)
                    } else if is_match {
                        Style::default().fg(theme.success).add_modifier(Modifier::BOLD)
                    } else {
                        Style::default().fg(sidebar_theme.item)
                    };
                    (icon, icon_color, style)
                }
            };
            if is_cut {
                style = style.add_modifier(Modifier::DIM | Modifier::ITALIC);
            }
            let display_name = match item.kind {
                SidebarItemKind::Note { note_id } => view.vault.note_by_id(note_id).map(|note| note.title.as_str()).unwrap_or(""),
                SidebarItemKind::Folder(_) => item.display_name.as_str(),
            };
            let icon = match icon {
                Some(icon) => {
                    let icon_style = icon_color_override.map_or(style, |color| {
                        let base = Style::default().fg(color);
                        if is_selected {
                            base.add_modifier(Modifier::BOLD)
                        } else {
                            base
                        }
                    });
                    Span::styled(icon, icon_style)
                }
                None if tree_lines && item.depth > 0 => Span::styled("─ ", guide_style),
                None => Span::raw("  "),
            };
            ListItem::new(Line::from(vec![Span::styled(guide, guide_style), icon, Span::styled(display_name, style)]))
        })
        .collect();
    let focused = view.focus == Focus::Sidebar && view.mode == Mode::Normal;
    let list_label = if is_searching {
        let match_count = view.search.search_matched_notes.len();
        let total_count = view.vault.notes.len();
        format!(" Found {}/{} ", match_count, total_count)
    } else {
        let note_count = view.vault.sidebar_items.iter().filter(|item| matches!(item.kind, SidebarItemKind::Note { .. })).count();
        format!(" Notes ({}) [{}] ", note_count, view.vault.sort_mode.label())
    };
    let (panel_title, panel_accent) = if style.is_flat() && view.search.search_active { (" Search ".to_string(), search_color) } else { (list_label.clone(), theme.primary) };
    let frame = PanelFrame { style, theme, title: panel_title, focused, accent: panel_accent, surface: panel_surface(view.config, theme, SurfaceKind::Side) };
    let inner = render_panel(f, &frame, list_area);
    let (items_area, hit_area) = if style.is_flat() && view.search.search_active {
        let sections = Layout::default().direction(Direction::Vertical).constraints([Constraint::Length(3), Constraint::Length(1), Constraint::Length(1), Constraint::Length(1), Constraint::Min(0)]).split(inner);
        let input_bg = flat_input_surface(theme);
        let input_style = Style::default().bg(input_bg);
        let search_line = Line::from(vec![Span::styled(" /", Style::default().fg(theme.muted).bg(input_bg)), Span::styled(&view.search.search_query, Style::default().fg(theme.foreground).bg(input_bg)), Span::styled("_", Style::default().fg(search_color).bg(input_bg))]);
        let input_lines = vec![Line::default(), search_line, Line::default()];
        f.render_widget(Paragraph::new(input_lines).style(input_style), sections[0]);
        let heading = Line::from(Span::styled(list_label.trim().to_string(), Style::default().fg(theme.muted)));
        f.render_widget(Paragraph::new(heading), sections[2]);
        let hit_y = sections[4].y.saturating_sub(style.top_inset());
        let hit_area = Rect::new(list_area.x, hit_y, list_area.width, list_area.bottom().saturating_sub(hit_y));
        (sections[4], hit_area)
    } else {
        (inner, list_area)
    };
    let sidebar = List::new(items).highlight_style(Style::default().bg(theme.selection).add_modifier(Modifier::BOLD)).highlight_symbol("");
    let mut list_state = ListState::default();
    list_state.select(Some(view.vault.selected_sidebar_index));
    f.render_stateful_widget(sidebar, items_area, &mut list_state);
    hit_area
}
fn render_collapsed_sidebar(f: &mut Frame, view: &SidebarView<'_>, area: Rect) {
    let theme = view.theme;
    let style = view.config.style;
    let focused = view.focus == Focus::Sidebar && view.mode == Mode::Normal;
    let note_count = view.vault.sidebar_items.iter().filter(|item| matches!(item.kind, SidebarItemKind::Note { .. })).count();
    let frame = PanelFrame { style, theme, title: String::new(), focused, accent: theme.primary, surface: panel_surface(view.config, theme, SurfaceKind::Side) };
    let inner = render_panel(f, &frame, area);
    let mut lines: Vec<Line> = Vec::new();
    let padding_top = (inner.height as usize).saturating_sub(2) / 2;
    for _ in 0..padding_top {
        lines.push(Line::from(""));
    }
    lines.push(Line::from(Span::styled("≡", Style::default().fg(theme.info))));
    lines.push(Line::from(Span::styled(note_count.to_string(), Style::default().fg(theme.foreground))));
    f.render_widget(Paragraph::new(lines).alignment(Alignment::Center), inner);
}
