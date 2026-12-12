use std::ops::Range;
use std::time::Duration;

use ratatui::{buffer::Buffer, layout::Rect, style::Color};

use super::panel::blend_rgb;
use crate::config::Theme;
use crate::highlight::is_light_color;

const LEVELS: [&str; 9] = [" ", "▁", "▂", "▃", "▄", "▅", "▆", "▇", "█"];
const BRAILLE_DOTS: [[u8; 2]; 4] = [[0x01, 0x08], [0x02, 0x10], [0x04, 0x20], [0x40, 0x80]];
const SETTLE_SECONDS: f64 = 7.0;
const SPRITE_MARGIN: u16 = 2;

const TREE: [&str; 12] = ["....Y....", "....G....", "...GGG...", "..G1GGG..", "...GGG...", "..GGG2G..", ".G3GGGGG.", "..GGGGG..", ".GG2GG1G.", "GG1GG3GGG", "....T....", "....T...."];
const SNOWMAN: [&str; 10] = ["....HHH....", "....RRR....", "...HHHHH...", "...WWWWW...", "...WEWEW...", "...WWOWW...", "L..RRRRR..r", ".LWWWWRWWr.", "..WWWEWWW..", "...WWWWW..."];
const SNOWMAN_WAVE_OUT: [&str; 10] = ["....HHH....", "....RRR....", "...HHHHH...", "...WWWWW...", "...WEWEW...", "...WWOWW..r", "L..RRRRR.r.", ".LWWWWRWW..", "..WWWEWWW..", "...WWWWW..."];
const SNOWMAN_WAVE_IN: [&str; 10] = ["....HHH....", "....RRR....", "...HHHHH...", "...WWWWW...", "...WEWEW.r.", "...WWOWW.r.", "L..RRRRR.r.", ".LWWWWRWW..", "..WWWEWWW..", "...WWWWW..."];

struct Palette {
    snow: Color,
    near: Color,
    middle: Color,
    far: Color,
    night: Color,
    wood: Color,
}

impl Palette {
    fn new(background: Color) -> Self {
        let light = is_light_color(background);
        let near = if light { (136, 170, 212) } else { (236, 243, 255) };
        let snow = if light { Color::Rgb(192, 212, 238) } else { Color::Rgb(236, 243, 255) };
        let fade = |weight| match background {
            Color::Rgb(r, g, b) => blend_rgb((r, g, b), near, weight),
            _ => Color::Rgb(near.0, near.1, near.2),
        };
        Self { snow, near: fade(255), middle: fade(170), far: fade(95), night: Color::Rgb(38, 40, 58), wood: Color::Rgb(156, 110, 78) }
    }
}

struct Sky {
    area: Rect,
    text: Vec<Option<Range<u16>>>,
}

impl Sky {
    fn new(buffer: &Buffer, area: Rect) -> Self {
        let filled = |x: u16, y: u16| buffer.cell((x, y)).is_some_and(|cell| !cell.symbol().trim().is_empty());
        let text = (area.y..area.bottom())
            .map(|y| {
                let first = (area.x..area.right()).find(|x| filled(*x, y))?;
                let last = (area.x..area.right()).rfind(|x| filled(*x, y))?;
                Some(first.saturating_sub(1)..last.saturating_add(2))
            })
            .collect();
        Self { area, text }
    }

    fn is_open(&self, x: u16, y: u16) -> bool {
        self.area.contains((x, y).into()) && !self.text[usize::from(y - self.area.y)].as_ref().is_some_and(|text| text.contains(&x))
    }

    fn has_text(&self, y: u16) -> bool {
        self.text[usize::from(y - self.area.y)].is_some()
    }
}

fn noise(seed: u64) -> f64 {
    let mut value = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
    value = (value ^ (value >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    value = (value ^ (value >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    ((value ^ (value >> 31)) >> 11) as f64 / (1u64 << 53) as f64
}

struct Layer {
    salt: u64,
    cells_per_flake: usize,
    rows_per_second: f64,
    sway: f64,
}

impl Layer {
    fn flakes(&self, area: Rect, seconds: f64) -> impl Iterator<Item = (usize, f64, f64)> + '_ {
        let width = f64::from(area.width);
        let height = f64::from(area.height) + 2.0;
        (0..usize::from(area.width) * usize::from(area.height) / self.cells_per_flake).map(move |index| {
            let seed = self.salt.wrapping_mul(1_000_003).wrapping_add(index as u64 * 8_191);
            let travel = noise(seed) * height + seconds * self.rows_per_second * (0.8 + 0.4 * noise(seed + 1));
            let lap = (travel / height).floor();
            let phase = noise(seed + 2) * std::f64::consts::TAU;
            let x = noise(seed + 3 + lap as u64) * width + (seconds * (0.7 + 0.5 * noise(seed + 2)) + phase).sin() * self.sway;
            (index, x, travel - lap * height - 1.0)
        })
    }
}

const FAR: Layer = Layer { salt: 1, cells_per_flake: 30, rows_per_second: 1.1, sway: 0.6 };
const MIDDLE: Layer = Layer { salt: 2, cells_per_flake: 62, rows_per_second: 1.7, sway: 1.1 };
const NEAR: Layer = Layer { salt: 3, cells_per_flake: 120, rows_per_second: 2.3, sway: 1.8 };

pub(super) fn render_welcome_snow(buffer: &mut Buffer, theme: &Theme, background: Color, area: Rect, logo: Rect, elapsed: Duration) {
    let area = area.intersection(buffer.area);
    if area.is_empty() {
        return;
    }
    let seconds = elapsed.as_secs_f64();
    let palette = Palette::new(background);
    let sky = Sky::new(buffer, area);
    draw_powder(buffer, &sky, seconds, palette.far);
    draw_flakes(buffer, &sky, &MIDDLE, seconds, ["•", "•"], palette.middle);
    draw_flakes(buffer, &sky, &NEAR, seconds, ["❅", "❆"], palette.near);
    draw_settled_snow(buffer, logo.intersection(area), area, seconds, palette.near);
    let ground = area.bottom() - 1;
    if sky.has_text(ground) {
        return;
    }
    let tree = tree_colors(theme, &palette, seconds);
    let snowman = snowman_colors(theme, &palette, seconds);
    let tree_x = (0..=SPRITE_MARGIN).rev().map(|offset| area.x + offset).find(|x| sprite_fits(&sky, &TREE, *x, ground));
    let pose = snowman_pose(seconds);
    let snowman_x = (0..=SPRITE_MARGIN).rev().filter_map(|offset| area.right().checked_sub(offset + SNOWMAN[0].len() as u16)).find(|x| [&SNOWMAN, &SNOWMAN_WAVE_IN, &SNOWMAN_WAVE_OUT].iter().all(|pose| sprite_fits(&sky, *pose, *x, ground)));
    draw_ground(buffer, area, palette.snow);
    if let Some(x) = tree_x {
        draw_sprite(buffer, &TREE, x, ground, tree);
    }
    if let Some(x) = snowman_x {
        draw_sprite(buffer, pose, x, ground, snowman);
    }
}

fn draw_powder(buffer: &mut Buffer, sky: &Sky, seconds: f64, color: Color) {
    let area = sky.area;
    let mut dots = vec![0u8; usize::from(area.width) * usize::from(area.height)];
    for (_, x, y) in FAR.flakes(area, seconds) {
        let (dot_x, dot_y) = ((x * 2.0).floor(), (y * 4.0).floor());
        if dot_x < 0.0 || dot_y < 0.0 || dot_x >= f64::from(area.width) * 2.0 || dot_y >= f64::from(area.height) * 4.0 {
            continue;
        }
        let (dot_x, dot_y) = (dot_x as usize, dot_y as usize);
        dots[dot_y / 4 * usize::from(area.width) + dot_x / 2] |= BRAILLE_DOTS[dot_y % 4][dot_x % 2];
    }
    for (index, mask) in dots.into_iter().enumerate().filter(|(_, mask)| *mask != 0) {
        let x = area.x + (index % usize::from(area.width)) as u16;
        let y = area.y + (index / usize::from(area.width)) as u16;
        if sky.is_open(x, y) {
            buffer[(x, y)].set_char(char::from_u32(0x2800 + u32::from(mask)).unwrap_or(' ')).set_fg(color);
        }
    }
}

fn draw_flakes(buffer: &mut Buffer, sky: &Sky, layer: &Layer, seconds: f64, symbols: [&str; 2], color: Color) {
    for (index, x, y) in layer.flakes(sky.area, seconds) {
        if x < 0.0 || y < 0.0 {
            continue;
        }
        let (x, y) = (sky.area.x + x as u16, sky.area.y + y as u16);
        if sky.is_open(x, y) {
            buffer[(x, y)].set_symbol(symbols[((seconds * 1.6) as usize + index) % 2]).set_fg(color);
        }
    }
}

fn draw_settled_snow(buffer: &mut Buffer, logo: Rect, area: Rect, seconds: f64, color: Color) {
    let solid: Vec<Vec<bool>> = (logo.y..logo.bottom()).map(|y| (logo.x..logo.right()).map(|x| buffer[(x, y)].symbol() == "█").collect()).collect();
    for (row, cells) in solid.iter().enumerate() {
        let Some(y) = (logo.y + row as u16).checked_sub(1).filter(|y| *y >= area.y) else { continue };
        let exposed = |column: usize| cells.get(column).copied().unwrap_or(false) && (row == 0 || !solid[row - 1][column]);
        let deepest = if row == 0 { 3 } else { 1 };
        for column in (0..cells.len()).filter(|column| exposed(*column)) {
            let left = (1..deepest).take_while(|step| column.checked_sub(*step).is_some_and(exposed)).count();
            let right = (1..deepest).take_while(|step| exposed(column + step)).count();
            let depth = (left.min(right) + 1) as f64;
            let delay = 0.4 + 2.0 * noise(column as u64 * 31 + row as u64);
            let level = (depth * ((seconds - delay) / SETTLE_SECONDS).clamp(0.0, 1.0)).ceil() as usize;
            if level > 0 {
                buffer[(logo.x + column as u16, y)].set_symbol(LEVELS[level]).set_fg(color);
            }
        }
    }
}

fn draw_ground(buffer: &mut Buffer, area: Rect, color: Color) {
    let span = f64::from(area.width.saturating_sub(1).max(1));
    for x in area.x..area.right() {
        let across = f64::from(x - area.x) / span;
        let bank = ((across * 2.0 - 1.0).abs() * 1.9).min(1.0);
        let ripple = (across * 23.0).sin() * 0.6 * (1.0 - bank);
        let level = (3.0 + 5.0 * bank.powi(2) + ripple).round().clamp(1.0, 8.0) as usize;
        buffer[(x, area.bottom() - 1)].set_symbol(LEVELS[level]).set_fg(color);
    }
}

fn snowman_pose(seconds: f64) -> &'static [&'static str] {
    let beat = seconds % 6.0;
    if !(1.5..3.5).contains(&beat) {
        &SNOWMAN
    } else if ((beat * 4.0) as u32).is_multiple_of(2) {
        &SNOWMAN_WAVE_OUT
    } else {
        &SNOWMAN_WAVE_IN
    }
}

fn tree_colors<'a>(theme: &'a Theme, palette: &'a Palette, seconds: f64) -> impl Fn(char) -> Option<Color> + 'a {
    let bulbs = [theme.error, theme.warning, theme.info, theme.secondary];
    let step = (seconds / 0.7) as usize;
    move |pixel| match pixel {
        'G' => Some(theme.success),
        'T' => Some(palette.wood),
        'Y' if step.is_multiple_of(2) => Some(theme.warning),
        'Y' => Some(Color::Rgb(255, 236, 170)),
        '1'..='3' => Some(bulbs[(pixel as usize - '1' as usize + step) % bulbs.len()]),
        _ => None,
    }
}

fn snowman_colors<'a>(theme: &'a Theme, palette: &'a Palette, seconds: f64) -> impl Fn(char) -> Option<Color> + 'a {
    let blinking = seconds % 3.7 > 3.5;
    move |pixel| match pixel {
        'W' => Some(palette.snow),
        'E' if blinking => Some(palette.snow),
        'E' => Some(palette.night),
        'H' => Some(theme.muted),
        'O' => Some(Color::Rgb(255, 150, 80)),
        'R' => Some(theme.error),
        'L' | 'r' => Some(palette.wood),
        _ => None,
    }
}

fn sprite_cells(sprite: &[&'static str], left: u16, ground: u16) -> impl Iterator<Item = (u16, Option<u16>, char, char)> {
    let rows = sprite.len().div_ceil(2) as u16;
    sprite.chunks(2).map(|pair| (pair[0], pair.get(1).copied().unwrap_or(""))).collect::<Vec<_>>().into_iter().enumerate().flat_map(move |(row, (upper, lower))| {
        let y = ground.checked_sub(rows - row as u16);
        upper.chars().zip(lower.chars()).enumerate().map(move |(column, (upper, lower))| (left + column as u16, y, upper, lower))
    })
}

fn sprite_fits(sky: &Sky, sprite: &[&'static str], left: u16, ground: u16) -> bool {
    sprite_cells(sprite, left, ground).filter(|(_, _, upper, lower)| (*upper, *lower) != ('.', '.')).all(|(x, y, _, _)| y.is_some_and(|y| sky.is_open(x, y)))
}

fn draw_sprite(buffer: &mut Buffer, sprite: &[&'static str], left: u16, ground: u16, color: impl Fn(char) -> Option<Color>) {
    for (x, y, upper, lower) in sprite_cells(sprite, left, ground) {
        let Some(y) = y else { continue };
        let cell = &mut buffer[(x, y)];
        match (color(upper), color(lower)) {
            (Some(upper), Some(lower)) => cell.set_symbol("▀").set_fg(upper).set_bg(lower),
            (Some(upper), None) => cell.set_symbol("▀").set_fg(upper),
            (None, Some(lower)) => cell.set_symbol("▄").set_fg(lower),
            (None, None) => continue,
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::StyleMode;
    use crate::ui::render_welcome_dialog;
    use ratatui::{backend::TestBackend, Terminal};

    fn dialog(width: u16, height: u16, style: StyleMode, snow: Option<Duration>) -> Buffer {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|frame| render_welcome_dialog(frame, &Theme::default(), style, snow)).unwrap();
        terminal.backend().buffer().clone()
    }

    fn text(buffer: &Buffer) -> String {
        buffer.content().iter().map(|cell| cell.symbol()).collect()
    }

    #[test]
    fn snow_never_covers_the_dialog_text() {
        for style in [StyleMode::Outlined, StyleMode::Flat] {
            let plain = dialog(100, 34, style, None);
            for frame in 0..400 {
                let snowy = dialog(100, 34, style, Some(Duration::from_millis(frame * 80)));
                for (before, after) in plain.content().iter().zip(snowy.content()).filter(|(before, _)| !before.symbol().trim().is_empty()) {
                    assert_eq!(before, after, "{style:?} frame {frame}");
                }
            }
        }
    }

    #[test]
    fn the_tree_and_snowman_fit_a_standard_terminal() {
        for style in [StyleMode::Outlined, StyleMode::Flat] {
            let buffer = dialog(80, 24, style, Some(Duration::ZERO));
            let wood = buffer.content().iter().filter(|cell| cell.fg == Color::Rgb(156, 110, 78)).map(|cell| cell.symbol()).collect::<Vec<_>>();
            assert_eq!(wood.len(), 5, "{style:?}: {wood:?}");
            assert!(text(&buffer).contains("Enter / Space continue"), "{style:?}");
        }
    }

    #[test]
    fn snow_piles_up_on_the_logo_over_time() {
        let depth = |seconds| text(&dialog(100, 34, StyleMode::Outlined, Some(Duration::from_secs(seconds)))).chars().filter_map(|symbol| "▁▂▃".chars().position(|level| level == symbol)).map(|level| level + 1).sum::<usize>();
        assert!(depth(0) < depth(4));
        assert!(depth(4) < depth(12));
    }

    #[test]
    fn every_terminal_size_renders_at_any_time() {
        for style in [StyleMode::Outlined, StyleMode::Flat] {
            for width in (1..=120).step_by(7) {
                for height in 1..=40 {
                    for seconds in [0, 3, 100_000] {
                        dialog(width, height, style, Some(Duration::from_secs(seconds)));
                    }
                }
            }
        }
    }
}
