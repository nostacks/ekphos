use std::hash::{DefaultHasher, Hash, Hasher};

use ratatui::{buffer::Buffer, layout::Rect, Frame};
use ratatui_image::sliced::{SignedPosition, SlicedImage, SlicedProtocol};

use crate::app::ImagePlacements;

pub fn render_sliced_image(f: &mut Frame, placements: &mut ImagePlacements, identity: &str, protocol: &SlicedProtocol, area: Rect) {
    if placements.admit(placement_key(f.buffer_mut(), identity, area)) {
        f.render_widget(SlicedImage::new(protocol, SignedPosition::from((0, 0))), area);
    }
}

fn placement_key(buffer: &Buffer, identity: &str, area: Rect) -> u64 {
    let mut hasher = DefaultHasher::new();
    identity.hash(&mut hasher);
    area.hash(&mut hasher);
    for y in area.top()..area.bottom() {
        for x in area.left()..area.right() {
            if let Some(cell) = buffer.cell((x, y)) {
                cell.symbol().hash(&mut hasher);
                cell.fg.hash(&mut hasher);
                cell.bg.hash(&mut hasher);
                cell.modifier.hash(&mut hasher);
            }
        }
    }
    hasher.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{backend::TestBackend, layout::Size, style::Style, widgets::Paragraph, Terminal};
    use ratatui_image::{picker::Picker, Resize};

    fn protocol() -> SlicedProtocol {
        let image = image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(8, 8, image::Rgba([255, 0, 0, 255])));
        SlicedProtocol::new_with_resize(&Picker::halfblocks(), image, Size::new(4, 2), Resize::Fit(None)).unwrap()
    }

    fn draw(terminal: &mut Terminal<TestBackend>, placements: &mut ImagePlacements, protocol: &SlicedProtocol, underneath: &str) -> String {
        placements.begin_frame();
        let area = Rect::new(0, 0, 4, 2);
        let frame = terminal
            .draw(|f| {
                f.render_widget(Paragraph::new(underneath).style(Style::default()), area);
                render_sliced_image(f, placements, "image", protocol, area);
            })
            .unwrap();
        frame.buffer.content().iter().map(|cell| cell.symbol()).collect()
    }

    #[test]
    fn a_new_image_waits_one_frame_so_the_cells_under_it_reach_the_terminal() {
        let protocol = protocol();
        let mut terminal = Terminal::new(TestBackend::new(4, 2)).unwrap();
        let mut placements = ImagePlacements::default();
        assert_eq!(draw(&mut terminal, &mut placements, &protocol, "text"), "text    ");
        assert!(placements.take_pending());
        assert_ne!(draw(&mut terminal, &mut placements, &protocol, "text"), "text    ");
        assert!(!placements.take_pending());
        assert_ne!(draw(&mut terminal, &mut placements, &protocol, "text"), "text    ");
        assert!(!placements.take_pending());
    }

    #[test]
    fn changed_cells_under_an_image_are_flushed_before_it_is_drawn_again() {
        let protocol = protocol();
        let mut terminal = Terminal::new(TestBackend::new(4, 2)).unwrap();
        let mut placements = ImagePlacements::default();
        draw(&mut terminal, &mut placements, &protocol, "text");
        assert!(placements.take_pending());
        draw(&mut terminal, &mut placements, &protocol, "text");
        assert!(!placements.take_pending());
        assert_eq!(draw(&mut terminal, &mut placements, &protocol, "next"), "next    ");
        assert!(placements.take_pending());
    }
}
