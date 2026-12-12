mod base_view;
mod canvas_view;
mod content;
mod context_menu;
mod diagram_viewer;
mod dialogs;
mod editor;
mod file_picker;
mod graph_view;
mod image_placement;
mod loading;
mod outline;
mod panel;
mod search_dialog;
mod sidebar;
mod status_bar;
mod task_view;
mod theme_picker;
mod toast;
mod tree_guides;
mod welcome_snow;
mod wiki_autocomplete;

use ratatui::{
    layout::{Constraint, Direction, Layout, Rect},
    style::Style,
    widgets::{Block, Widget},
    Frame,
};

use crate::app::{App, ContextMenuState, DialogState, Mode, SearchPickerState, WikiAutocompleteState};
use crate::config::Config;
fn main_layout_constraints(zen_mode: bool, sidebar_collapsed: bool, outline_collapsed: bool, sidebar_width_percent: u16, outline_width_percent: u16) -> [Constraint; 3] {
    let sidebar_constraint = if zen_mode || sidebar_collapsed {
        Constraint::Length(0)
    } else if sidebar_width_percent < Config::MINIMIZED_PANEL_WIDTH_PERCENT {
        Constraint::Length(5)
    } else {
        Constraint::Percentage(sidebar_width_percent)
    };
    let outline_constraint = if zen_mode {
        Constraint::Length(0)
    } else if outline_collapsed || outline_width_percent < Config::MINIMIZED_PANEL_WIDTH_PERCENT {
        Constraint::Length(5)
    } else {
        Constraint::Percentage(outline_width_percent)
    };
    [sidebar_constraint, Constraint::Min(20), outline_constraint]
}

pub(crate) use content::content_item_click_col;
pub use content::render_content;
pub use dialogs::{
    render_changelog_dialog, render_confirm_decrypt_dialog, render_create_document_dialog, render_create_folder_dialog, render_create_note_in_folder_dialog, render_create_wiki_note_dialog, render_delete_confirm_dialog, render_delete_folder_confirm_dialog, render_directory_not_found_dialog,
    render_editor_mode_selector, render_empty_directory_dialog, render_help_dialog, render_keybinding_warning, render_onboarding_dialog, render_rename_folder_dialog, render_rename_note_dialog, render_set_encryption_password_dialog, render_unlock_note_dialog, render_unsaved_changes_dialog,
    render_welcome_dialog,
};
pub use loading::render_loading_screen;
pub use outline::{render_outline, OutlineView};
pub use sidebar::{render_sidebar, SidebarView};
pub use status_bar::render_status_bar;

pub fn render(f: &mut Frame, app: &mut App) {
    app.images.placements.begin_frame();
    if !app.state.config.transparent_bg {
        let bg = Block::default().style(Style::default().fg(app.state.theme.foreground).bg(app.state.theme.background));
        bg.render(f.area(), f.buffer_mut());
    }
    if let Some(status) = app.launch_scan_status() {
        app.state.sidebar_area = Rect::default();
        app.state.content_area = Rect::default();
        app.state.outline_area = Rect::default();
        render_loading_screen(f, app, status);
        return;
    }
    let status_height = 1 + u16::from(app.state.config.style.is_flat());
    let vertical_chunks = Layout::default().direction(Direction::Vertical).constraints([Constraint::Min(3), Constraint::Length(status_height)]).split(f.area());
    let main_constraints = main_layout_constraints(app.state.zen_mode, app.state.sidebar_collapsed, app.state.outline_collapsed, app.state.config.effective_sidebar_width_percent(), app.state.config.effective_outline_width_percent());
    let chunks = Layout::default().direction(Direction::Horizontal).constraints(main_constraints).split(vertical_chunks[0]);
    let sidebar_area = render_sidebar(f, SidebarView { theme: &app.state.theme, config: &app.state.config, vault: &app.vault, search: &app.search, encryption: &app.encryption, focus: app.state.focus, mode: app.editor.mode, minimized: app.is_sidebar_minimized() }, chunks[0]);
    match app.editor.mode {
        Mode::Normal if app.current_note_is_locked() => render_content(f, app, chunks[1]),
        Mode::Normal => match app.active_document_kind() {
            Some(crate::vault::VaultFileKind::Base) => base_view::render_base_view(f, app, chunks[1]),
            Some(crate::vault::VaultFileKind::Canvas) => canvas_view::render_canvas_view(f, app, chunks[1]),
            Some(crate::vault::VaultFileKind::Markdown) | None => render_content(f, app, chunks[1]),
        },
        Mode::Edit => {
            let layout = editor::editor_layout(app.state.zen_mode, app.state.config.style, chunks[1]);
            app.editor.editor_area = layout.area;
            app.editor.set_view_size(layout.inner_width, layout.inner_height);
            app.update_editor_scroll(layout.inner_height);
            editor::render_editor(f, editor::EditorView { theme: &app.state.theme, config: &app.state.config, editor: &app.editor, editing_mode: app.state.config.editor.mode, keymap: &app.state.keymap, zen_mode: app.state.zen_mode }, layout);
        }
    }
    let outline = render_outline(f, OutlineView { theme: &app.state.theme, config: &app.state.config, document: &app.document, snapshot: app.document(), editor: &app.editor, focus: app.state.focus, minimized: app.is_outline_minimized() }, chunks[2]);
    app.state.sidebar_area = sidebar_area;
    app.state.outline_area = outline.area;
    app.document.outline_state = outline.state;
    render_status_bar(f, app, vertical_chunks[1]);
    match app.state.dialog {
        DialogState::Onboarding => render_onboarding_dialog(f, app),
        DialogState::CreateDocument(kind) => render_create_document_dialog(f, app, kind),
        DialogState::CreateFolder => render_create_folder_dialog(f, app),
        DialogState::CreateNoteInFolder => render_create_note_in_folder_dialog(f, app),
        DialogState::DeleteConfirm => render_delete_confirm_dialog(f, app),
        DialogState::DeleteFolderConfirm => render_delete_folder_confirm_dialog(f, app),
        DialogState::RenameNote => render_rename_note_dialog(f, app),
        DialogState::RenameFolder => render_rename_folder_dialog(f, app),
        DialogState::Help => app.state.help_scroll = render_help_dialog(f, app),
        DialogState::EmptyDirectory => render_empty_directory_dialog(f, app),
        DialogState::DirectoryNotFound => render_directory_not_found_dialog(f, app),
        DialogState::UnsavedChanges => render_unsaved_changes_dialog(f, app),
        DialogState::CreateWikiNote => render_create_wiki_note_dialog(f, app),
        DialogState::GraphView => {
            let action = graph_view::prepare_graph_view(app, f.area());
            let view = &mut app.graph.graph_view;
            view.graph_area = action.area;
            view.view_width = action.view_width;
            view.view_height = action.view_height;
            if let Some((x, y, zoom)) = action.camera {
                view.viewport_x = x;
                view.viewport_y = y;
                view.zoom = zoom;
            }
            if action.clear_dirty {
                view.dirty = false;
            }
            if action.clear_needs_center {
                view.needs_center = false;
            }
            graph_view::render_graph_view(f, app);
        }
        DialogState::TaskView => task_view::render_task_view(f, app),
        DialogState::ThemeSelector => {
            if let Some(picker) = app.state.theme_picker.as_ref() {
                let syntax_label = picker.themes.get(picker.selected).map(|entry| app.syntax_theme_label(&entry.name)).unwrap_or_default();
                let mode = app.state.config.theme_mode(app.state.appearance);
                let scroll = theme_picker::render_theme_picker(f, theme_picker::ThemePickerView { theme: &app.state.theme, picker, syntax_label: &syntax_label, mode });
                if let (Some(scroll), Some(picker)) = (scroll, app.state.theme_picker.as_mut()) {
                    picker.scroll_offset = scroll;
                }
            }
        }
        DialogState::EditorModeSelector => render_editor_mode_selector(f, app),
        DialogState::DiagramViewer => diagram_viewer::render_diagram_viewer(f, app),
        DialogState::UnlockNote => render_unlock_note_dialog(f, app),
        DialogState::SetEncryptionPassword => render_set_encryption_password_dialog(f, app),
        DialogState::ConfirmDecrypt => render_confirm_decrypt_dialog(f, app),
        DialogState::None => {
            if app.state.show_welcome {
                render_welcome_dialog(f, &app.state.theme, app.state.config.style, app.state.welcome_snow.as_ref().map(|snow| snow.elapsed()));
            } else if app.state.show_changelog {
                let action = render_changelog_dialog(f, app);
                app.state.changelog_scroll = action.scroll;
                app.state.changelog_links = action.links;
            }
        }
    }
    if app.editor.mode == Mode::Edit && app.editor.context_menu_state != ContextMenuState::None {
        context_menu::render_context_menu(f, app);
    }
    if app.editor.mode == Mode::Edit && !matches!(app.editor.wiki_autocomplete, WikiAutocompleteState::None) {
        wiki_autocomplete::render_wiki_autocomplete(f, app);
    }
    if app.search.buffer_search.active {
        search_dialog::render_search_dialog(f, app, app.editor.editor_area);
    }
    if !matches!(app.search.search_picker, SearchPickerState::Closed) {
        app.ensure_search_hydrated();
        if let Some(action) = file_picker::render_search_picker(f, file_picker::SearchPickerView { theme: &app.state.theme, style: app.state.config.style, keymap: &app.state.keymap, picker: &app.search.search_picker, has_locked_encrypted: app.has_locked_encrypted_notes() }) {
            app.search.search_picker_area = action.area;
            app.search.search_picker_results_area = action.results_area;
        }
    }
    if app.state.keybinding_warning.is_some() {
        render_keybinding_warning(f, app);
    }
    toast::render_toast(f, app);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{AppDependencies, DialogState};
    use crate::syntax_service::SyntaxServiceStatus;
    use image::{Rgba, RgbaImage};
    use ratatui::layout::Rect;
    use ratatui::style::Color;
    use ratatui::{backend::TestBackend, Terminal};
    use ratatui_image::picker::Picker;
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{Duration, Instant};
    use unicode_width::UnicodeWidthStr;
    static NEXT_GOLDEN_ROOT: AtomicU64 = AtomicU64::new(0);
    struct GoldenApp {
        app: App,
        root: PathBuf,
    }
    impl GoldenApp {
        fn new() -> Self {
            Self::with_content("---\ntags: [golden]\n---\n# Golden fixture\n\nA [[fixture]] link.\n\n- [ ] stable task\n")
        }
        fn with_content(content: &str) -> Self {
            let id = NEXT_GOLDEN_ROOT.fetch_add(1, Ordering::Relaxed);
            let root = std::env::temp_dir().join(format!("ekphos-golden-{}-{id}", std::process::id()));
            let vault = root.join("vault");
            fs::create_dir_all(&vault).unwrap();
            fs::write(vault.join("fixture.md"), content).unwrap();
            let config = Config { general: crate::config::GeneralConfig { welcome_shown: false, check_updates: false, ..Default::default() }, ..Default::default() };
            let dependencies = AppDependencies::headless(root.join("config"), root.join("cache"));
            let mut app = App::new_injected(config, vault, None, dependencies);
            app.state.show_welcome = false;
            app.state.dialog = DialogState::None;
            let started = Instant::now();
            while (app.search.indexing_in_progress || app.graph.is_indexing()) && started.elapsed() < Duration::from_secs(5) {
                app.poll_index_build();
                app.poll_graph_workers();
                std::thread::yield_now();
            }
            app.state.config.opened_dir = Some(PathBuf::from("/fixture/vault"));
            app.state.input_buffer = "/fixture/vault".to_string();
            if let Some(note) = app.vault.notes.first_mut() {
                note.file_path = Some(PathBuf::from("/fixture/vault/fixture.md"));
            }
            Self { app, root }
        }
        fn hash(&mut self, width: u16, height: u16) -> u64 {
            let backend = TestBackend::new(width, height);
            let mut terminal = Terminal::new(backend).unwrap();
            terminal.draw(|frame| render(frame, &mut self.app)).unwrap();
            let buffer = terminal.backend().buffer();
            let mut hash = 0xcbf29ce484222325u64;
            for y in 0..height {
                for x in 0..width {
                    for byte in buffer[(x, y)].symbol().as_bytes() {
                        hash ^= u64::from(*byte);
                        hash = hash.wrapping_mul(0x100000001b3);
                    }
                }
                hash ^= u64::from(b'\n');
                hash = hash.wrapping_mul(0x100000001b3);
            }
            hash
        }
    }
    impl Drop for GoldenApp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn golden_main_view_100x30() {
        let mut fixture = GoldenApp::new();
        assert_eq!(fixture.hash(100, 30), 17_781_352_754_870_355_951);
    }

    #[test]
    fn phase11_terminal_goldens_cover_tiny_narrow_normal_and_wide_sizes() {
        let sizes = [(20, 8), (60, 18), (100, 30), (160, 50)];
        let actual: Vec<_> = sizes
            .into_iter()
            .map(|(width, height)| {
                let mut fixture = GoldenApp::new();
                fixture.hash(width, height)
            })
            .collect();
        assert_eq!(actual, [11_602_399_305_202_422_691, 9_402_919_938_730_780_421, 17_781_352_754_870_355_951, 10_778_589_030_167_296_239]);
    }

    #[test]
    fn golden_edit_view_80x24() {
        let mut fixture = GoldenApp::new();
        fixture.app.enter_edit_mode();
        assert_eq!(fixture.hash(80, 24), 13_688_322_701_263_419_060);
    }

    fn edit_view_prose_foreground(fixture: &mut GoldenApp) -> Color {
        let buffer = draw(fixture, 80, 24);
        for y in 0..24 {
            let cells: Vec<_> = (0..80).map(|x| buffer[(x, y)].symbol()).collect();
            if let Some(x) = cells.windows(5).position(|w| w.concat() == "prose") {
                return buffer[(x as u16, y)].fg;
            }
        }
        panic!("prose not found in the edit view");
    }

    #[test]
    fn edit_view_prose_uses_the_theme_foreground_on_the_theme_background() {
        let mut fixture = GoldenApp::with_content("plain prose\n");
        fixture.app.enter_edit_mode();
        let theme_foreground = fixture.app.state.theme.foreground;
        assert_eq!(edit_view_prose_foreground(&mut fixture), theme_foreground);

        // A transparent background is the terminal's, so its foreground has to stay too.
        fixture.app.state.config.transparent_bg = true;
        assert_eq!(edit_view_prose_foreground(&mut fixture), Color::Reset);
    }

    #[test]
    fn preview_sizes_long_links_by_their_title_not_their_url() {
        let url = format!("https://example.com/{}", "segment/".repeat(30));
        let long_title = format!("{}closing", "wrapped title words ".repeat(4));
        let content = format!("See [the link title]({url}) here.\n- A [list link]({url})\n- [ ] A [task link]({url})\nNext line\n[{long_title}]({url})\nLast line\n");
        let mut fixture = GoldenApp::with_content(&content);
        let buffer = draw(&mut fixture, 100, 20);
        let rows = (0..buffer.area.height).map(|y| row_text(&buffer, y)).collect::<Vec<_>>();
        let row_of = |needle: &str| rows.iter().position(|row| row.contains(needle)).unwrap_or_else(|| panic!("{needle} missing:\n{}", rows.join("\n")));
        let prose = row_of("See the link title here.");
        assert_eq!(row_of("• A list link"), prose + 1, "{}", rows.join("\n"));
        assert_eq!(row_of("A task link"), prose + 2, "{}", rows.join("\n"));
        assert_eq!(row_of("Next line"), prose + 3, "{}", rows.join("\n"));
        assert_eq!(row_of("closing") - row_of("wrapped title"), 1, "{}", rows.join("\n"));
        assert_eq!(row_of("Last line"), row_of("closing") + 1, "{}", rows.join("\n"));

        fixture.app.state.focus = crate::app::Focus::Content;
        fixture.app.document.content_cursor = 4;
        let buffer = draw(&mut fixture, 100, 20);
        let rows = (0..buffer.area.height).map(|y| row_text(&buffer, y)).collect::<Vec<_>>();
        assert!(rows.iter().any(|row| row.contains("closing Open ↗")), "{}", rows.join("\n"));
    }

    #[test]
    fn preview_formats_nested_unordered_markers_as_bullets() {
        let mut fixture = GoldenApp::with_content("- parent\n\t- tab child\n    * space child\n\t+ plus child\n");
        let buffer = draw(&mut fixture, 100, 20);
        let content = (0..buffer.area.height).map(|y| row_text(&buffer, y)).collect::<Vec<_>>().join("\n");

        assert!(content.contains("• parent"), "{content}");
        assert!(content.contains("    • tab child"), "{content}");
        assert!(content.contains("    • space child"), "{content}");
        assert!(content.contains("    • plus child"), "{content}");
        assert!(!content.contains("- tab child"), "{content}");
    }

    #[test]
    fn preview_renders_obsidian_callouts_and_toggles_foldable_ones() {
        let mut fixture = GoldenApp::with_content("> [!warning]- Mind the **gap**\n> Hidden body\n\n> [!tip]\n> Shown body\n> - listed\n>\n> > nested quote\n\nAfter\n");
        let render = |fixture: &mut GoldenApp| {
            let buffer = draw(fixture, 100, 20);
            (0..buffer.area.height).map(|y| row_text(&buffer, y)).collect::<Vec<_>>().join("\n")
        };
        let content = render(&mut fixture);
        assert!(content.contains("┃ ⚠ Mind the gap ▸"), "{content}");
        assert!(!content.contains("Hidden body"), "{content}");
        assert!(content.contains("┃ ✦ Tip "), "{content}");
        assert!(content.contains("┃ Shown body"), "{content}");
        assert!(content.contains("┃ • listed"), "{content}");
        assert!(content.contains("┃ ┃ nested quote"), "{content}");
        assert!(!content.contains("[!"), "{content}");
        assert!(!fixture.app.is_callout_foldable_at(3));

        fixture.app.toggle_callout_fold_at(0);
        let content = render(&mut fixture);
        assert!(content.contains("┃ ⚠ Mind the gap ▾"), "{content}");
        assert!(content.contains("┃ Hidden body"), "{content}");
    }

    #[test]
    fn preview_connects_only_nested_tasks_and_keeps_them_toggleable() {
        let mut fixture = GoldenApp::with_content("- [ ] parent\n    - [ ] first child\n    - [ ] second child\n        - [ ] grandchild\n");
        let buffer = draw(&mut fixture, 100, 20);
        let content = (0..buffer.area.height).map(|y| row_text(&buffer, y)).collect::<Vec<_>>().join("\n");

        assert!(content.contains("[ ] parent"), "{content}");
        assert!(content.contains("├── [ ] first child"), "{content}");
        assert!(content.contains("└── [ ] second child"), "{content}");
        assert!(content.contains("    └── [ ] grandchild"), "{content}");
        assert!(!content.contains("└── [ ] parent"), "{content}");

        let content_x = fixture.app.state.content_area.x;
        assert!(fixture.app.is_click_on_task_checkbox(1, content_x + 6, content_x));
        let note_path = fixture.root.join("vault").join("fixture.md");
        if let Some(note) = fixture.app.vault.notes.first_mut() {
            note.file_path = Some(note_path);
        }
        fixture.app.toggle_task_at(1);
        assert!(fixture.app.document.content_items.get(1).is_some_and(|item| matches!(item, crate::app::ContentItem::TaskItem { checked: true, .. })));
    }

    fn flat_fixture() -> GoldenApp {
        let mut fixture = GoldenApp::new();
        fixture.app.state.config.style = crate::config::StyleMode::Flat;
        fixture.app.update_editor_block();
        fixture
    }

    #[test]
    fn theme_selector_previews_confirms_and_cancels_style() {
        let mut fixture = GoldenApp::new();
        fixture.app.open_theme_selector();
        assert_eq!(fixture.app.state.dialog, DialogState::ThemeSelector);
        fixture.app.theme_selector_toggle_style();
        assert_eq!(fixture.app.state.config.style, crate::config::StyleMode::Flat);
        fixture.app.cancel_theme_selection();
        assert_eq!(fixture.app.state.config.style, crate::config::StyleMode::Outlined);
        assert_eq!(fixture.app.state.dialog, DialogState::None);
        fixture.app.open_theme_selector();
        fixture.app.theme_selector_toggle_style();
        fixture.app.confirm_theme_selection();
        assert_eq!(fixture.app.state.config.style, crate::config::StyleMode::Flat);
        let saved = fs::read_to_string(fixture.root.join("config").join("config.toml")).unwrap();
        assert!(saved.contains("style = \"flat\""), "{saved}");
    }

    fn select_theme(fixture: &mut GoldenApp, name: &str) {
        let picker = fixture.app.state.theme_picker.as_mut().unwrap();
        let index = picker.themes.iter().position(|entry| entry.name == name).unwrap();
        picker.selected = (index + picker.themes.len() - 1) % picker.themes.len();
        fixture.app.theme_selector_select_next();
    }

    fn wait_for_highlighter(fixture: &mut GoldenApp) {
        fixture.app.ensure_highlighter();
        let deadline = Instant::now() + Duration::from_secs(10);
        while !fixture.app.poll_highlighter() && Instant::now() < deadline {
            std::thread::yield_now();
        }
        assert_eq!(fixture.app.syntax_service_status(), SyntaxServiceStatus::Ready);
    }

    fn active_syntax(fixture: &GoldenApp) -> &str {
        fixture.app.state.syntax_service.active_theme().unwrap()
    }

    #[test]
    fn theme_selector_auto_pairs_syntax_with_theme_lightness() {
        let mut fixture = GoldenApp::new();
        wait_for_highlighter(&mut fixture);
        assert_eq!(active_syntax(&fixture), "base16-eighties.dark");
        fixture.app.open_theme_selector();
        select_theme(&mut fixture, "gruvbox-light-hard");
        assert_eq!(active_syntax(&fixture), "InspiredGitHub");
        fixture.app.cancel_theme_selection();
        assert_eq!(active_syntax(&fixture), "base16-eighties.dark");
        fixture.app.open_theme_selector();
        select_theme(&mut fixture, "catppuccin-latte");
        fixture.app.confirm_theme_selection();
        assert_eq!(active_syntax(&fixture), "InspiredGitHub");
        assert_eq!(fixture.app.state.config.syntax_theme, "auto");
        assert!(fixture.app.state.config.syntax_themes.is_empty());
        fixture.app.open_theme_selector();
        select_theme(&mut fixture, "dracula");
        fixture.app.confirm_theme_selection();
        assert_eq!(active_syntax(&fixture), "base16-eighties.dark");
        assert!(fixture.app.state.toast.is_none());
    }

    #[test]
    fn theme_selector_syntax_choice_previews_persists_per_theme_and_returns_to_auto() {
        let mut fixture = GoldenApp::new();
        wait_for_highlighter(&mut fixture);
        fixture.app.open_theme_selector();
        select_theme(&mut fixture, "gruvbox-light");
        assert_eq!(fixture.app.syntax_theme_label("gruvbox-light"), "Auto (InspiredGitHub)");
        fixture.app.theme_selector_cycle_syntax(true);
        fixture.app.theme_selector_cycle_syntax(true);
        assert_eq!(active_syntax(&fixture), "Solarized (dark)");
        assert_eq!(fixture.app.syntax_theme_label("gruvbox-light"), "Solarized (dark)");
        fixture.app.cancel_theme_selection();
        assert!(fixture.app.state.config.syntax_themes.is_empty());
        assert_eq!(active_syntax(&fixture), "base16-eighties.dark");

        fixture.app.open_theme_selector();
        select_theme(&mut fixture, "gruvbox-light");
        fixture.app.theme_selector_cycle_syntax(false);
        assert_eq!(active_syntax(&fixture), "base16-ocean.light");
        fixture.app.confirm_theme_selection();
        assert_eq!(fixture.app.state.config.syntax_themes.get("gruvbox-light").map(String::as_str), Some("base16-ocean.light"));
        let saved = fs::read_to_string(fixture.root.join("config").join("config.toml")).unwrap();
        assert!(saved.contains("[syntax_themes]") && saved.contains("gruvbox-light = \"base16-ocean.light\""), "{saved}");

        fixture.app.open_theme_selector();
        select_theme(&mut fixture, "dracula");
        assert_eq!(active_syntax(&fixture), "base16-eighties.dark");
        select_theme(&mut fixture, "gruvbox-light");
        assert_eq!(active_syntax(&fixture), "base16-ocean.light");
        fixture.app.theme_selector_cycle_syntax(true);
        assert_eq!(active_syntax(&fixture), "InspiredGitHub");
        assert_eq!(fixture.app.syntax_theme_label("gruvbox-light"), "Auto (InspiredGitHub)");
        fixture.app.confirm_theme_selection();
        assert!(fixture.app.state.config.syntax_themes.is_empty());
    }

    fn reload_with_appearance(fixture: &mut GoldenApp, appearance: crate::config::Appearance, config: &str) {
        let config_dir = fixture.root.join("config");
        fs::create_dir_all(&config_dir).unwrap();
        fs::write(config_dir.join("config.toml"), format!("notes_dir = '{}'\n{config}", fixture.root.join("vault").display())).unwrap();
        fixture.app.dependencies.appearance = std::sync::Arc::new(crate::app::FixedAppearance(Some(appearance)));
        fixture.app.reload_config();
    }

    fn bundled_background(name: &str) -> Color {
        crate::config::Theme::from_name_in(name, std::path::Path::new("/nonexistent-ekphos-themes")).background
    }

    #[test]
    fn auto_theme_follows_the_terminal_appearance_and_the_selector_sets_that_mode() {
        use crate::config::Appearance;
        let mut fixture = GoldenApp::new();
        reload_with_appearance(&mut fixture, Appearance::Light, "theme = 'auto'\ntheme_light = 'gruvbox-light'\n");
        assert_eq!(fixture.app.state.theme.background, bundled_background("gruvbox-light"));
        fixture.app.open_theme_selector();
        let buffer = draw(&mut fixture, 100, 30);
        let screen = (0..30).map(|y| row_text(&buffer, y)).collect::<Vec<_>>().join("\n");
        assert!(screen.contains("Theme for light mode"), "{screen}");
        select_theme(&mut fixture, "catppuccin-latte");
        fixture.app.confirm_theme_selection();
        assert_eq!(fixture.app.state.config.theme, "auto");
        assert_eq!(fixture.app.state.config.theme_light, "catppuccin-latte");
        assert_eq!(fixture.app.state.theme.background, bundled_background("catppuccin-latte"));

        reload_with_appearance(&mut fixture, Appearance::Dark, "theme = 'auto'\ntheme_dark = 'gruvbox-dark'\n");
        assert_eq!(fixture.app.state.theme.background, bundled_background("gruvbox-dark"));
        fixture.app.open_theme_selector();
        select_theme(&mut fixture, "dracula");
        fixture.app.cancel_theme_selection();
        assert_eq!(fixture.app.state.theme.background, bundled_background("gruvbox-dark"));

        reload_with_appearance(&mut fixture, Appearance::Light, "theme = 'kanagawa'\n");
        assert_eq!(fixture.app.state.appearance, None);
        assert_eq!(fixture.app.state.theme.background, bundled_background("kanagawa"));
    }

    #[test]
    fn theme_selector_renders_the_syntax_row_and_hint() {
        let mut fixture = GoldenApp::new();
        wait_for_highlighter(&mut fixture);
        fixture.app.open_theme_selector();
        select_theme(&mut fixture, "gruvbox-light");
        let buffer = draw(&mut fixture, 100, 30);
        let screen: Vec<String> = (0..30).map(|y| (0..100).map(|x| buffer[(x, y)].symbol().to_string()).collect()).collect();
        assert!(screen.iter().any(|row| row.contains("Syntax  Auto (InspiredGitHub)")), "{}", screen.join("\n"));
        assert!(screen.iter().any(|row| row.contains("s syntax")), "{}", screen.join("\n"));
    }

    #[test]
    fn unknown_syntax_theme_is_reported_instead_of_silently_replaced() {
        let mut fixture = GoldenApp::new();
        wait_for_highlighter(&mut fixture);
        assert!(fixture.app.state.toast.is_none());
        fixture.app.state.config.syntax_theme = "base16-ocean.drak".to_string();
        fixture.app.open_theme_selector();
        fixture.app.confirm_theme_selection();
        let toast = fixture.app.state.toast.as_ref().expect("unknown syntax theme toast");
        assert!(toast.message.contains("base16-ocean.drak"), "{}", toast.message);
    }

    #[test]
    fn flat_style_applies_to_full_screen_views() {
        let mut fixture = flat_fixture();
        fixture.app.state.dialog = DialogState::TaskView;
        let buffer = draw(&mut fixture, 80, 20);
        let row0: String = (0..80).map(|x| buffer[(x, 0)].symbol().to_string()).collect();
        assert!(!row0.contains('┌'), "{row0}");
        assert!(row0.contains("TASKS"), "{row0}");
        assert_eq!(fixture.app.tasks.list_area.x, 1);
        assert_eq!(fixture.app.tasks.list_area.y, 3);
        fixture.app.build_graph();
        fixture.app.state.dialog = DialogState::GraphView;
        let buffer = draw(&mut fixture, 80, 20);
        let row0: String = (0..80).map(|x| buffer[(x, 0)].symbol().to_string()).collect();
        assert!(!row0.contains('┌'), "{row0}");
        assert!(row0.contains("GRAPH"), "{row0}");
        let last: String = (0..80).map(|x| buffer[(x, 19)].symbol().to_string()).collect();
        assert!(!last.contains('└'), "{last}");
        assert_eq!(fixture.app.graph.graph_view.graph_area.y, 2);
        assert_eq!(fixture.app.graph.graph_view.graph_area.height, 20 - 1 - 1 - 2);
    }

    #[test]
    fn golden_main_view_flat_100x30() {
        let mut fixture = flat_fixture();
        assert_eq!(fixture.hash(100, 30), 8_547_536_567_172_369_809);
    }

    #[test]
    fn golden_edit_view_flat_80x24() {
        let mut fixture = flat_fixture();
        fixture.app.enter_edit_mode();
        assert_eq!(fixture.hash(80, 24), 167_122_024_293_593_227);
    }

    #[test]
    fn flat_style_drops_borders_and_marks_focus_with_a_bar() {
        let mut fixture = flat_fixture();
        let buffer = draw(&mut fixture, 100, 30);
        let sidebar = fixture.app.state.sidebar_area;
        let content = fixture.app.state.content_area;
        let row0: String = (0..100).map(|x| buffer[(x, 0)].symbol().to_string()).collect();
        assert!(!row0.contains('┌') && !row0.contains('─'), "{row0}");
        assert_eq!(buffer[(sidebar.x, sidebar.y)].symbol(), "▀");
        assert_eq!(buffer[(sidebar.right() - 1, sidebar.y)].symbol(), "▀");
        assert_ne!(buffer[(content.x, sidebar.y)].symbol(), "▀");
        assert_eq!(content.y, sidebar.y + 3);
        let gap_row: String = (sidebar.x..sidebar.right()).map(|x| buffer[(x, sidebar.y + 2)].symbol().to_string()).collect();
        assert!(gap_row.trim().is_empty(), "expected 1-row gap below panel title: {gap_row:?}");
        fixture.app.enter_edit_mode();
        let buffer = draw(&mut fixture, 100, 30);
        let editor = fixture.app.editor.editor_area;
        assert_eq!(buffer[(editor.x, editor.y)].symbol(), "▀");
        assert_eq!(buffer[(editor.right() - 1, editor.y)].symbol(), "▀");
        assert_ne!(buffer[(sidebar.x, sidebar.y)].symbol(), "▀");
    }

    #[test]
    fn flat_sidebar_search_sits_below_top_indicator_with_label_and_spacing() {
        let mut fixture = flat_fixture();
        fixture.app.search.search_active = true;
        fixture.app.search.search_query = "fix".to_string();
        let buffer = draw(&mut fixture, 100, 30);

        let sidebar_width = 20;
        let row = |y: u16| (0..sidebar_width).map(|x| buffer[(x, y)].symbol().to_string()).collect::<String>();
        assert_eq!(buffer[(0, 0)].symbol(), "▀", "top indicator stays at row 0");
        assert_eq!(buffer[(sidebar_width - 1, 0)].symbol(), "▀");
        assert!(row(1).contains("Search"), "row 1 should show Search label: {}", row(1));
        assert!(row(2).trim().is_empty(), "row 2 should be blank gap: {}", row(2));
        let input_bg = super::panel::flat_input_surface(&fixture.app.state.theme);
        assert!(row(3).trim().is_empty(), "row 3 should be top padding inside input: {}", row(3));
        assert!(row(4).contains("/fix_"), "row 4 should show padded search input: {}", row(4));
        assert!(row(5).trim().is_empty(), "row 5 should be bottom padding inside input: {}", row(5));
        for y in 3..=5 {
            assert_eq!(buffer[(0, y)].bg, fixture.app.state.theme.flat.surface, "1-cell left margin around input at y={y}");
            assert_eq!(buffer[(1, y)].bg, input_bg, "input uses flat input surface at y={y}");
            assert_eq!(buffer[(sidebar_width - 1, y)].bg, fixture.app.state.theme.flat.surface, "1-cell right margin around input at y={y}");
        }
        assert!(row(6).trim().is_empty(), "row 6 should be blank gap below input: {}", row(6));
        assert!(row(7).contains("Found"), "row 7 should show Found heading: {}", row(7));
        assert!(row(8).trim().is_empty(), "row 8 should be blank gap above list: {}", row(8));
    }

    #[test]
    fn flat_status_bar_top_padding_matches_bar_background() {
        let mut fixture = flat_fixture();
        let status_bg = Color::Rgb(24, 24, 37);
        fixture.app.state.theme.statusbar.background = status_bg;
        assert_ne!(status_bg, fixture.app.state.theme.background);

        let buffer = draw(&mut fixture, 100, 30);
        assert!(row_text(&buffer, 28).trim().is_empty());
        assert!(row_text(&buffer, 29).contains("ekphos"));
        for x in 0..100 {
            assert_eq!(buffer[(x, 28)].bg, status_bg, "padding cell at x={x}");
            assert_eq!(buffer[(x, 29)].bg, status_bg, "status cell at x={x}");
        }

        fixture.app.state.config.transparent_bg = true;
        let buffer = draw(&mut fixture, 100, 30);
        for x in 0..100 {
            assert_eq!(buffer[(x, 28)].bg, Color::Reset, "transparent padding cell at x={x}");
            assert_eq!(buffer[(x, 29)].bg, Color::Reset, "transparent status cell at x={x}");
        }
    }

    #[test]
    fn flat_modal_dialogs_drop_borders_and_dim_the_backdrop() {
        for theme_name in ["catppuccin-mocha", "catppuccin-latte"] {
            let mut fixture = flat_fixture();
            fixture.app.state.theme = crate::config::Theme::from_name(theme_name);
            let before = draw(&mut fixture, 100, 30);

            fixture.app.state.dialog = DialogState::DeleteConfirm;
            let after = draw(&mut fixture, 100, 30);

            let dialog_area = Rect::new(25, 10, 50, 9);
            let top_row: String = (dialog_area.x..dialog_area.right()).map(|x| after[(x, dialog_area.y)].symbol().to_string()).collect();
            assert!(!top_row.contains('┌') && !top_row.contains('─') && !top_row.contains('┐'), "{theme_name}: {top_row}");
            assert!(top_row.contains("Confirm Delete"), "{theme_name}: {top_row}");

            let expected_surface = super::panel::flat_dialog_surface(&fixture.app.state.theme);
            let card_area = super::panel::flat_dialog_card_area(Rect::new(0, 0, 100, 30), dialog_area, false);
            assert_eq!(card_area, Rect::new(23, 9, 54, 10), "{theme_name}");
            // 1 blank row above the title and 2 blank cols on each side, all painted with the card surface.
            let pad_top: String = (card_area.x..card_area.right()).map(|x| after[(x, card_area.y)].symbol().to_string()).collect();
            assert!(pad_top.trim().is_empty(), "{theme_name}: expected blank top pad row, got {pad_top:?}");
            assert_eq!(after[(card_area.x, card_area.y)].bg, expected_surface, "{theme_name}");
            assert_eq!(after[(card_area.x, dialog_area.y)].bg, expected_surface, "{theme_name}");
            assert_eq!(after[(card_area.right() - 1, card_area.bottom() - 1)].bg, expected_surface, "{theme_name}");
            assert_ne!(after[(card_area.x - 1, card_area.y)].bg, expected_surface, "{theme_name}");

            let (Color::Rgb(br, bg, bb), Color::Rgb(ar, ag, ab)) = (before[(2, 2)].bg, after[(2, 2)].bg) else {
                panic!("{theme_name}: expected RGB backdrop colors");
            };
            assert!(ar < br && ag < bg && ab < bb, "{theme_name}: backdrop did not dim: ({br},{bg},{bb}) -> ({ar},{ag},{ab})");
            assert_ne!(after[(2, 2)].bg, expected_surface, "{theme_name}");
        }

        let mut fixture = flat_fixture();
        fixture.app.state.config.transparent_bg = true;
        fixture.app.state.dialog = DialogState::DeleteConfirm;
        let buffer = draw(&mut fixture, 100, 30);
        let content_x = fixture.app.state.content_area.x + 2;
        let content_y = fixture.app.state.content_area.bottom() - 2;
        assert_eq!(buffer[(content_x, content_y)].bg, Color::Reset);
        assert!(buffer[(content_x, content_y)].modifier.contains(ratatui::style::Modifier::DIM));
    }

    #[test]
    fn flat_theme_picker_and_toast_drop_borders() {
        let mut fixture = flat_fixture();
        let before = draw(&mut fixture, 100, 30);

        fixture.app.show_toast("Saved", crate::app::ToastKind::Info);
        let with_toast = draw(&mut fixture, 100, 30);
        assert_eq!(with_toast[(2, 2)].bg, before[(2, 2)].bg, "toast must not dim backdrop");
        let toast_region: String = (25..29).map(|y| (80..100).map(|x| with_toast[(x, y)].symbol().to_string()).collect::<String>()).collect();
        assert!(!toast_region.contains('┌') && !toast_region.contains('┐') && !toast_region.contains('└') && !toast_region.contains('┘'), "flat toast should be borderless: {toast_region}");
        assert!(toast_region.contains("Saved"), "{toast_region}");
        assert!(toast_region.contains('▌'), "flat toast should show left accent bar: {toast_region}");

        fixture.app.state.toast = None;
        fixture.app.open_theme_selector();
        let picker_buf = draw(&mut fixture, 100, 30);
        let picker_rows: Vec<String> = (0..30).map(|y| row_text(&picker_buf, y)).collect();
        let picker_region: String = (4..26).map(|y| (18..82).map(|x| picker_buf[(x, y)].symbol().to_string()).collect::<String>()).collect();
        assert!(!picker_region.contains('┌') && !picker_region.contains('┐') && !picker_region.contains('└') && !picker_region.contains('┘'), "flat theme picker should be borderless");
        assert!(!picker_region.contains('─'), "flat theme picker should group with whitespace instead of a solid rule");
        assert_ne!(picker_buf[(2, 2)].bg, before[(2, 2)].bg, "flat theme picker should dim backdrop");

        let title_row = picker_rows.iter().position(|row| row.contains("Themes") && row.contains("esc")).expect("Themes header row with esc");
        let appearance_row = picker_rows.iter().position(|row| row.contains("Appearance")).expect("Appearance section row");
        let style_row = picker_rows.iter().position(|row| row.contains("Style")).expect("Style row");
        let syntax_row = picker_rows.iter().position(|row| row.contains("Syntax")).expect("Syntax row");
        let footer_row = picker_rows.iter().position(|row| row.contains("s syntax")).expect("footer row");
        let col_of = |row: &str, needle: &str| row.find(needle).map(|byte| row[..byte].chars().count());
        let title_col = col_of(&picker_rows[title_row], "Themes").unwrap();
        assert_eq!(col_of(&picker_rows[appearance_row], "Appearance"), Some(title_col), "Appearance aligns with Themes");
        assert_eq!(col_of(&picker_rows[style_row], "Style"), Some(title_col), "Style aligns with Themes");
        assert_eq!(col_of(&picker_rows[syntax_row], "Syntax"), Some(title_col), "Syntax aligns with Themes");
        assert_eq!(col_of(&picker_rows[footer_row], "↑↓ theme"), Some(title_col), "footer aligns with Themes");

        // Selected theme row sits on the exact same vertical rail with a full-width primary bar and no ▶ arrow.
        let selected_name = &fixture.app.state.theme_picker.as_ref().unwrap().themes[0].name;
        let selected_row = picker_rows.iter().position(|row| row.contains(selected_name.as_str())).expect("selected theme row");
        assert_eq!(col_of(&picker_rows[selected_row], selected_name.as_str()), Some(title_col), "selected theme aligns with Themes");
        assert!(!picker_rows[selected_row].contains('▶'), "flat selection uses a bar without an arrow");
        assert_eq!(picker_buf[((title_col - 2) as u16, selected_row as u16)].bg, fixture.app.state.theme.primary);
        assert_eq!(picker_buf[(title_col as u16, selected_row as u16)].fg, fixture.app.state.theme.background);

        // 1 blank padded row above the title and below the footer painted with the dialog surface.
        let surface = super::panel::flat_dialog_surface(&fixture.app.state.theme);
        assert_eq!(picker_buf[(title_col as u16, (title_row - 1) as u16)].bg, surface);
        assert_eq!(picker_buf[(title_col as u16, (footer_row + 1) as u16)].bg, surface);
        assert_eq!(picker_buf[((title_col - 3) as u16, selected_row as u16)].bg, surface, "1-cell outer gutter around selection bar");
        // Syntax value has no solid accent background block colliding with the Style row.
        let syntax_val_col = col_of(&picker_rows[syntax_row], "Auto").unwrap_or(title_col + 8);
        assert_eq!(picker_buf[(syntax_val_col as u16, syntax_row as u16)].bg, surface);
    }

    fn task_view_fixture(content: &str) -> GoldenApp {
        let mut fixture = GoldenApp::with_content(content);
        if let Some(note) = fixture.app.vault.notes.first_mut() {
            note.file_path = Some(fixture.root.join("vault").join("fixture.md"));
        }
        fixture.app.open_task_view();
        let started = Instant::now();
        while (fixture.app.tasks_loading() || !fixture.app.tasks.scanned_once()) && started.elapsed() < Duration::from_secs(5) {
            fixture.app.poll_background();
            std::thread::yield_now();
        }
        fixture
    }

    fn draw(fixture: &mut GoldenApp, width: u16, height: u16) -> ratatui::buffer::Buffer {
        let backend = TestBackend::new(width, height);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal.draw(|frame| render(frame, &mut fixture.app)).unwrap();
        terminal.backend().buffer().clone()
    }

    fn draw_changelog(fixture: &mut GoldenApp, version: &str, width: u16, height: u16) -> ratatui::buffer::Buffer {
        let backend = TestBackend::new(width, height);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|frame| {
                let action = super::dialogs::render_changelog_dialog_for_version(frame, &fixture.app, version);
                fixture.app.state.changelog_scroll = action.scroll;
                fixture.app.state.changelog_links = action.links;
            })
            .unwrap();
        terminal.backend().buffer().clone()
    }

    fn row_text(buffer: &ratatui::buffer::Buffer, y: u16) -> String {
        (0..buffer.area.width).map(|x| buffer[(x, y)].symbol().to_string()).collect()
    }

    fn column_of(buffer: &ratatui::buffer::Buffer, y: u16, needle: &str) -> Option<u16> {
        (0..buffer.area.width).find(|&x| buffer[(x, y)].symbol() == needle)
    }

    #[test]
    fn task_view_aggregates_tasks_with_metadata() {
        let mut fixture = task_view_fixture("- [ ] #task alpha 📅 2026-06-01 ⏫\n- [ ] regular checklist\nplain line\n- [x] #task beta ✅ 2026-01-01\n");
        assert_eq!(fixture.app.tasks.tasks.len(), 2);
        assert_eq!(fixture.app.tasks.visible.len(), 1);
        fixture.app.tasks.status = crate::app::TaskStatusFilter::All;
        fixture.app.refilter_tasks();
        let buffer = draw(&mut fixture, 80, 24);
        let content: String = (0..24).map(|y| row_text(&buffer, y)).collect();
        assert!(content.contains("TASKS"), "{content}");
        assert!(content.contains("1 open · 2 total"), "{content}");
        assert!(content.contains("[ ] alpha"), "{content}");
        assert!(content.contains("[x] beta"), "{content}");
        assert!(!content.contains("regular checklist"), "{content}");
        assert!(!content.contains("#task"), "{content}");
        assert!(content.contains("⏫"), "{content}");
        assert!(content.contains("2026-06-01"), "{content}");
        assert!(content.contains("✅"), "{content}");
        assert!(!content.contains("alpha 📅"), "metadata tokens must not repeat in the text column: {content}");
        for y in 5..22 {
            let row = row_text(&buffer, y);
            assert_eq!(row.trim_matches('│').trim(), "", "the editor must not bleed through the task view at row {y}: {row}");
        }
        assert_eq!(fixture.app.tasks.row_hits.len(), 2);
        assert_eq!(fixture.app.tasks.filter_hits.len(), 4);
    }

    #[test]
    fn task_view_columns_align_across_glyph_widths_and_selection_fills_the_row() {
        let mut fixture = task_view_fixture("- [ ] #task wide 📅 2026-06-01 ⏫\n- [ ] #task plain\n- [ ] #task 日本語のタスク 🔼\n");
        fixture.app.tasks.selected = 1;
        let buffer = draw(&mut fixture, 80, 24);
        let rows: Vec<u16> = (0..24).filter(|&y| row_text(&buffer, y).contains("[ ]")).collect();
        assert_eq!(rows.len(), 3, "{}", (0..24).map(|y| row_text(&buffer, y)).collect::<String>());
        let note_columns: Vec<Option<u16>> = rows.iter().map(|&y| column_of(&buffer, y, "f")).collect();
        assert!(note_columns.iter().all(|column| column.is_some() && *column == note_columns[0]), "note column drifted: {note_columns:?}");
        let selected_row = rows[1];
        let selection = fixture.app.state.theme.selection;
        let mut x = 1;
        while x < buffer.area.width - 1 {
            let cell = &buffer[(x, selected_row)];
            assert_eq!(cell.bg, selection, "selection background missing at column {x}");
            x += cell.symbol().width().max(1) as u16;
        }
        assert_ne!(buffer[(2, rows[0])].bg, selection);
    }

    #[test]
    fn task_view_scrolls_to_the_selection_and_drops_columns_when_narrow() {
        let content: String = (0..40).map(|index| format!("- [ ] #task filler task number {index} 📅 2026-06-01\n")).collect();
        let mut fixture = task_view_fixture(&content);
        assert_eq!(fixture.app.tasks.visible.len(), 40);
        fixture.app.task_select_last();
        let buffer = draw(&mut fixture, 100, 14);
        let content: String = (0..14).map(|y| row_text(&buffer, y)).collect();
        assert!(content.contains("filler task number 39"), "{content}");
        assert!(content.contains("40/40"), "{content}");
        assert!(content.contains("┃"), "scrollbar thumb missing: {content}");
        assert_eq!(fixture.app.tasks.row_hits.len(), 9);
        assert_eq!(fixture.app.tasks.scroll_offset, 31);
        let narrow = draw(&mut fixture, 30, 6);
        let narrow_content: String = (0..6).map(|y| row_text(&narrow, y)).collect();
        assert!(narrow_content.contains("[ ] filler"), "{narrow_content}");
        assert!(!narrow_content.contains("2026-06-01"), "date column should be dropped when narrow: {narrow_content}");
        assert!(!narrow_content.contains("p prior"), "partial chips should be hidden: {narrow_content}");
    }

    #[test]
    fn task_view_survives_tiny_geometry_and_shows_empty_states() {
        let mut fixture = task_view_fixture("- [ ] #task only\n");
        for (width, height) in [(1, 1), (2, 2), (5, 3), (6, 3), (12, 4), (20, 3)] {
            let _ = draw(&mut fixture, width, height);
        }
        fixture.app.tasks.query = "zzz".into();
        fixture.app.refilter_tasks();
        let buffer = draw(&mut fixture, 60, 10);
        let content: String = (0..10).map(|y| row_text(&buffer, y)).collect();
        assert!(content.contains("No tasks match the current filters"), "{content}");
        assert!(content.contains("clear the filters"), "{content}");
        assert!(fixture.app.tasks.row_hits.is_empty());
        assert!(content.contains("0/0"), "{content}");
    }

    #[test]
    fn tiny_edit_geometry_and_mouse_auto_scroll_do_not_panic() {
        let mut fixture = GoldenApp::new();
        fixture.app.enter_edit_mode();
        fixture.app.editor.set_line_wrap(false);
        let backend = TestBackend::new(2, 2);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|frame| {
                let area = frame.area();
                let layout = editor::EditorLayout { area, inner_width: 0, inner_height: 0 };
                fixture.app.editor.editor_area = area;
                fixture.app.editor.set_view_size(0, 0);
                editor::render_editor(frame, editor::EditorView { theme: &fixture.app.state.theme, config: &fixture.app.state.config, editor: &fixture.app.editor, editing_mode: fixture.app.state.config.editor.mode, keymap: &fixture.app.state.keymap, zen_mode: false }, layout);
            })
            .unwrap();

        fixture.app.editor.editor_area = Rect::new(0, 0, 1, 1);
        assert_eq!(fixture.app.get_auto_scroll_direction(0), 0);
    }

    #[test]
    fn golden_document_snapshot_unicode_tables_links_and_inline_images() {
        let mut fixture = GoldenApp::with_content(
            "---\ntags: [golden, phase6]\ndate: 2026-08-21\n---\n# ASCII and\ttabs\n\nCombining e\u{301}, CJK 日本語, emoji 😀, and a [wide link 開く](https://example.test).\n\nA deliberately long wrapping line keeps ASCII, e\u{301}, 日本語, and 😀 coordinates stable across terminal rows.\n\n- [ ] task with [[fixture|wiki alias]]\n\n| left | centered 日本 | right 😀 |\n|:-----|:-------------:|---------:|\n| e\u{301} | [開く](https://example.test/table) | tabs\there |\n\nText before ![inline](missing.png) and after.\n",
        );
        assert_eq!(fixture.hash(100, 36), 5_338_808_220_996_147_233);
    }

    #[test]
    fn syntect_loads_only_for_a_visible_language_block_and_document_eviction_clears_results() {
        let mut content = String::from("# Lazy syntax\n\n");
        for line in 0..80 {
            content.push_str(&format!("plain line {line}\n"));
        }
        content.push_str("```rust\nfn main() { println!(\"visible\"); }\n```\n");
        let mut fixture = GoldenApp::with_content(&content);
        fixture.hash(70, 12);
        assert_eq!(fixture.app.syntax_service_status(), SyntaxServiceStatus::Unloaded);
        assert_eq!(fixture.app.memory_snapshot().syntax_definition_bytes, 0);
        fixture.app.document.content_cursor = fixture.app.document.content_items.iter().position(|item| matches!(item, crate::app::ContentItem::CodeLine { .. })).unwrap();
        fixture.app.state.focus = crate::app::Focus::Content;
        fixture.hash(70, 12);
        assert_eq!(fixture.app.syntax_service_status(), SyntaxServiceStatus::Loading);
        let deadline = Instant::now() + Duration::from_secs(10);
        while !fixture.app.poll_highlighter() && Instant::now() < deadline {
            std::thread::yield_now();
        }
        assert_eq!(fixture.app.syntax_service_status(), SyntaxServiceStatus::Ready);
        fixture.hash(70, 12);
        let loaded = fixture.app.memory_snapshot();
        assert!(loaded.syntax_definition_bytes > 0);
        assert!(loaded.syntax_result_cache_bytes > 0);
        fixture.app.enter_edit_mode();
        let evicted = fixture.app.memory_snapshot();
        assert_eq!(evicted.syntax_definition_bytes, loaded.syntax_definition_bytes);
        assert_eq!(evicted.syntax_result_cache_bytes, 0);
    }

    #[test]
    fn image_protocols_are_viewport_scoped_and_missing_protocol_falls_back_safely() {
        let id = NEXT_GOLDEN_ROOT.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("ekphos-image-lifecycle-{}-{id}", std::process::id()));
        let vault = root.join("vault");
        fs::create_dir_all(&vault).unwrap();
        let image_path = root.join("fixture.png");
        RgbaImage::from_pixel(32, 24, Rgba([20, 80, 160, 255])).save(&image_path).unwrap();
        let mut note = format!("# Images\n\n![fixture]({})\n", image_path.display());
        for line in 0..80 {
            note.push_str(&format!("plain line {line}\n"));
        }
        fs::write(vault.join("fixture.md"), note).unwrap();
        let config = Config { general: crate::config::GeneralConfig { welcome_shown: false, check_updates: false, ..Default::default() }, ..Default::default() };
        let dependencies = AppDependencies::headless(root.join("config"), root.join("cache"));
        let mut app = App::new_injected(config, vault, None, dependencies);
        app.images.picker = Some(Picker::halfblocks());
        app.state.focus = crate::app::Focus::Content;
        app.document.content_cursor = app.document.content_items.iter().position(|item| matches!(item, crate::app::ContentItem::Image { .. })).unwrap();
        let backend = TestBackend::new(80, 16);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal.draw(|frame| render(frame, &mut app)).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while app.image_has_background_work() && Instant::now() < deadline {
            app.poll_pending_images();
            std::thread::yield_now();
        }
        terminal.draw(|frame| render(frame, &mut app)).unwrap();
        assert_eq!(app.images.image_states.len(), 1);
        assert!(app.memory_snapshot().image_protocol_bytes > 0);
        app.document.content_cursor = app.document.content_items.len() - 1;
        terminal.draw(|frame| render(frame, &mut app)).unwrap();
        assert!(app.images.image_states.is_empty());
        assert_eq!(app.memory_snapshot().image_protocol_bytes, 0);
        app.images.picker = None;
        app.document.content_cursor = app.document.content_items.iter().position(|item| matches!(item, crate::app::ContentItem::Image { .. })).unwrap();
        terminal.draw(|frame| render(frame, &mut app)).unwrap();
        assert!(app.images.image_states.is_empty());
        assert!(app.memory_snapshot().image_decoded_bytes > 0);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn math_renders_without_content_focus_and_keeps_a_readable_terminal_fallback() {
        let mut fixture = GoldenApp::with_content("# Math\n\nInline $E = mc^2$ stays in the prose.\n\n$$\n\\frac{-b \\pm \\sqrt{b^2 - 4ac}}{2a}\n$$\n");
        assert_eq!(fixture.app.state.focus, crate::app::Focus::Sidebar);
        fixture.app.document.content_cursor = fixture.app.document.content_items.iter().position(|item| matches!(item, crate::app::ContentItem::MathBlock { .. })).unwrap();

        let backend = TestBackend::new(80, 18);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal.draw(|frame| render(frame, &mut fixture.app)).unwrap();
        let fallback = terminal.backend().buffer();
        let fallback_symbols = (0..fallback.area.height).flat_map(|y| (0..fallback.area.width).map(move |x| fallback[(x, y)].symbol())).collect::<String>();
        assert!(fallback_symbols.contains('∑'), "{fallback_symbols}");
        assert!(fallback_symbols.contains("\\frac"), "{fallback_symbols}");

        fixture.app.images.picker = Some(Picker::halfblocks());
        terminal.draw(|frame| render(frame, &mut fixture.app)).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while fixture.app.image_has_background_work() && Instant::now() < deadline {
            fixture.app.poll_pending_images();
            std::thread::yield_now();
        }
        terminal.draw(|frame| render(frame, &mut fixture.app)).unwrap();
        assert_eq!(fixture.app.images.image_states.len(), 2);
        assert!(fixture.app.images.image_states.keys().any(|key| key.starts_with("math:block:")));
        assert!(fixture.app.images.image_states.keys().any(|key| key.starts_with("math:inline:")));
        let memory = fixture.app.memory_snapshot();
        assert!(memory.image_decoded_bytes > 0);
        assert!(memory.image_protocol_bytes > 0);

        fixture.app.images.picker = None;
        terminal.draw(|frame| render(frame, &mut fixture.app)).unwrap();
        assert!(fixture.app.images.image_states.is_empty());
    }

    fn settle_images(fixture: &mut GoldenApp, terminal: &mut Terminal<TestBackend>) {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            terminal.draw(|frame| render(frame, &mut fixture.app)).unwrap();
            if !fixture.app.image_has_background_work() || Instant::now() > deadline {
                break;
            }
            while fixture.app.image_has_background_work() && Instant::now() < deadline {
                fixture.app.poll_pending_images();
                std::thread::yield_now();
            }
        }
        terminal.draw(|frame| render(frame, &mut fixture.app)).unwrap();
    }

    fn screen_text(terminal: &Terminal<TestBackend>) -> String {
        let buffer = terminal.backend().buffer();
        (0..buffer.area.height).map(|y| row_text(buffer, y)).collect::<Vec<_>>().join("\n")
    }

    const DIAGRAM_NOTE: &str = "# Diagrams\n\n```mermaid\nflowchart LR\n  A[Write] --> B[Render]\n```\n\n```mermaid\nsequenceDiagram\n  A->>B: hi\n```\n\n```mermaid\nnot a diagram\n```\n";

    #[test]
    fn mermaid_blocks_render_inline_and_keep_readable_fallbacks() {
        let mut fixture = GoldenApp::with_content(DIAGRAM_NOTE);
        let mut terminal = Terminal::new(TestBackend::new(100, 40)).unwrap();
        terminal.draw(|frame| render(frame, &mut fixture.app)).unwrap();
        let fallback = screen_text(&terminal);
        assert!(fallback.contains("◇ Flowchart"), "{fallback}");
        assert!(fallback.contains("A[Write] --> B[Render]"), "{fallback}");
        assert!(!fallback.contains("```"), "{fallback}");

        fixture.app.images.picker = Some(Picker::halfblocks());
        settle_images(&mut fixture, &mut terminal);
        let rendered = screen_text(&terminal);
        assert_eq!(fixture.app.images.image_states.keys().filter(|key| key.starts_with("diagram:block:")).count(), 2);
        assert!(rendered.contains("◇ Sequence diagram"), "{rendered}");
        assert!(rendered.contains("Couldn't render this diagram"), "{rendered}");
        assert!(rendered.contains("not a diagram"), "{rendered}");
        assert!(!rendered.contains("A[Write] --> B[Render]"), "{rendered}");

        fixture.app.state.focus = crate::app::Focus::Content;
        fixture.app.document.content_cursor = fixture.app.document.content_items.iter().position(|item| matches!(item, crate::app::ContentItem::Diagram { .. })).unwrap();
        terminal.draw(|frame| render(frame, &mut fixture.app)).unwrap();
        assert!(screen_text(&terminal).contains("Enter to explore"));

        fixture.app.images.picker = None;
        terminal.draw(|frame| render(frame, &mut fixture.app)).unwrap();
        assert!(fixture.app.images.image_states.is_empty());
    }

    #[test]
    fn toggling_a_task_keeps_rendered_blocks_and_folds_in_place() {
        let mut fixture = GoldenApp::with_content("# Tasks\n\n- [ ] ship it\n\n```mermaid\nflowchart LR\n  A[Write] --> B[Render]\n```\n\n$$\n\\frac{a}{b}\n$$\n\n> [!note]- Details\n> Hidden body\n");
        let note_path = fixture.root.join("vault").join("fixture.md");
        if let Some(note) = fixture.app.vault.notes.first_mut() {
            note.file_path = Some(note_path.clone());
        }
        fixture.app.images.picker = Some(Picker::halfblocks());
        let mut terminal = Terminal::new(TestBackend::new(100, 60)).unwrap();
        settle_images(&mut fixture, &mut terminal);
        let item_index = |app: &App, matches: fn(&crate::app::ContentItem) -> bool| app.document.content_items.iter().position(matches).unwrap();
        let task = item_index(&fixture.app, |item| matches!(item, crate::app::ContentItem::TaskItem { .. }));
        let callout = item_index(&fixture.app, |item| matches!(item, crate::app::ContentItem::Callout { .. }));
        fixture.app.toggle_callout_fold_at(callout);
        terminal.draw(|frame| render(frame, &mut fixture.app)).unwrap();
        let mut placements: Vec<String> = fixture.app.images.image_states.keys().cloned().collect();
        placements.sort();
        assert!(placements.iter().any(|key| key.starts_with("diagram:block:")), "{placements:?}");
        assert!(placements.iter().any(|key| key.starts_with("math:block:")), "{placements:?}");
        let diagram_key = placements.iter().find_map(|key| key.strip_prefix("diagram:block:").and_then(|rest| rest.split_once(':')).map(|(_, image_key)| image_key.to_string())).unwrap();
        let scene = fixture.app.diagram_scene(&diagram_key).unwrap();

        fixture.app.toggle_task_at(task);
        assert!(fs::read_to_string(&note_path).unwrap().contains("- [x] ship it"));
        assert!(!fixture.app.image_has_background_work());
        terminal.draw(|frame| render(frame, &mut fixture.app)).unwrap();

        assert!(!fixture.app.image_has_background_work());
        let mut after: Vec<String> = fixture.app.images.image_states.keys().cloned().collect();
        after.sort();
        assert_eq!(after, placements);
        assert!(std::sync::Arc::ptr_eq(&scene, &fixture.app.diagram_scene(&diagram_key).unwrap()));
        assert!(!fixture.app.is_callout_folded(callout));
        let screen = screen_text(&terminal);
        assert!(screen.contains("[x] ship it"), "{screen}");
        assert!(screen.contains("Hidden body"), "{screen}");
        assert!(!screen.contains("Rendering"), "{screen}");
    }

    #[test]
    fn diagram_viewer_renders_frames_that_follow_zoom_and_closes_cleanly() {
        let mut fixture = GoldenApp::with_content(DIAGRAM_NOTE);
        fixture.app.images.picker = Some(Picker::halfblocks());
        let mut terminal = Terminal::new(TestBackend::new(100, 40)).unwrap();
        settle_images(&mut fixture, &mut terminal);
        let first = fixture.app.diagram_item_indices()[0];
        assert!(fixture.app.open_diagram_viewer(first));
        assert_eq!(fixture.app.state.dialog, DialogState::DiagramViewer);
        settle_images(&mut fixture, &mut terminal);
        let screen = screen_text(&terminal);
        assert!(screen.contains("DIAGRAM"), "{screen}");
        assert!(screen.contains("Flowchart"), "{screen}");
        assert!(screen.contains("1 of 3"), "{screen}");
        assert!(screen.contains("Note theme"), "{screen}");
        let viewer = fixture.app.state.diagram_viewer.as_deref().unwrap();
        assert!(viewer.frame.is_some());
        assert!(!viewer.needs_fit);
        let fitted = viewer.frame.as_ref().unwrap().0;

        let viewer = fixture.app.state.diagram_viewer.as_deref_mut().unwrap();
        viewer.set_zoom(viewer.zoom * 3.0, None);
        viewer.pan_view_fraction(0.5, 0.0);
        terminal.draw(|frame| render(frame, &mut fixture.app)).unwrap();
        let zoomed = fixture.app.state.diagram_viewer.as_deref().unwrap().frame.as_ref().unwrap().0;
        assert!(zoomed.zoom > fitted.zoom);
        assert_ne!(zoomed.center, fitted.center);
        assert!(screen_text(&terminal).contains('━'), "zoomed views show a horizontal scrollbar");

        fixture.app.state.diagram_viewer.as_deref_mut().unwrap().style = 1;
        settle_images(&mut fixture, &mut terminal);
        assert!(screen_text(&terminal).contains("Light"));
        assert!(fixture.app.state.diagram_viewer.as_deref().unwrap().frame.is_some());

        fixture.app.step_diagram_viewer(1);
        settle_images(&mut fixture, &mut terminal);
        let screen = screen_text(&terminal);
        assert!(screen.contains("Sequence diagram") && screen.contains("2 of 3"), "{screen}");
        assert_eq!(fixture.app.state.diagram_viewer.as_deref().unwrap().style, 1);

        fixture.app.step_diagram_viewer(1);
        settle_images(&mut fixture, &mut terminal);
        assert!(screen_text(&terminal).contains("Couldn't render this diagram"));

        fixture.app.close_diagram_viewer();
        assert_eq!(fixture.app.state.dialog, DialogState::None);
        assert!(fixture.app.state.diagram_viewer.is_none());
        terminal.draw(|frame| render(frame, &mut fixture.app)).unwrap();
    }

    #[test]
    fn math_beyond_the_decoded_image_budget_stays_rendered_without_reload_churn() {
        let equation = r"Q_{m,INDEX} =\underbrace{\frac{C_{0,i}}{2}\sum_{n=1}^{N}\psi_{n,i}\,\omega_{n}}_{S_{sc,i}} +\underbrace{\frac{C_{f,i}}{2}\sum_{n=1}^{N}\psi_{n,i}\,\omega_{n}}_{S_{f,i}} +\frac{S_{m,i}}{\sigma_{t,i}} =S_{sc,i}+S_{f,i}+\frac{S_{m,i}}{\sigma_{t,i}}";
        let mut content = String::from("# Budget\n\n");
        for index in 0..8 {
            content.push_str(&format!("$$\n{}\n$$\n\n", equation.replace("INDEX", &index.to_string())));
        }
        let mut fixture = GoldenApp::with_content(&content);
        fixture.app.images.picker = Some(Picker::halfblocks());
        let backend = TestBackend::new(100, 40);
        let mut terminal = Terminal::new(backend).unwrap();
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            terminal.draw(|frame| render(frame, &mut fixture.app)).unwrap();
            if !fixture.app.image_has_background_work() || Instant::now() > deadline {
                break;
            }
            while fixture.app.image_has_background_work() && Instant::now() < deadline {
                fixture.app.poll_pending_images();
                std::thread::yield_now();
            }
        }
        assert!(fixture.app.images.worker.stats().decoded_entries < 8, "fixture must exceed the decoded image budget");
        for _ in 0..3 {
            terminal.draw(|frame| render(frame, &mut fixture.app)).unwrap();
            assert!(!fixture.app.image_has_background_work());
        }
        let buffer = terminal.backend().buffer();
        let symbols = (0..buffer.area.height).flat_map(|y| (0..buffer.area.width).map(move |x| buffer[(x, y)].symbol())).collect::<String>();
        assert!(!symbols.contains("Rendering equation"), "{symbols}");
        assert!(fixture.app.images.image_states.keys().any(|key| key.starts_with("math:block:")));
    }

    #[test]
    fn links_after_rendered_inline_math_keep_their_click_target() {
        let mut fixture = GoldenApp::with_content("# Math link\n\nBefore $\\frac{a}{b}$ [docs](https://example.test) after.\n");
        fixture.app.images.picker = Some(Picker::halfblocks());
        let backend = TestBackend::new(100, 16);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal.draw(|frame| render(frame, &mut fixture.app)).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while fixture.app.image_has_background_work() && Instant::now() < deadline {
            fixture.app.poll_pending_images();
            std::thread::yield_now();
        }
        terminal.draw(|frame| render(frame, &mut fixture.app)).unwrap();

        let item_index = fixture.app.document.content_items.iter().position(|item| item.source_line() == 2).unwrap();
        let item_area = fixture.app.state.content_item_rects.iter().find_map(|(index, rect)| (*index == item_index).then_some(*rect)).unwrap();
        let math_width = fixture.app.images.image_states.iter().find_map(|(key, state)| key.starts_with(&format!("math:inline:{item_index}:0:")).then_some(state.size.width)).unwrap();
        let link_x = item_area.x + 2 + "Before ".width() as u16 + math_width + 1;
        assert_eq!(content_item_click_col(&fixture.app, item_index, item_area, link_x, item_area.y), None);
        let text_row = item_area.y + item_area.height.saturating_sub(1);
        let rendered_col = content_item_click_col(&fixture.app, item_index, item_area, link_x, text_row).unwrap();
        assert_eq!(fixture.app.find_clicked_link_at_col(item_index, rendered_col).as_deref(), Some("https://example.test"));
    }

    #[test]
    fn unicode_and_tab_link_click_columns_use_terminal_cells() {
        let fixture = GoldenApp::with_content("# Clicks\n\nASCII e\u{301} 日本 😀\t[開く](https://example.test) tail\n");
        let item = fixture.app.document.content_items.iter().position(|item| item.source_line() == 2).unwrap();
        let links = fixture.app.item_links_at(item);
        assert_eq!(links.len(), 1);
        assert_eq!((links[0].2, links[0].3), (19, 23));
        assert_eq!(fixture.app.find_clicked_link_at_col(item, 21).as_deref(), Some("https://example.test"));
        assert_eq!(fixture.app.find_clicked_link_at_col(item, 24).as_deref(), Some("https://example.test"));
        assert_eq!(fixture.app.find_clicked_link_at_col(item, 25), None);
    }

    #[test]
    fn golden_onboarding_dialog_100x30() {
        let mut fixture = GoldenApp::new();
        fixture.app.state.dialog = DialogState::Onboarding;
        assert_eq!(fixture.hash(100, 30), 2_654_832_155_799_629_181);
    }

    #[test]
    fn golden_create_document_dialog_72x22() {
        let mut fixture = GoldenApp::new();
        fixture.app.state.dialog = DialogState::CreateDocument(crate::vault::VaultFileKind::Markdown);
        fixture.app.state.input_buffer = "deterministic-note".to_string();
        assert_eq!(fixture.hash(72, 22), 18_444_595_122_266_644_809);
    }

    #[test]
    fn changelog_modal_renders_announcement_before_summary() {
        let mut fixture = GoldenApp::new();
        fixture.app.open_changelog();
        let buffer = draw_changelog(&mut fixture, "0.50.10", 80, 24);
        let content = (0..24).map(|y| row_text(&buffer, y)).collect::<String>();
        assert!(content.contains("What's new in Ekphos"), "{content}");
        let announcement = content.find("Announcement").expect("announcement heading");
        let summary = content.find("Summary").expect("summary heading");
        assert!(announcement < summary, "{content}");

        let [(link_area, url)] = fixture.app.state.changelog_links.as_slice() else {
            panic!("expected one changelog link, got {:?}", fixture.app.state.changelog_links);
        };
        assert_eq!(url, "https://discord.gg/XBDstnqXVb");
        assert!(link_area.width > 0, "Discord link should be visible and clickable");
        let link_cell = &buffer[(link_area.x, link_area.y)];
        assert_eq!(link_cell.fg, fixture.app.state.theme.content.link);
        assert_eq!(link_cell.bg, fixture.app.state.theme.flat.surface_raised);
        assert!(link_cell.modifier.contains(ratatui::style::Modifier::UNDERLINED));
        let announcement_row = (0..24).find(|&y| row_text(&buffer, y).contains("Announcement")).expect("announcement row");
        let announcement_x = column_of(&buffer, announcement_row, "A").expect("announcement column");
        let card_x = (0..80).find(|&x| buffer[(x, announcement_row)].bg == fixture.app.state.theme.flat.surface_raised).expect("announcement card edge");
        assert_eq!(announcement_x, card_x + 2, "announcement copy should have two columns of internal padding");
        let card_top = (0..24).find(|&y| buffer[(card_x, y)].bg == fixture.app.state.theme.flat.surface_raised).expect("announcement card top");
        assert_eq!(announcement_row, card_top + 1, "announcement card should have one row of top padding");

        let footer_row = (0..24).find(|&y| row_text(&buffer, y).contains("Open Discord")).expect("footer row");
        let footer_gap = (3..77).map(|x| buffer[(x, footer_row - 1)].symbol()).collect::<String>();
        assert!(footer_gap.trim().is_empty(), "footer should have a blank row above it: {footer_gap:?}");

        let _ = draw(&mut fixture, 40, 12);
    }

    #[test]
    fn default_panel_layout_keeps_twenty_percent_sides_and_center_minimum() {
        let config = Config::default();
        assert_eq!(main_layout_constraints(false, false, false, config.effective_sidebar_width_percent(), config.effective_outline_width_percent(),), [Constraint::Percentage(20), Constraint::Min(20), Constraint::Percentage(20),]);
    }

    #[test]
    fn custom_panel_layout_uses_independent_effective_widths() {
        let config = Config { general: crate::config::GeneralConfig { sidebar_width_percent: 30, outline_width_percent: 140, ..Default::default() }, ..Default::default() };
        assert_eq!(main_layout_constraints(false, false, false, config.effective_sidebar_width_percent(), config.effective_outline_width_percent(),), [Constraint::Percentage(30), Constraint::Min(20), Constraint::Percentage(95),]);
    }

    #[test]
    fn collapsed_panels_override_configured_widths() {
        assert_eq!(main_layout_constraints(false, true, true, 35, 45), [Constraint::Length(0), Constraint::Min(20), Constraint::Length(5),]);
    }

    #[test]
    fn toggling_sidebar_hides_it_completely_and_minimized_sidebar_centers_count() {
        let mut fixture = flat_fixture();
        fixture.app.toggle_sidebar_collapsed();
        assert!(fixture.app.state.sidebar_collapsed);
        assert_eq!(fixture.app.state.focus, crate::app::Focus::Content);
        let buffer = draw(&mut fixture, 100, 30);
        assert_eq!(fixture.app.state.sidebar_area, Rect::default());
        assert_eq!(fixture.app.state.content_area.x, 1);
        assert!(!row_text(&buffer, 1).contains("Notes"));

        // Minimized via narrow width (< 10%) centers the icon and count cleanly.
        fixture.app.toggle_sidebar_collapsed();
        fixture.app.state.config.sidebar_width_percent = 5;
        let buffer = draw(&mut fixture, 100, 30);
        let icon_y = (0..28).find(|&y| (0..5).any(|x| buffer[(x, y)].symbol() == "≡")).expect("minimized icon");
        assert_eq!(buffer[(2, icon_y)].symbol(), "≡", "icon should be centered in 5-col strip");
        assert_eq!(buffer[(2, icon_y + 1)].symbol(), "1", "count should be centered in 5-col strip");
    }

    #[test]
    fn widths_below_ten_percent_use_minimized_constraints() {
        assert_eq!(main_layout_constraints(false, false, false, 9, 5), [Constraint::Length(5), Constraint::Min(20), Constraint::Length(5),]);
        assert_eq!(main_layout_constraints(false, false, false, 10, 10), [Constraint::Percentage(10), Constraint::Min(20), Constraint::Percentage(10),]);
    }

    #[test]
    fn zen_mode_overrides_configured_and_collapsed_widths() {
        assert_eq!(main_layout_constraints(true, true, false, 35, 45), [Constraint::Length(0), Constraint::Min(20), Constraint::Length(0),]);
    }

    #[test]
    fn wide_layout_applies_independent_panel_percentages() {
        let chunks = Layout::default().direction(Direction::Horizontal).constraints(main_layout_constraints(false, false, false, 25, 15)).split(Rect::new(0, 0, 200, 20));
        assert_eq!(chunks[0].width, 50);
        assert_eq!(chunks[1].width, 120);
        assert_eq!(chunks[2].width, 30);
    }

    #[test]
    fn narrow_layout_retains_center_panel_minimum() {
        let chunks = Layout::default().direction(Direction::Horizontal).constraints(main_layout_constraints(false, false, false, 95, 95)).split(Rect::new(0, 0, 40, 20));
        assert!(chunks[1].width >= 20);
        assert_eq!(chunks.iter().map(|chunk| chunk.width).sum::<u16>(), 40);
    }

    #[test]
    fn launch_scan_renders_centered_loading_screen_without_panels_or_status_bar() {
        let mut fixture = GoldenApp::new();
        let _keep_open = fixture.app.set_test_vault_scan(crate::app::VaultScanKind::Launch, 428);
        let buffer = draw(&mut fixture, 100, 30);

        assert_eq!(fixture.app.state.sidebar_area, Rect::default());
        assert_eq!(fixture.app.state.content_area, Rect::default());
        assert_eq!(fixture.app.state.outline_area, Rect::default());

        let status_row = (0..30).find(|&y| row_text(&buffer, y).contains("Loading 428 notes...")).expect("centered loading status row");
        assert!((12..=15).contains(&status_row), "loading status should be vertically centered, got row {status_row}");
        let path_row = row_text(&buffer, status_row + 1);
        assert!(path_row.contains("/fixture/vault"), "loading path should appear below status: {path_row:?}");
        let cancel_row = row_text(&buffer, status_row + 3);
        assert!(cancel_row.contains("Press Esc to cancel"), "cancel hint should appear below path: {cancel_row:?}");

        let status_start = column_of(&buffer, status_row, "⠋").expect("spinner column");
        assert!(status_start > 25 && status_start < 55, "loading status should be horizontally centered, got col {status_start}");

        for y in 0..30 {
            let line = row_text(&buffer, y);
            assert!(!line.contains("ekphos"), "bottom status bar should not render during initial directory load (row {y}: {line:?})");
            assert!(!line.contains("Outline"), "outline panel should not render during initial directory load (row {y}: {line:?})");
            assert!(!line.contains("┌") && !line.contains("│"), "panel borders should not render during initial directory load (row {y}: {line:?})");
        }

        // Tiny terminals and zero-document state should render cleanly without panicking.
        let _keep_empty = fixture.app.set_test_vault_scan(crate::app::VaultScanKind::Launch, 0);
        let small = draw(&mut fixture, 24, 5);
        assert!((0..5).any(|y| row_text(&small, y).contains("Loading directory...")));
        let _ = draw(&mut fixture, 10, 1);
    }

    #[test]
    fn refresh_scan_keeps_three_panels_and_status_bar_indicator() {
        let mut fixture = GoldenApp::new();
        let _keep_open = fixture.app.set_test_vault_scan(crate::app::VaultScanKind::Refresh, 12);
        let buffer = draw(&mut fixture, 100, 30);

        assert_ne!(fixture.app.state.sidebar_area, Rect::default());
        assert_ne!(fixture.app.state.content_area, Rect::default());
        assert_ne!(fixture.app.state.outline_area, Rect::default());
        let bottom = row_text(&buffer, 29);
        assert!(bottom.contains("scanning 12 notes"), "refresh scan should still show in status bar: {bottom:?}");
    }
}
