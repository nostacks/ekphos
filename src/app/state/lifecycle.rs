use super::*;

impl App {
    pub fn new() -> Self {
        let config_exists = Config::exists();
        let config = Config::load_or_create();
        AppBuilder::configured(config, !config_exists).build()
    }

    /// Create a new App instance with an optional initial path.
    /// If the path is a directory, it becomes the notes directory.
    /// If the path is a file, its parent becomes the notes directory and the file is selected.
    pub fn new_with_path(initial_path: Option<PathBuf>) -> Self {
        let initial_path = match initial_path {
            Some(path) => path,
            None => return Self::new(),
        };
        let (notes_dir, target_file) = if initial_path.is_dir() {
            (initial_path, None)
        } else if initial_path.is_file() {
            let parent = initial_path.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| initial_path.clone());
            (parent, Some(initial_path))
        } else {
            return Self::new();
        };
        let mut config = Config::load_or_create();
        config.opened_dir = Some(notes_dir);
        AppBuilder::explicit(config, target_file).build()
    }

    /// Construct an application without consulting process-global config,
    /// cache, clipboard, clock, or network state.
    pub fn new_injected(mut config: Config, vault_path: PathBuf, target_file: Option<PathBuf>, dependencies: AppDependencies) -> Self {
        config.opened_dir = Some(vault_path);
        AppBuilder::injected(config, target_file, dependencies).build()
    }

    /// Select a note by its file path, expanding collapsed ancestors as needed.
    pub fn select_note_by_path(&mut self, target_path: &PathBuf) -> bool {
        let Some(note_idx) = self.vault.notes.iter().position(|note| note.file_path.as_ref() == Some(target_path)) else {
            return false;
        };
        self.go_to_note_without_history(note_idx, Some(0), Some(0))
    }

    pub fn reload_on_focus(&mut self) {
        if self.editor.mode == Mode::Edit {
            return;
        }
        let scroll_offset = self.document.content_scroll_offset;
        let content_cursor = self.document.content_cursor;
        self.load_notes_from_dir();
        self.update_content_items();
        self.refresh_changed_images();
        let len = self.document.content_items.len();
        self.document.content_cursor = content_cursor.min(len.saturating_sub(1));
        self.document.content_scroll_offset = if len == 0 { 0 } else { scroll_offset.clamp(1, len) };
        self.update_outline();
    }

    pub fn reload_config(&mut self) {
        if self.editor.mode == Mode::Edit {
            return;
        }
        let mut config = Config::load_from_dir(&self.dependencies.config_dir);
        config.opened_dir = self.state.config.opened_dir.clone();
        match Keymap::from_config(&config.keybindings) {
            Ok(mut keymap) => {
                keymap.reset_pending();
                self.state.keymap = keymap;
                self.state.keybinding_warning = None;
            }
            Err(error) => {
                self.state.keymap.reset_pending();
                self.state.keybinding_warning = Some(KeybindingWarning::new(error, KeybindingFallback::Previous));
            }
        }
        self.state.appearance = self.dependencies.appearance_for(&config);
        self.state.config = config;
        let theme_name = self.active_theme_name().to_string();
        self.state.theme = Theme::from_name_in(&theme_name, &Config::themes_dir_in(&self.dependencies.config_dir));
        self.editor.set_line_wrap(self.state.config.editor.line_wrap);
        self.editor.set_tab_width(self.state.config.editor.tab_width);
        self.editor.set_padding(self.state.config.editor.left_padding, self.state.config.editor.right_padding);
        self.editor.set_line_number_mode(self.state.config.editor.line_numbers);
        self.editor.set_scrolloff(self.state.config.editor.scrolloff as usize);
        self.update_editor_block();
        self.editor.set_selection_style(Style::default().fg(self.state.theme.foreground).bg(self.state.theme.selection));
        self.sync_syntax_theme(&theme_name);
        self.state.syntax_service.clear_results();
        self.state.syntax_service.retry();
        self.load_notes_from_dir();
        self.update_content_items();
        self.update_outline();
    }

    pub fn open_changelog(&mut self) {
        self.state.changelog_scroll = 0;
        self.state.changelog_links.clear();
        self.state.show_changelog = true;
    }

    pub fn dismiss_changelog(&mut self) {
        self.state.show_changelog = false;
        self.state.changelog_scroll = 0;
        self.state.changelog_links.clear();
        let current_version = env!("CARGO_PKG_VERSION");
        if self.state.config.last_seen_changelog_version.as_deref() == Some(current_version) {
            return;
        }
        self.state.config.last_seen_changelog_version = Some(current_version.to_string());
        if let Err(error) = self.state.config.save_to_dir(&self.dependencies.config_dir) {
            self.show_error_toast(format!("Could not remember the dismissed changelog: {error}"));
        }
    }

    pub fn active_theme_name(&self) -> &str {
        self.state.config.active_theme(self.state.appearance)
    }

    /// Swap the active runtime theme without touching config or reloading notes
    /// from disk. Content/editor views read `self.state.theme` live each frame, so the
    /// whole UI re-skins on the next render, and the code-block highlighter is
    /// re-resolved for the new theme.
    /// Used for both live preview and final apply in the theme selector.
    pub(super) fn apply_theme_named(&mut self, name: &str) {
        self.state.theme = Theme::from_name_in(name, &Config::themes_dir_in(&self.dependencies.config_dir));
        self.sync_syntax_theme(name);
        self.update_editor_block();
        self.editor.set_selection_style(Style::default().fg(self.state.theme.foreground).bg(self.state.theme.selection));
        self.state.needs_full_clear = true;
    }

    /// Open the theme selector modal (Ctrl+T). Snapshots the current theme so it
    /// can be restored on cancel, and pre-selects the active theme.
    pub fn open_theme_selector(&mut self) {
        if self.editor.mode != Mode::Normal {
            return;
        }
        let themes = ThemeFile::list_available_in(&Config::themes_dir_in(&self.dependencies.config_dir));
        if themes.is_empty() {
            return;
        }
        let original_theme_name = self.active_theme_name().to_string();
        let selected = themes.iter().position(|t| t.name == original_theme_name).unwrap_or(0);
        let style = self.state.config.style;
        self.state.theme_picker = Some(ThemePicker { themes, selected, scroll_offset: 0, style, original_theme_name, original_style: style, syntax_themes: self.state.config.syntax_themes.clone() });
        self.state.dialog = DialogState::ThemeSelector;
        self.ensure_highlighter();
    }

    pub fn theme_selector_cycle_syntax(&mut self, forward: bool) {
        let Some(names) = self.get_highlighter().map(|highlighter| highlighter.theme_names().map(str::to_string).collect::<Vec<_>>()) else {
            return;
        };
        let Some(picker) = self.state.theme_picker.as_mut() else {
            return;
        };
        let Some(theme_name) = picker.themes.get(picker.selected).map(|entry| entry.name.clone()) else {
            return;
        };
        let len = names.len() + 1;
        let current = picker.syntax_themes.get(&theme_name).and_then(|chosen| names.iter().position(|name| name == chosen)).map_or(0, |index| index + 1);
        let next = if forward { (current + 1) % len } else { (current + len - 1) % len };
        match next.checked_sub(1).and_then(|index| names.get(index)) {
            Some(name) => {
                picker.syntax_themes.insert(theme_name.clone(), name.clone());
            }
            None => {
                picker.syntax_themes.remove(&theme_name);
            }
        }
        self.sync_syntax_theme(&theme_name);
    }

    fn apply_style_mode(&mut self, style: StyleMode) {
        if self.state.config.style == style {
            return;
        }
        self.state.config.style = style;
        self.update_editor_block();
        self.state.needs_full_clear = true;
    }

    pub fn theme_selector_toggle_style(&mut self) {
        let Some(picker) = self.state.theme_picker.as_mut() else {
            return;
        };
        picker.style = picker.style.toggled();
        let style = picker.style;
        self.apply_style_mode(style);
    }
    pub(super) fn preview_selected_theme(&mut self) {
        if let Some(name) = self.state.theme_picker.as_ref().and_then(|picker| picker.themes.get(picker.selected)).map(|entry| entry.name.clone()) {
            self.apply_theme_named(&name);
        }
    }

    pub fn theme_selector_select_next(&mut self) {
        let Some(picker) = self.state.theme_picker.as_mut() else {
            return;
        };
        let len = picker.themes.len();
        if len == 0 {
            return;
        }
        picker.selected = (picker.selected + 1) % len;
        self.preview_selected_theme();
    }

    pub fn theme_selector_select_prev(&mut self) {
        let Some(picker) = self.state.theme_picker.as_mut() else {
            return;
        };
        let len = picker.themes.len();
        if len == 0 {
            return;
        }
        picker.selected = if picker.selected == 0 { len - 1 } else { picker.selected - 1 };
        self.preview_selected_theme();
    }

    /// Persist the highlighted theme to config and close the modal.
    pub fn confirm_theme_selection(&mut self) {
        if let Some(picker) = self.state.theme_picker.take() {
            self.apply_style_mode(picker.style);
            self.state.config.syntax_themes = picker.syntax_themes;
            if let Some(entry) = picker.themes.get(picker.selected) {
                let name = entry.name.clone();
                self.state.config.set_active_theme(self.state.appearance, name.clone());
                self.apply_theme_named(&name);
                let label = match self.state.config.theme_mode(self.state.appearance) {
                    Some(Appearance::Dark) => "Dark theme",
                    Some(Appearance::Light) => "Light theme",
                    None => "Theme",
                };
                self.state.status_message = Some(format!("{label}: {} · Style: {} · Syntax: {}", name, picker.style.display_name(), self.syntax_theme_label(&name)));
            }
            let _ = self.state.config.save_to_dir(&self.dependencies.config_dir);
        }
        self.state.dialog = DialogState::None;
    }

    /// Restore the theme that was active when the modal opened and close it.
    pub fn cancel_theme_selection(&mut self) {
        if let Some(picker) = self.state.theme_picker.take() {
            self.apply_style_mode(picker.original_style);
            if !picker.original_theme_name.is_empty() {
                self.apply_theme_named(&picker.original_theme_name);
            }
        }
        self.state.dialog = DialogState::None;
    }

    /// Journal mode (`t`): open today's daily note, creating it in the
    /// configured journal directory and local-year subdirectory when needed.
    /// A same-day root-level journal from an older version is opened in place.
    pub fn open_or_create_journal(&mut self) {
        if self.editor.mode != Mode::Normal {
            return;
        }
        let notes_dir = self.state.config.notes_path();
        let date = self.dependencies.clock.today();
        let entry = match crate::vault::journal::open_or_create_entry(&notes_dir, &self.state.config.journal_dir, date) {
            Ok(entry) => entry,
            Err(error) => {
                self.state.status_message = Some(format!("Journal failed: {error}"));
                return;
            }
        };
        let display_path = entry.path.strip_prefix(&notes_dir).unwrap_or(&entry.path).display().to_string();
        self.load_notes_from_dir();
        if self.select_note_by_path(&entry.path) {
            let action = match entry.action {
                crate::vault::journal::JournalEntryAction::Created => "Created",
                crate::vault::journal::JournalEntryAction::Opened => "Opened",
            };
            self.state.status_message = Some(format!("{action} {display_path}"));
            self.state.focus = Focus::Content;
        } else {
            self.state.status_message = Some(format!("Journal failed to load: {display_path}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_ROOT: AtomicU64 = AtomicU64::new(0);

    #[test]
    fn unseen_changelog_is_persisted_on_dismiss_and_can_be_reopened() {
        let id = NEXT_ROOT.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("ekphos-changelog-{}-{id}", std::process::id()));
        let vault = root.join("vault");
        let config_dir = root.join("config");
        let cache_dir = root.join("cache");
        fs::create_dir_all(&vault).unwrap();
        fs::write(vault.join("note.md"), "# Note\n").unwrap();

        let config = Config { general: crate::config::GeneralConfig { last_seen_changelog_version: None, ..Default::default() }, ..Default::default() };
        let dependencies = AppDependencies::headless(config_dir.clone(), cache_dir.clone());
        let mut app = App::new_injected(config, vault.clone(), None, dependencies);
        assert!(app.state.show_changelog);

        app.dismiss_changelog();
        assert!(!app.state.show_changelog);
        let saved = Config::load_from_dir(&config_dir);
        assert_eq!(saved.last_seen_changelog_version.as_deref(), Some(env!("CARGO_PKG_VERSION")));

        let dependencies = AppDependencies::headless(config_dir, cache_dir);
        let mut restarted = App::new_injected(saved, vault, None, dependencies);
        assert!(!restarted.state.show_changelog);
        restarted.open_changelog();
        assert!(restarted.state.show_changelog);
        assert_eq!(restarted.state.changelog_scroll, 0);

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn opening_a_folder_keeps_the_configured_notes_dir() {
        let id = NEXT_ROOT.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("ekphos-opened-dir-{}-{id}", std::process::id()));
        let vault = root.join("vault");
        let config_dir = root.join("config");
        fs::create_dir_all(&vault).unwrap();
        fs::write(vault.join("note.md"), "# Note\n").unwrap();

        let config = Config { general: crate::config::GeneralConfig { notes_dir: "~/Documents/ekphos".to_string(), last_seen_changelog_version: None, ..Default::default() }, ..Default::default() };
        config.save_to_dir(&config_dir).unwrap();
        let dependencies = AppDependencies::headless(config_dir.clone(), root.join("cache"));
        let mut app = App::new_injected(config, vault.clone(), None, dependencies);
        assert_eq!(app.state.config.notes_path(), vault);

        app.dismiss_changelog();
        assert_eq!(Config::load_from_dir(&config_dir).notes_dir, "~/Documents/ekphos");

        app.reload_config();
        assert_eq!(app.state.config.notes_path(), vault);

        let _ = fs::remove_dir_all(root);
    }
}
