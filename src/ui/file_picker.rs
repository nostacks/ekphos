use ratatui::{
    layout::Rect,
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::Paragraph,
    Frame,
};

use super::panel::{dialog_block, dialog_list_rail_area, dialog_surface, prepare_modal_dialog};
use crate::app::{SearchPickerMode, SearchPickerState};
use crate::config::{StyleMode, Theme};
use crate::keybindings::{AppCommand, Keymap};

const POPUP_MAX_WIDTH: u16 = 80;
const POPUP_MAX_WIDTH_WITH_PREVIEW: u16 = 110;
const POPUP_MAX_VISIBLE_ITEMS: usize = 10;
const POPUP_MAX_VISIBLE_ITEMS_CONTENT: usize = 18;
const POPUP_MIN_CONTENT_HEIGHT: usize = 3;
const POPUP_MIN_CONTENT_HEIGHT_WITH_PREVIEW: usize = 17;

pub struct SearchPickerView<'a> {
    pub theme: &'a Theme,
    pub style: StyleMode,
    pub keymap: &'a Keymap,
    pub picker: &'a SearchPickerState,
    pub has_locked_encrypted: bool,
}

pub struct SearchPickerRender {
    pub area: Rect,
    pub results_area: Rect,
}

pub fn render_search_picker(f: &mut Frame, view: SearchPickerView<'_>) -> Option<SearchPickerRender> {
    let SearchPickerState::Open { mode, query, file_results, content_results, hydrated_content_results, content_preview, selected_index, scroll_offset, search_in_progress, .. } = view.picker else {
        return None;
    };
    let theme = view.theme;
    let area = f.area();
    let has_preview = *mode == SearchPickerMode::Content;
    let base_width = if has_preview { POPUP_MAX_WIDTH_WITH_PREVIEW } else { POPUP_MAX_WIDTH };
    let popup_width = base_width.min((area.width as f32 * 0.9) as u16).min(area.width.saturating_sub(4));
    let list_width = if has_preview { (popup_width / 2).min(60) } else { popup_width };
    let (results_len, content_height) = match mode {
        SearchPickerMode::Files => {
            let visible_items = file_results.len().min(POPUP_MAX_VISIBLE_ITEMS);
            let height: usize = file_results.iter().skip(*scroll_offset).take(visible_items).map(|r| if r.folder_hint.is_some() { 2 } else { 1 }).sum();
            (file_results.len(), height.max(POPUP_MIN_CONTENT_HEIGHT))
        }
        SearchPickerMode::Content => (content_results.len(), POPUP_MIN_CONTENT_HEIGHT_WITH_PREVIEW),
    };
    let popup_height = (content_height as u16 + 8).min(area.height.saturating_sub(4));
    let popup_x = (area.width.saturating_sub(popup_width)) / 2;
    let popup_y = (area.height.saturating_sub(popup_height)) / 2;
    let popup_area = Rect::new(popup_x, popup_y, popup_width, popup_height);
    let card_area = prepare_modal_dialog(f, view.style, theme, popup_area, true);
    let surface = dialog_surface(view.style, theme, theme.background_secondary);
    let mut count_text = if results_len == 0 {
        if *search_in_progress {
            " ... ".to_string()
        } else {
            " No matches ".to_string()
        }
    } else {
        format!(" {}/{} ", selected_index + 1, results_len)
    };
    if *mode == SearchPickerMode::Content && view.has_locked_encrypted {
        count_text = format!(" locked notes skipped  {}", count_text.trim_start());
    }
    let bottom_title = Line::from(Span::styled(count_text, Style::default().fg(theme.muted))).right_aligned();
    let popup_block = dialog_block(view.style, theme, Line::from(format!(" Search ({}) ", view.keymap.binding_label(AppCommand::OpenQuickSearch))), Some(bottom_title), theme.info, Some(theme.background_secondary), false);
    let inner_area = popup_block.inner(popup_area);
    f.render_widget(popup_block, popup_area);
    let placeholder = if *mode == SearchPickerMode::Files { "Search notes…" } else { "Search content…" };
    let input_line = if query.is_empty() { Line::from(Span::styled(placeholder, Style::default().fg(theme.muted))) } else { Line::from(vec![Span::styled(query.clone(), Style::default().fg(theme.foreground)), Span::styled("█", Style::default().fg(theme.primary))]) };
    let active_tab = Style::default().fg(theme.dialog.title).add_modifier(Modifier::BOLD);
    let inactive_tab = Style::default().fg(theme.muted);
    let files_style = if *mode == SearchPickerMode::Files { active_tab } else { inactive_tab };
    let content_style = if *mode == SearchPickerMode::Content { active_tab } else { inactive_tab };
    let header_lines = vec![Line::from(""), input_line, Line::from(""), Line::from(vec![Span::styled("Files", files_style), Span::raw("   "), Span::styled("Content", content_style)])];
    let header_height = header_lines.len() as u16;
    let header_area = Rect::new(inner_area.x, inner_area.y, inner_area.width, header_height);
    let header = Paragraph::new(header_lines).style(Style::default().bg(surface));
    f.render_widget(header, header_area);
    let results_area = Rect::new(inner_area.x, inner_area.y + header_height, inner_area.width, inner_area.height.saturating_sub(header_height));
    if has_preview {
        let (rail, list_pad_x) = dialog_list_rail_area(view.style, card_area, popup_area, inner_area, results_area.y, results_area.height);
        let list_w = list_width.saturating_sub(2).saturating_add(list_pad_x as u16).min(rail.width);
        let list_area = Rect::new(rail.x, rail.y, list_w, rail.height);
        let preview_x = inner_area.x.saturating_add(list_width).min(inner_area.right());
        let preview_area = Rect::new(preview_x, results_area.y, inner_area.right().saturating_sub(preview_x), results_area.height);
        let mut list_lines: Vec<Line> = Vec::new();
        if content_results.is_empty() {
            let empty_message = if *search_in_progress {
                "Searching..."
            } else if query.is_empty() {
                "Type to search content..."
            } else {
                "No matching content"
            };
            list_lines.push(Line::from(vec![Span::raw(" ".repeat(list_pad_x)), Span::styled(empty_message, Style::default().fg(theme.muted))]));
        } else {
            render_content_results_compact(&mut list_lines, hydrated_content_results, *selected_index, *scroll_offset, list_area.width, list_pad_x, theme, query);
        }
        let list = Paragraph::new(list_lines).style(Style::default().bg(surface));
        f.render_widget(list, list_area);
        render_preview(f, hydrated_content_results.iter().find(|entry| entry.result_index == *selected_index), content_preview.as_ref(), preview_area, query, theme, surface, *search_in_progress);
        Some(SearchPickerRender { area: card_area, results_area: list_area })
    } else {
        let (render_area, pad_x) = dialog_list_rail_area(view.style, card_area, popup_area, inner_area, results_area.y, results_area.height);
        let mut result_lines: Vec<Line> = Vec::new();
        let max_name_width = (render_area.width as usize).saturating_sub(pad_x * 2 + 2);
        match mode {
            SearchPickerMode::Files => {
                if file_results.is_empty() {
                    result_lines.push(Line::from(vec![Span::raw(" ".repeat(pad_x)), Span::styled(if query.is_empty() { "Type to search files..." } else { "No matching files" }, Style::default().fg(theme.muted))]));
                } else {
                    render_file_results(&mut result_lines, file_results, *selected_index, *scroll_offset, max_name_width, render_area.width, pad_x, theme);
                }
            }
            SearchPickerMode::Content => {
                if *search_in_progress {
                    result_lines.push(Line::from(vec![Span::raw(" ".repeat(pad_x)), Span::styled("Searching...", Style::default().fg(theme.muted))]));
                } else if content_results.is_empty() {
                    result_lines.push(Line::from(vec![Span::raw(" ".repeat(pad_x)), Span::styled(if query.is_empty() { "Type to search content..." } else { "No matching content" }, Style::default().fg(theme.muted))]));
                } else {
                    render_content_results(&mut result_lines, hydrated_content_results, *selected_index, *scroll_offset, max_name_width, render_area.width, pad_x, theme);
                }
            }
        }
        let results = Paragraph::new(result_lines).style(Style::default().bg(surface));
        f.render_widget(results, render_area);
        Some(SearchPickerRender { area: card_area, results_area: render_area })
    }
}
fn render_file_results(lines: &mut Vec<Line>, results: &[crate::app::FilePickerResult], selected_index: usize, scroll_offset: usize, max_name_width: usize, popup_width: u16, pad_x: usize, theme: &crate::config::Theme) {
    let sel_bg = theme.primary;
    let sel_fg = theme.background;
    let content_width = popup_width as usize;
    let pad = " ".repeat(pad_x);
    for (idx, result) in results.iter().enumerate().skip(scroll_offset).take(POPUP_MAX_VISIBLE_ITEMS) {
        let is_selected = idx == selected_index;
        let display_name = if result.display_name.chars().count() > max_name_width {
            let truncated: String = result.display_name.chars().take(max_name_width.saturating_sub(1)).collect();
            format!("{}…", truncated)
        } else {
            result.display_name.clone()
        };
        let style = if is_selected { Style::default().fg(sel_fg).bg(sel_bg).add_modifier(Modifier::BOLD) } else { Style::default().fg(theme.foreground) };
        if is_selected {
            let used_width = pad_x + display_name.chars().count();
            let padding_right = " ".repeat(content_width.saturating_sub(used_width));
            lines.push(Line::from(vec![Span::styled(pad.clone(), style), Span::styled(display_name, style), Span::styled(padding_right, style)]));
        } else {
            lines.push(Line::from(vec![Span::raw(pad.clone()), Span::styled(display_name, style)]));
        }
        if let Some(ref folder) = result.folder_hint {
            let hint_style = if is_selected { Style::default().fg(sel_fg).bg(sel_bg) } else { Style::default().fg(theme.muted) };
            let hint_prefix = " ".repeat(pad_x + 1);
            let hint_text = if folder.chars().count() > max_name_width.saturating_sub(2) {
                let truncated: String = folder.chars().take(max_name_width.saturating_sub(3)).collect();
                format!("{hint_prefix}{truncated}…")
            } else {
                format!("{hint_prefix}{folder}")
            };
            if is_selected {
                let padding_right = " ".repeat(content_width.saturating_sub(hint_text.chars().count()));
                lines.push(Line::from(vec![Span::styled(hint_text, hint_style), Span::styled(padding_right, Style::default().bg(sel_bg))]));
            } else {
                lines.push(Line::from(Span::styled(hint_text, hint_style)));
            }
        }
    }
}
fn render_content_results(lines: &mut Vec<Line>, results: &[crate::app::HydratedSearchResult], selected_index: usize, scroll_offset: usize, max_name_width: usize, popup_width: u16, pad_x: usize, theme: &crate::config::Theme) {
    let sel_bg = theme.primary;
    let sel_fg = theme.background;
    let content_width = popup_width as usize;
    let pad = " ".repeat(pad_x);
    for entry in results.iter().filter(|entry| entry.result_index >= scroll_offset).take(POPUP_MAX_VISIBLE_ITEMS_CONTENT) {
        let idx = entry.result_index;
        let result = &entry.result;
        let is_selected = idx == selected_index;
        let line_hint = format!(":L{}", result.line_number);
        let available_for_title = max_name_width.saturating_sub(line_hint.len() + 1);
        let display_name = if result.display_name.chars().count() > available_for_title {
            let truncated: String = result.display_name.chars().take(available_for_title.saturating_sub(1)).collect();
            format!("{}…", truncated)
        } else {
            result.display_name.clone()
        };
        let title_style = if is_selected { Style::default().fg(sel_fg).bg(sel_bg).add_modifier(Modifier::BOLD) } else { Style::default().fg(theme.foreground) };
        let line_hint_style = if is_selected { Style::default().fg(sel_fg).bg(sel_bg) } else { Style::default().fg(theme.muted) };
        let used_width = pad_x * 2 + display_name.chars().count() + line_hint.len();
        let padding = " ".repeat(content_width.saturating_sub(used_width));
        if is_selected {
            lines.push(Line::from(vec![Span::styled(pad.clone(), title_style), Span::styled(display_name, title_style), Span::styled(padding, title_style), Span::styled(line_hint, line_hint_style), Span::styled(pad.clone(), line_hint_style)]));
        } else {
            lines.push(Line::from(vec![Span::raw(pad.clone()), Span::styled(display_name, title_style), Span::raw(padding), Span::styled(line_hint, line_hint_style), Span::raw(pad.clone())]));
        }
        let matched_line = &result.matched_line;
        let match_start = result.match_start;
        let match_end = result.match_end;
        let max_line_width = max_name_width.saturating_sub(2);
        let line_chars: Vec<char> = matched_line.chars().collect();
        let (display_line, adj_start, adj_end) = if line_chars.len() > max_line_width {
            let truncated: String = line_chars.iter().take(max_line_width.saturating_sub(1)).collect();
            let adj_start = match_start.min(max_line_width.saturating_sub(1));
            let adj_end = match_end.min(max_line_width.saturating_sub(1));
            (format!("{}…", truncated), adj_start, adj_end)
        } else {
            (matched_line.clone(), match_start, match_end)
        };
        let match_style = if is_selected { Style::default().fg(theme.warning).bg(sel_bg).add_modifier(Modifier::BOLD) } else { Style::default().fg(theme.warning).add_modifier(Modifier::BOLD) };
        let normal_style = if is_selected { Style::default().fg(sel_fg).bg(sel_bg) } else { Style::default().fg(theme.muted) };
        let display_chars: Vec<char> = display_line.chars().collect();
        let before: String = display_chars.iter().take(adj_start).collect();
        let matched: String = display_chars.iter().skip(adj_start).take(adj_end.saturating_sub(adj_start)).collect();
        let after: String = display_chars.iter().skip(adj_end).collect();
        let sub_pad = " ".repeat(pad_x + 1);
        if is_selected {
            let used_width = pad_x + 1 + display_line.chars().count();
            let padding_right = " ".repeat(content_width.saturating_sub(used_width));
            lines.push(Line::from(vec![Span::styled(sub_pad, normal_style), Span::styled(before, normal_style), Span::styled(matched, match_style), Span::styled(after, normal_style), Span::styled(padding_right, normal_style)]));
        } else {
            lines.push(Line::from(vec![Span::raw(sub_pad), Span::styled(before, normal_style), Span::styled(matched, match_style), Span::styled(after, normal_style)]));
        }
        if let Some(ref folder) = result.folder_hint {
            let hint_style = if is_selected { Style::default().fg(sel_fg).bg(sel_bg) } else { Style::default().fg(theme.muted) };
            let hint_prefix = " ".repeat(pad_x + 1);
            let hint_text = if folder.chars().count() > max_name_width.saturating_sub(2) {
                let truncated: String = folder.chars().take(max_name_width.saturating_sub(3)).collect();
                format!("{hint_prefix}{truncated}…")
            } else {
                format!("{hint_prefix}{folder}")
            };
            if is_selected {
                let padding_right = " ".repeat(content_width.saturating_sub(hint_text.chars().count()));
                lines.push(Line::from(vec![Span::styled(hint_text, hint_style), Span::styled(padding_right, Style::default().bg(sel_bg))]));
            } else {
                lines.push(Line::from(Span::styled(hint_text, hint_style)));
            }
        }
    }
}

/// Compact content results for the left panel (single line per result)
/// Format: "L{num} → {matched line with highlighted query}"
fn render_content_results_compact(lines: &mut Vec<Line>, results: &[crate::app::HydratedSearchResult], selected_index: usize, scroll_offset: usize, area_width: u16, pad_x: usize, theme: &crate::config::Theme, query: &str) {
    let query_lower = query.to_lowercase();
    let sel_bg = theme.primary;
    let sel_fg = theme.background;
    let content_width = area_width as usize;
    let pad = " ".repeat(pad_x);
    for entry in results.iter().filter(|entry| entry.result_index >= scroll_offset).take(POPUP_MAX_VISIBLE_ITEMS_CONTENT) {
        let idx = entry.result_index;
        let result = &entry.result;
        let is_selected = idx == selected_index;
        let line_prefix = format!("L{} → ", result.line_number);
        let prefix_len = line_prefix.chars().count();
        let available_for_content = content_width.saturating_sub(prefix_len + pad_x + 1);
        let matched_line = result.matched_line.trim();
        let display_line: String = if matched_line.chars().count() > available_for_content {
            let truncated: String = matched_line.chars().take(available_for_content.saturating_sub(1)).collect();
            format!("{}…", truncated)
        } else {
            matched_line.to_string()
        };
        let prefix_style = if is_selected { Style::default().fg(sel_fg).bg(sel_bg) } else { Style::default().fg(theme.muted) };
        let normal_style = if is_selected { Style::default().fg(sel_fg).bg(sel_bg).add_modifier(Modifier::BOLD) } else { Style::default().fg(theme.foreground) };
        let highlight_style = if is_selected { Style::default().fg(theme.warning).bg(sel_bg).add_modifier(Modifier::BOLD) } else { Style::default().fg(theme.warning).add_modifier(Modifier::BOLD) };
        let mut spans = vec![Span::styled(pad.clone(), normal_style), Span::styled(line_prefix, prefix_style)];
        if !query_lower.is_empty() {
            let line_lower = display_line.to_lowercase();
            let line_chars: Vec<char> = display_line.chars().collect();
            let line_chars_len = line_chars.len();
            let mut last_end = 0;
            let mut search_start = 0;
            while let Some(byte_pos) = line_lower.get(search_start..).and_then(|s| s.find(&query_lower)) {
                let match_byte_start = search_start + byte_pos;
                let match_char_start = line_lower.get(..match_byte_start).map(|s| s.chars().count()).unwrap_or(0);
                let match_char_end = match_char_start + query_lower.chars().count();
                let safe_char_start = match_char_start.min(line_chars_len);
                let safe_char_end = match_char_end.min(line_chars_len);
                if safe_char_start > last_end && last_end < line_chars_len {
                    let before: String = line_chars[last_end..safe_char_start.min(line_chars_len)].iter().collect();
                    spans.push(Span::styled(before, normal_style));
                }
                if safe_char_start < line_chars_len {
                    let matched: String = line_chars[safe_char_start..safe_char_end].iter().collect();
                    spans.push(Span::styled(matched, highlight_style));
                }
                last_end = safe_char_end;
                search_start = match_byte_start.saturating_add(query_lower.len());
                if search_start >= line_lower.len() {
                    break;
                }
            }
            if last_end < line_chars_len {
                let after: String = line_chars[last_end..].iter().collect();
                spans.push(Span::styled(after, normal_style));
            }
        } else {
            spans.push(Span::styled(display_line.clone(), normal_style));
        }
        let used_width: usize = spans.iter().map(|s| s.content.chars().count()).sum();
        let padding_needed = content_width.saturating_sub(used_width);
        if padding_needed > 0 {
            spans.push(Span::styled(" ".repeat(padding_needed), normal_style));
        }
        lines.push(Line::from(spans));
    }
}

/// Render preview panel showing context around the selected match
fn render_preview(f: &mut Frame, selected: Option<&crate::app::HydratedSearchResult>, preview: Option<&crate::app::ContentSearchPreview>, area: Rect, query: &str, theme: &crate::config::Theme, surface: Color, search_in_progress: bool) {
    let header_height = 2u16;
    if area.height <= header_height {
        return;
    }
    let header_area = Rect { x: area.x, y: area.y, width: area.width, height: header_height };
    let content_area = Rect { x: area.x, y: area.y + header_height, width: area.width, height: area.height - header_height };
    let query_lower = query.to_lowercase();
    if let Some(result) = selected.map(|entry| &entry.result) {
        let match_line = result.line_number.saturating_sub(1); // Convert to 0-indexed
        let file_header = if let Some(ref folder) = result.folder_hint { format!("{}/{}", folder, result.display_name) } else { result.display_name.clone() };
        let max_header_width = (area.width as usize).saturating_sub(2);
        let display_header: String = if file_header.chars().count() > max_header_width {
            let truncated: String = file_header.chars().take(max_header_width.saturating_sub(1)).collect();
            format!("{}…", truncated)
        } else {
            file_header
        };
        let header_lines = vec![Line::from(vec![Span::styled(" ", Style::default()), Span::styled(display_header, Style::default().fg(theme.primary).add_modifier(Modifier::BOLD))]), Line::from(Span::styled(" ".repeat(area.width as usize), Style::default().fg(theme.muted)))];
        let header = Paragraph::new(header_lines).style(Style::default().bg(surface));
        f.render_widget(header, header_area);
        let mut content_lines: Vec<Line> = Vec::new();
        let mut match_display_line: usize = 0;
        if let Some(preview) = preview {
            let prefix_width = 7; // "  42 │ " = 7 chars
            let content_width = (area.width as usize).saturating_sub(prefix_width);
            for (offset, line_content) in preview.lines.iter().enumerate() {
                let line_num = preview.start_line + offset;
                let display_line_num = line_num + 1; // 1-indexed for display
                let is_match_line = line_num == match_line;
                if is_match_line {
                    match_display_line = content_lines.len();
                }
                let line_num_style = if is_match_line { Style::default().fg(theme.primary).add_modifier(Modifier::BOLD) } else { Style::default().fg(theme.muted) };
                let normal_style = Style::default().fg(theme.foreground);
                let highlight_style = Style::default().fg(theme.warning).add_modifier(Modifier::BOLD);
                let wrapped_segments = wrap_line(line_content, content_width);
                for (seg_idx, segment) in wrapped_segments.iter().enumerate() {
                    let prefix = if seg_idx == 0 { format!("{:>4} │ ", display_line_num) } else { "     │ ".to_string() };
                    let mut spans = vec![Span::styled(prefix, line_num_style)];
                    if !query_lower.is_empty() {
                        let seg_lower = segment.to_lowercase();
                        let seg_chars: Vec<char> = segment.chars().collect();
                        let seg_chars_len = seg_chars.len();
                        let mut last_end = 0;
                        let mut search_start = 0;
                        while let Some(byte_pos) = seg_lower.get(search_start..).and_then(|s| s.find(&query_lower)) {
                            let match_byte_start = search_start + byte_pos;
                            let match_char_start = seg_lower.get(..match_byte_start).map(|s| s.chars().count()).unwrap_or(0);
                            let match_char_end = match_char_start + query_lower.chars().count();
                            let safe_char_start = match_char_start.min(seg_chars_len);
                            let safe_char_end = match_char_end.min(seg_chars_len);
                            if safe_char_start > last_end && last_end < seg_chars_len {
                                let before: String = seg_chars[last_end..safe_char_start.min(seg_chars_len)].iter().collect();
                                spans.push(Span::styled(before, normal_style));
                            }
                            if safe_char_start < seg_chars_len {
                                let matched: String = seg_chars[safe_char_start..safe_char_end].iter().collect();
                                spans.push(Span::styled(matched, highlight_style));
                            }
                            last_end = safe_char_end;
                            search_start = match_byte_start.saturating_add(query_lower.len());
                            if search_start >= seg_lower.len() {
                                break;
                            }
                        }
                        if last_end < seg_chars_len {
                            let after: String = seg_chars[last_end..].iter().collect();
                            spans.push(Span::styled(after, normal_style));
                        }
                    } else {
                        spans.push(Span::styled(segment.clone(), normal_style));
                    }
                    content_lines.push(Line::from(spans));
                }
            }
        }
        if content_lines.is_empty() {
            content_lines.push(Line::from(Span::styled(" No preview available", Style::default().fg(theme.muted))));
        }
        let visible_height = content_area.height as usize;
        let target_position = visible_height / 3;
        let scroll_offset = match_display_line.saturating_sub(target_position);
        let content = Paragraph::new(content_lines).style(Style::default().bg(surface)).scroll((scroll_offset as u16, 0));
        f.render_widget(content, content_area);
    } else {
        let empty_message = if search_in_progress {
            " Searching..."
        } else if query.is_empty() {
            " Type to search content..."
        } else {
            " No matching content"
        };
        let header_area = Rect { x: area.x, y: area.y, width: area.width, height: 2.min(area.height) };
        let content_area = Rect { x: area.x, y: area.y + header_area.height, width: area.width, height: area.height.saturating_sub(header_area.height) };
        let header_lines = vec![Line::from(Span::styled(" Preview", Style::default().fg(theme.muted))), Line::from(Span::styled(" ".repeat(area.width as usize), Style::default().fg(theme.muted)))];
        let header = Paragraph::new(header_lines).style(Style::default().bg(surface));
        f.render_widget(header, header_area);
        let empty_lines = vec![Line::from(Span::styled(empty_message, Style::default().fg(theme.muted)))];
        let empty = Paragraph::new(empty_lines).style(Style::default().bg(surface));
        f.render_widget(empty, content_area);
    }
}

/// Wrap a line of text into segments that fit within max_width (character count)
fn wrap_line(line: &str, max_width: usize) -> Vec<String> {
    if max_width == 0 {
        return vec![line.to_string()];
    }
    let chars: Vec<char> = line.chars().collect();
    if chars.len() <= max_width {
        return vec![line.to_string()];
    }
    let mut segments = Vec::new();
    let mut start = 0;
    while start < chars.len() {
        let end = (start + max_width).min(chars.len());
        let segment: String = chars[start..end].iter().collect();
        segments.push(segment);
        start = end;
    }
    if segments.is_empty() {
        segments.push(line.to_string());
    }
    segments
}
