use ratatui::{
    layout::Rect,
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Borders, Clear, Padding},
    Frame,
};

use crate::config::{StyleMode, Theme};
use crate::highlight::is_light_color;
pub use crate::panel::{panel_surface, PanelFrame, SurfaceKind};

pub fn full_view_block(style: StyleMode, theme: &Theme, title: Line<'static>) -> Block<'static> {
    let block = Block::default().title(title).style(Style::default().bg(theme.dialog.background));
    match style {
        StyleMode::Outlined => block.borders(Borders::ALL).border_style(Style::default().fg(theme.dialog.border)),
        StyleMode::Flat => block.padding(Padding::horizontal(1)),
    }
}

pub fn full_view_inner(style: StyleMode, area: Rect) -> Rect {
    Rect::new(area.x.saturating_add(1), area.y.saturating_add(1), area.width.saturating_sub(2), area.height.saturating_sub(1 + style.bottom_inset()))
}

pub fn flat_dialog_surface(theme: &Theme) -> Color {
    if is_light_color(theme.background) {
        return theme.dialog.background;
    }
    match (theme.dialog.background, theme.flat.surface_raised) {
        (Color::Rgb(dr, dg, db), Color::Rgb(rr, rg, rb)) => {
            let lifted = blend_rgb((dr, dg, db), (rr, rg, rb), 115);
            if lifted == Color::Rgb(dr, dg, db) {
                Color::Rgb(dr.saturating_add(10), dg.saturating_add(10), db.saturating_add(10))
            } else {
                lifted
            }
        }
        _ => theme.dialog.background,
    }
}

pub fn dialog_surface(style: StyleMode, theme: &Theme, outlined_bg: Color) -> Color {
    match style {
        StyleMode::Outlined => outlined_bg,
        StyleMode::Flat => flat_dialog_surface(theme),
    }
}

pub fn flat_input_surface(theme: &Theme) -> Color {
    if is_light_color(theme.background) {
        theme.flat.content_bg
    } else {
        theme.flat.surface_raised
    }
}

pub fn dim_backdrop(f: &mut Frame, theme: &Theme) {
    let light = is_light_color(theme.background);
    let bg_scale: u16 = if light { 184 } else { 92 };
    let fg_fade: u16 = if light { 138 } else { 172 };
    let fallback_bg = match theme.background {
        Color::Rgb(r, g, b) => Some(scale_rgb_tuple((r, g, b), bg_scale)),
        _ => None,
    };
    let area = f.area();
    let buf = f.buffer_mut();
    for y in area.y..area.bottom() {
        for x in area.x..area.right() {
            let Some(cell) = buf.cell_mut((x, y)) else { continue };
            let mut non_rgb = false;
            let dimmed_bg = match cell.bg {
                Color::Rgb(r, g, b) => {
                    let dimmed = scale_rgb_tuple((r, g, b), bg_scale);
                    cell.set_bg(Color::Rgb(dimmed.0, dimmed.1, dimmed.2));
                    Some(dimmed)
                }
                _ => {
                    non_rgb = true;
                    fallback_bg
                }
            };
            match (cell.fg, dimmed_bg) {
                (Color::Rgb(r, g, b), Some(target)) => {
                    cell.set_fg(blend_rgb((r, g, b), target, fg_fade));
                }
                _ => {
                    non_rgb = true;
                }
            }
            if non_rgb {
                cell.modifier.insert(Modifier::DIM);
            }
        }
    }
}

pub fn flat_dialog_card_area(frame_area: Rect, dialog_area: Rect, has_bottom_title: bool) -> Rect {
    const PAD_X: u16 = 2;
    const PAD_TOP: u16 = 1;
    let pad_bottom = u16::from(has_bottom_title);
    let left = dialog_area.x.saturating_sub(PAD_X).max(frame_area.x);
    let top = dialog_area.y.saturating_sub(PAD_TOP).max(frame_area.y);
    let right = dialog_area.right().saturating_add(PAD_X).min(frame_area.right());
    let bottom = dialog_area.bottom().saturating_add(pad_bottom).min(frame_area.bottom());
    Rect::new(left, top, right.saturating_sub(left), bottom.saturating_sub(top))
}

pub fn prepare_modal_dialog(f: &mut Frame, style: StyleMode, theme: &Theme, dialog_area: Rect, has_bottom_title: bool) -> Rect {
    if !style.is_flat() {
        f.render_widget(Clear, dialog_area);
        return dialog_area;
    }
    dim_backdrop(f, theme);
    let card_area = flat_dialog_card_area(f.area(), dialog_area, has_bottom_title);
    f.render_widget(Clear, card_area);
    f.render_widget(Block::default().style(Style::default().bg(flat_dialog_surface(theme))), card_area);
    card_area
}

pub fn dialog_list_rail_area(style: StyleMode, card_area: Rect, dialog_area: Rect, inner: Rect, y: u16, height: u16) -> (Rect, usize) {
    let (rail_x, rail_right) = match style {
        StyleMode::Flat => (card_area.x.saturating_add(1).min(inner.x), card_area.right().saturating_sub(1).max(inner.right())),
        StyleMode::Outlined => (dialog_area.x.saturating_add(2).min(inner.x), dialog_area.right().saturating_sub(2).max(inner.right())),
    };
    let rail = Rect::new(rail_x, y, rail_right.saturating_sub(rail_x), height);
    let pad_x = usize::from(inner.x.saturating_sub(rail.x));
    (rail, pad_x)
}

pub fn dialog_block(style: StyleMode, theme: &Theme, title: Line<'static>, title_bottom: Option<Line<'static>>, accent: Color, outlined_bg: Option<Color>, rounded: bool) -> Block<'static> {
    let title_color = if accent == theme.error || accent == theme.warning { accent } else { theme.foreground };
    let styled_title = style_dialog_header_title(title, title_color);
    let esc_title = Line::from(Span::styled(" esc ", Style::default().fg(theme.muted))).right_aligned();
    match style {
        StyleMode::Outlined => {
            let mut block = Block::default()
                .title(styled_title)
                .title(esc_title)
                .borders(Borders::ALL)
                .border_style(Style::default().fg(accent))
                .padding(Padding::horizontal(2));
            if rounded {
                block = block.border_type(BorderType::Rounded);
            }
            if let Some(bottom) = title_bottom {
                block = block.title_bottom(bottom);
            }
            if let Some(bg) = outlined_bg {
                block = block.style(Style::default().bg(bg));
            }
            block
        }
        StyleMode::Flat => {
            let padding = if title_bottom.is_some() { Padding::horizontal(1) } else { Padding::new(1, 1, 0, 1) };
            let mut block = Block::default()
                .title(styled_title)
                .title(esc_title)
                .padding(padding)
                .style(Style::default().bg(flat_dialog_surface(theme)));
            if let Some(bottom) = title_bottom {
                block = block.title_bottom(bottom);
            }
            block
        }
    }
}

pub fn popup_block(style: StyleMode, theme: &Theme, title: Option<Line<'static>>, title_bottom: Option<Line<'static>>, accent: Color, outlined_bg: Color, rounded: bool) -> Block<'static> {
    match style {
        StyleMode::Outlined => {
            let mut block = Block::default().borders(Borders::ALL).border_style(Style::default().fg(accent)).style(Style::default().bg(outlined_bg));
            if rounded {
                block = block.border_type(BorderType::Rounded);
            }
            if let Some(title) = title {
                block = block.title(title);
            }
            if let Some(bottom) = title_bottom {
                block = block.title_bottom(bottom);
            }
            block
        }
        StyleMode::Flat => {
            let top = u16::from(title.is_none());
            let bottom = u16::from(title_bottom.is_none());
            let mut block = Block::default().padding(Padding::new(1, 1, top, bottom)).style(Style::default().bg(theme.flat.surface_raised));
            if let Some(title) = title {
                block = block.title(style_flat_title(title, accent));
            }
            if let Some(bottom_title) = title_bottom {
                block = block.title_bottom(bottom_title);
            }
            block
        }
    }
}

fn style_dialog_header_title(title: Line<'static>, color: Color) -> Line<'static> {
    let text: String = title.spans.iter().map(|span| span.content.as_ref()).collect();
    Line::from(Span::styled(text, Style::default().fg(color).add_modifier(Modifier::BOLD)))
}

fn style_flat_title(title: Line<'static>, accent: Color) -> Line<'static> {
    if title.style == Style::default() && title.spans.iter().all(|span| span.style == Style::default()) {
        title.style(Style::default().fg(accent).add_modifier(Modifier::BOLD))
    } else {
        title
    }
}

fn scale_rgb_tuple((r, g, b): (u8, u8, u8), factor_255: u16) -> (u8, u8, u8) {
    (((u16::from(r) * factor_255) / 255) as u8, ((u16::from(g) * factor_255) / 255) as u8, ((u16::from(b) * factor_255) / 255) as u8)
}

pub(super) fn blend_rgb((r1, g1, b1): (u8, u8, u8), (r2, g2, b2): (u8, u8, u8), weight_255: u16) -> Color {
    let inv = 255 - weight_255;
    Color::Rgb(((u16::from(r1) * inv + u16::from(r2) * weight_255) / 255) as u8, ((u16::from(g1) * inv + u16::from(g2) * weight_255) / 255) as u8, ((u16::from(b1) * inv + u16::from(b2) * weight_255) / 255) as u8)
}

pub fn render_panel(f: &mut Frame, frame: &PanelFrame<'_>, area: Rect) -> Rect {
    if frame.style.is_flat() {
        if area.height == 0 {
            return Rect::default();
        }
        let bar_area = Rect::new(area.x, area.y, area.width, 1);
        if let Some(color) = frame.bar_color() {
            render_top_accent_bar(f, bar_area, color, frame.surface);
        } else if let Some(surface) = frame.surface {
            f.render_widget(Block::default().style(Style::default().bg(surface)), bar_area);
        }
        let body_area = Rect::new(area.x, area.y.saturating_add(1), area.width, area.height.saturating_sub(1));
        let block = frame.block();
        let inner = block.inner(body_area);
        f.render_widget(block, body_area);
        return inner;
    }
    let block = frame.block();
    let inner = block.inner(area);
    f.render_widget(block, area);
    inner
}

pub fn render_top_accent_bar(f: &mut Frame, area: Rect, color: Color, surface: Option<Color>) {
    if area.height == 0 {
        return;
    }
    let buf = f.buffer_mut();
    let mut style = Style::default().fg(color);
    if let Some(bg) = surface {
        style = style.bg(bg);
    }
    for x in area.x..area.right() {
        if let Some(cell) = buf.cell_mut((x, area.y)) {
            cell.set_symbol("▀");
            cell.set_style(style);
        }
    }
}

pub fn render_accent_bar(f: &mut Frame, area: Rect, color: Color, surface: Option<Color>) {
    let buf = f.buffer_mut();
    let mut style = Style::default().fg(color);
    if let Some(bg) = surface {
        style = style.bg(bg);
    }
    for y in area.y..area.bottom() {
        if let Some(cell) = buf.cell_mut((area.x, y)) {
            cell.set_symbol("▌");
            cell.set_style(style);
        }
    }
}
