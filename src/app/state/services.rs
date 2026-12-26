use super::*;

pub struct BackgroundActivity {
    pub redraw: bool,
    pub has_work: bool,
    pub poll_timeout: std::time::Duration,
}

impl App {
    pub fn poll_background(&mut self) -> BackgroundActivity {
        let scan_changed = self.poll_vault_scan();
        let base_changed = self.poll_base_evaluation();
        let structured_changed = self.poll_structured_vault();
        let pending_images = self.pending_image_count();
        let syntax_status = self.syntax_service_status();
        let indexing = self.search.indexing_in_progress;
        let content_search = self.is_content_search_in_progress();
        let images_changed = self.poll_pending_images();
        let syntax_changed = self.poll_highlighter();
        self.poll_content_search();
        self.poll_index_build();
        let graph_changed = self.poll_graph_workers();
        let highlight_changed = self.poll_highlight_worker();
        let tasks_changed = self.poll_task_scan();
        let cleared = std::mem::take(&mut self.state.needs_full_clear);
        let toast_changed = self.tick_toast();
        let auto_locked = self.check_auto_lock();
        let snow_changed = self.poll_welcome_snow();
        let redraw = scan_changed
            || base_changed
            || structured_changed
            || images_changed
            || self.pending_image_count() < pending_images
            || syntax_changed
            || self.syntax_service_status() != syntax_status
            || (indexing && !self.search.indexing_in_progress)
            || (content_search && !self.is_content_search_in_progress())
            || graph_changed
            || highlight_changed
            || tasks_changed
            || cleared
            || toast_changed
            || auto_locked
            || snow_changed;
        let highlight_work = self.has_highlight_work();
        let base_work = self.base_evaluation_pending();
        let structured_work = self.editor.mode == Mode::Normal && self.active_document_kind() == Some(crate::vault::VaultFileKind::Base);
        let auto_lock_interval = self.auto_lock_poll_interval();
        let snow_interval = self.welcome_snow_poll_interval();
        let has_work = self.is_scanning_vault()
            || structured_work
            || base_work
            || self.image_has_background_work()
            || self.syntax_service_status() == crate::syntax_service::SyntaxServiceStatus::Loading
            || self.editor.mouse_button_held
            || self.is_content_search_in_progress()
            || self.search.indexing_in_progress
            || self.graph_has_background_work()
            || self.tasks.loading
            || highlight_work
            || self.state.toast.is_some()
            || auto_lock_interval.is_some()
            || snow_interval.is_some();
        let mut poll_timeout = if highlight_work || base_work {
            std::time::Duration::from_millis(1)
        } else if self.is_launch_scanning() {
            std::time::Duration::from_millis(16)
        } else if self.editor.mouse_button_held {
            std::time::Duration::from_millis(33)
        } else if structured_work {
            std::time::Duration::from_millis(250)
        } else if let Some(interval) = auto_lock_interval {
            interval
        } else {
            std::time::Duration::from_millis(100)
        };
        for interval in [auto_lock_interval, snow_interval].into_iter().flatten() {
            poll_timeout = poll_timeout.min(interval);
        }
        BackgroundActivity { redraw, has_work, poll_timeout }
    }

    pub fn resolve_image_path(&self, path: &str) -> Option<PathBuf> {
        let normalized = normalize_image_destination(path);
        let path = normalized.as_str();
        if path.starts_with("http://") || path.starts_with("https://") {
            return Some(PathBuf::from(path));
        }
        let path_buf = if let Some(relative) = path.strip_prefix("~/") {
            if let Some(home) = dirs::home_dir() {
                home.join(relative)
            } else {
                PathBuf::from(path)
            }
        } else if path == "~" {
            dirs::home_dir().unwrap_or_else(|| PathBuf::from(path))
        } else {
            PathBuf::from(path)
        };
        if path_buf.is_absolute() && path_buf.exists() {
            return Some(path_buf);
        }
        if let Some(note) = self.current_note() {
            if let Some(ref file_path) = note.file_path {
                if let Some(note_dir) = file_path.parent() {
                    let resolved = note_dir.join(&path_buf);
                    if resolved.exists() {
                        return Some(resolved);
                    }
                }
            }
        }
        if path_buf.exists() {
            return Some(path_buf);
        }
        None
    }

    /// Poll the bounded image worker pool. Completed stale-document work is
    /// discarded by the service before it reaches application state.
    pub fn poll_pending_images(&mut self) -> bool {
        let changed = self.images.worker.poll();
        if changed {
            // Decoded inline equations replace their source text with an
            // image-sized placeholder, which can change prose wrapping.
            self.document.content_render_scratch.item_text_heights.clear();
            self.trim_image_memory();
        }
        changed
    }

    pub fn cache_image(&mut self, key: &str, image: DynamicImage) {
        let _ = self.images.worker.insert_ready(key, image);
        self.trim_image_memory();
    }

    pub fn get_cached_image(&mut self, key: &str) -> Option<DynamicImage> {
        self.images.worker.load_cached_now(key)
    }

    pub fn is_image_cached(&self, key: &str) -> bool {
        self.images.worker.is_cached_on_disk(key)
    }

    pub fn is_image_pending(&self, key: &str) -> bool {
        self.images.worker.is_pending(key)
    }

    pub fn pending_image_count(&self) -> usize {
        self.images.worker.stats().pending_requests
    }

    pub fn image_has_background_work(&self) -> bool {
        self.pending_image_count() > 0
    }

    pub fn start_remote_image_fetch(&mut self, url: &str) {
        self.images.worker.request_remote(url, url);
    }
    pub fn request_image_load(&mut self, key: &str, resolved_path: Option<&std::path::Path>, remote_url: Option<&str>) {
        if let Some(url) = remote_url {
            self.images.worker.request_remote(key, url);
        } else if let Some(path) = resolved_path {
            self.images.worker.request_local(key, path.to_path_buf());
        }
    }
    pub fn request_math_image(&mut self, key: &str, latex: String, color: [u8; 3], style: crate::image_service::MathRenderStyle) {
        self.images.worker.request_math(key, latex, color, style);
    }
    pub fn request_diagram(&mut self, key: &str, source: String, style: crate::diagram::DiagramStyle) {
        self.images.worker.request_diagram(key, source, style);
    }
    pub fn diagram_dimensions(&self, key: &str) -> Option<(f32, f32)> {
        self.images.worker.diagram_dimensions(key)
    }
    pub fn diagram_scene(&mut self, key: &str) -> Option<Arc<crate::diagram::DiagramScene>> {
        self.images.worker.diagram(key)
    }
    pub fn image_failure(&self, key: &str) -> Option<&str> {
        self.images.worker.failure(key)
    }
    pub fn decoded_image(&mut self, key: &str) -> Option<Arc<DynamicImage>> {
        self.images.worker.decoded(key)
    }
    pub fn math_metrics(&self, key: &str) -> Option<crate::image_service::MathMetrics> {
        self.images.worker.math_metrics(key)
    }
    pub fn reload_image(&mut self, key: &str) {
        self.images.worker.reload(key);
    }

    pub fn image_load_failed(&self, key: &str) -> bool {
        self.images.worker.is_failed(key)
    }
    pub fn begin_image_frame(&mut self) {
        self.images.render_epoch = self.images.render_epoch.wrapping_add(1);
        if self.images.render_epoch == 0 {
            self.images.render_epoch = 1;
        }
    }
    pub fn finish_image_frame(&mut self) {
        let epoch = self.images.render_epoch;
        self.images.image_states.retain(|_, state| state.last_visible_epoch == epoch);
        self.images.protocol_bytes = self.images.image_states.values().map(|state| state.source_bytes).sum();
        self.trim_image_memory();
    }
    pub fn touch_image_state(&mut self, key: &str, size: Size) -> bool {
        let Some(state) = self.images.image_states.get_mut(key) else {
            return false;
        };
        if state.size != size {
            self.remove_image_state(key);
            return false;
        }
        state.last_visible_epoch = self.images.render_epoch;
        true
    }
    pub fn remove_image_state(&mut self, key: &str) {
        if let Some(state) = self.images.image_states.remove(key) {
            self.images.protocol_bytes = self.images.protocol_bytes.saturating_sub(state.source_bytes);
        }
    }
    pub fn insert_image_state(&mut self, key: String, image: SlicedProtocol, size: Size, source_bytes: usize) {
        self.remove_image_state(&key);
        self.images.protocol_bytes = self.images.protocol_bytes.saturating_add(source_bytes);
        self.images.image_states.insert(key, ImageState { image, size, source_bytes, last_visible_epoch: self.images.render_epoch });
        self.trim_image_memory();
    }
    pub(crate) fn refresh_changed_images(&mut self) {
        for key in self.images.worker.invalidate_changed_files() {
            let suffix = format!(":{key}");
            let stale: Vec<String> = self.images.image_states.keys().filter(|state_key| state_key.ends_with(&suffix)).cloned().collect();
            for state_key in stale {
                self.remove_image_state(&state_key);
            }
        }
    }
    pub(crate) fn evict_document_services(&mut self) {
        self.images.image_states.clear();
        self.images.protocol_bytes = 0;
        self.images.worker.begin_document(self.document.document_generation);
        self.state.syntax_service.clear_results();
    }
    fn trim_image_memory(&mut self) {
        const MAX_PROTOCOL_PLACEMENTS: usize = 64;
        let decoded_budget = crate::image_service::DEFAULT_IMAGE_MEMORY_BUDGET.saturating_sub(self.images.protocol_bytes);
        self.images.worker.trim_to_budget(decoded_budget);
        while (self.images.protocol_bytes + self.images.worker.decoded_bytes() > crate::image_service::DEFAULT_IMAGE_MEMORY_BUDGET || self.images.image_states.len() > MAX_PROTOCOL_PLACEMENTS) && self.images.image_states.len() > 1 {
            let epoch = self.images.render_epoch;
            let Some(oldest_key) = self.images.image_states.iter().filter(|(_, state)| state.last_visible_epoch != epoch).min_by_key(|(_, state)| state.last_visible_epoch).map(|(key, _)| key.clone()) else {
                break;
            };
            self.remove_image_state(&oldest_key);
        }
    }
    pub fn poll_highlighter(&mut self) -> bool {
        let changed = self.state.syntax_service.poll();
        if changed {
            self.warn_unknown_syntax_theme();
        }
        changed
    }

    fn chosen_syntax_theme(&self, ui_theme_name: &str) -> Option<&str> {
        let choices = self.state.theme_picker.as_ref().map_or(&self.state.config.syntax_themes, |picker| &picker.syntax_themes);
        choices.get(ui_theme_name).map(String::as_str)
    }

    pub(super) fn sync_syntax_theme(&mut self, ui_theme_name: &str) {
        let request = self.state.theme.syntax_theme_request(self.chosen_syntax_theme(ui_theme_name), &self.state.config.syntax_theme);
        if self.state.syntax_service.configure_theme(request) {
            self.warn_unknown_syntax_theme();
        }
    }

    fn warn_unknown_syntax_theme(&mut self) {
        if let (Some(name), Some(active)) = (self.state.syntax_service.unknown_theme(), self.state.syntax_service.active_theme()) {
            let message = format!("Unknown syntax theme \"{name}\", using {active}");
            self.show_error_toast(message);
        }
    }

    pub fn syntax_theme_label(&self, ui_theme_name: &str) -> String {
        match (self.chosen_syntax_theme(ui_theme_name), self.state.syntax_service.active_theme()) {
            (Some(chosen), _) => chosen.to_string(),
            (None, Some(active)) => format!("Auto ({active})"),
            (None, None) => "Auto".to_string(),
        }
    }

    pub fn ensure_highlighter(&mut self) {
        self.state.syntax_service.ensure_loaded();
    }
    pub fn request_highlight_update(&mut self) {
        self.editor.highlight_version += 1;
        self.editor.highlight_pending = true;
        let rows = self.highlight_row_window();
        self.editor.highlight_requested_rows = Some((rows.start, rows.end));
        if let Some(ref worker) = self.workers.highlight {
            let snapshot = self.editor.snapshot();
            let colors = self.get_highlight_colors();
            worker.request(snapshot, self.editor.highlight_version, colors, rows);
        }
    }
    pub(super) fn highlight_row_window(&self) -> std::ops::Range<usize> {
        let active_rows = self.editor.editor_view_height.max(40);
        self.editor.visible_source_window(self.editor.scroll_offset(), active_rows, active_rows.saturating_mul(2))
    }
    pub(super) fn get_highlight_colors(&self) -> HighlightColors {
        HighlightColors {
            heading_colors: [self.state.theme.editor.heading1, self.state.theme.editor.heading2, self.state.theme.editor.heading3, self.state.theme.editor.heading4, self.state.theme.editor.heading5, self.state.theme.editor.heading6],
            code_color: self.state.theme.editor.code,
            link_color: self.state.theme.editor.link,
            blockquote_color: self.state.theme.editor.blockquote,
            list_marker_color: self.state.theme.editor.list_marker,
            bold_color: Some(self.state.theme.editor.bold),
            italic_color: Some(self.state.theme.editor.italic),
            frontmatter_color: self.state.theme.content.frontmatter,
            details_color: self.state.theme.editor.link,               // Use link color for HTML details tags
            horizontal_rule_color: self.state.theme.editor.blockquote, // Use blockquote color for horizontal rules
        }
    }

    pub fn poll_highlight_worker(&mut self) -> bool {
        let result = if let Some(ref worker) = self.workers.highlight {
            worker.try_recv()
        } else {
            return false;
        };
        if let Some(result) = result {
            let applied = self.apply_highlight_result(result);
            if applied {
                self.editor.highlight_pending = false;
            }
            applied
        } else {
            false
        }
    }
    pub(super) fn apply_highlight_result(&mut self, result: HighlightResult) -> bool {
        if result.version != self.editor.highlight_version {
            return false;
        }
        self.editor.clear_highlights();
        self.editor.add_highlights(result.highlights);
        self.update_editor_wiki_links_with_ranges(&result.wiki_links);
        self.editor.invalidate_all_styles();
        true
    }
    pub(super) fn update_editor_wiki_links_with_ranges(&mut self, ranges: &[crate::editor::WikiLinkRange]) {
        if self.document.wiki_target_cache_generation != self.vault.catalog_generation {
            let notes_path = self.state.config.notes_path();
            self.document.wiki_target_cache.clear();
            for note in &self.vault.notes {
                if let Some(file_path) = &note.file_path {
                    if let Ok(relative) = file_path.strip_prefix(&notes_path) {
                        let path_str = relative.to_string_lossy();
                        if let Some(stripped) = crate::vault::strip_markdown_extension(&path_str) {
                            self.document.wiki_target_cache.insert(stripped.to_string());
                            self.document.wiki_target_cache.insert(note.title.clone());
                            self.document.wiki_target_cache.insert(note.title.to_lowercase());
                        }
                    }
                }
            }
            self.document.wiki_target_cache_generation = self.vault.catalog_generation;
        }
        let validated_ranges: Vec<crate::editor::WikiLinkRange> = ranges
            .iter()
            .map(|range| {
                let is_valid = self.validate_wiki_link_at(range.row, range.start_col, &self.document.wiki_target_cache);
                crate::editor::WikiLinkRange { row: range.row, start_col: range.start_col, end_col: range.end_col, is_valid }
            })
            .collect();
        self.editor.set_wiki_link_ranges(validated_ranges);
    }
    pub(super) fn validate_wiki_link_at(&self, row: usize, start_col: usize, valid_targets: &HashSet<String>) -> bool {
        let line = match self.editor.line(row) {
            Some(line) => line,
            None => return false,
        };
        let byte_start = line.char_indices().nth(start_col).map_or(line.len(), |(index, _)| index);
        let Some(link) = crate::core::markdown::wiki_link_at(line, byte_start) else {
            return false;
        };
        valid_targets.contains(link.target) || (!link.target.contains('/') && valid_targets.contains(&link.target.to_lowercase()))
    }

    pub fn has_highlight_work(&self) -> bool {
        self.editor.highlight_pending
    }

    pub fn get_highlighter(&self) -> Option<&Highlighter> {
        self.state.syntax_service.highlighter()
    }

    pub fn syntax_service_status(&self) -> crate::syntax_service::SyntaxServiceStatus {
        self.state.syntax_service.status()
    }

    pub fn syntax_service_failure(&self) -> Option<&str> {
        self.state.syntax_service.failure()
    }
}
