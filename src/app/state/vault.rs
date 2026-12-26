use super::*;

enum SidebarSelection {
    Folder(PathBuf),
    Note(NoteId),
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum TreeSortKey {
    Name(String),
    NameReversed(std::cmp::Reverse<String>),
    Time(Option<std::time::SystemTime>),
    TimeReversed(std::cmp::Reverse<Option<std::time::SystemTime>>),
}

struct WikiLinkUpdate {
    path: PathBuf,
    original: String,
    modified: String,
}

impl App {
    fn valid_entry_name(name: &str) -> bool {
        let mut components = std::path::Path::new(name).components();
        matches!(components.next(), Some(std::path::Component::Normal(_))) && components.next().is_none() && !name.contains(['/', '\\', '\0', '\n', '\r'])
    }

    pub(super) fn ensure_existing_path_in_vault(&self, path: &std::path::Path, allow_root: bool) -> Result<(), String> {
        let root = self.state.config.notes_path();
        if !allow_root && path == root {
            return Err("The vault root cannot be modified".to_string());
        }
        let canonical_root = root.canonicalize().map_err(|error| format!("Could not resolve vault root: {error}"))?;
        let canonical_path = path.canonicalize().map_err(|error| format!("Could not resolve path: {error}"))?;
        if canonical_path == canonical_root && !allow_root {
            return Err("The vault root cannot be modified".to_string());
        }
        if !canonical_path.starts_with(&canonical_root) {
            return Err("The selected path is outside the vault".to_string());
        }
        Ok(())
    }

    fn confined_child_path(&self, parent: &std::path::Path, name: &str, extension: Option<&str>) -> Result<PathBuf, String> {
        if !Self::valid_entry_name(name) {
            return Err("Names cannot contain path separators, traversal, or line breaks".to_string());
        }
        self.ensure_existing_path_in_vault(parent, true)?;
        let file_name = extension.map_or_else(|| name.to_string(), |extension| format!("{name}.{extension}"));
        Ok(parent.join(file_name))
    }

    pub(super) fn confined_vault_relative_path(&self, relative: &str) -> Result<PathBuf, String> {
        let relative = crate::core::VaultPath::new(relative).map_err(|_| "The path must stay inside the vault".to_string())?;
        let candidate = self.state.config.notes_path().join(relative.as_str());
        let mut existing = candidate.parent();
        while existing.is_some_and(|path| !path.exists()) {
            existing = existing.and_then(std::path::Path::parent);
        }
        let Some(existing) = existing else {
            return Err("Could not resolve the destination path".to_string());
        };
        self.ensure_existing_path_in_vault(existing, true)?;
        Ok(candidate)
    }

    pub fn selected_folder_is_vault_root(&self) -> bool {
        self.get_selected_folder_path().is_some_and(|path| path == self.state.config.notes_path())
    }

    pub(super) fn directory_has_notes(path: &std::path::Path) -> bool {
        crate::vault::contains_supported_document(path)
    }

    pub fn load_notes_from_dir(&mut self) {
        self.vault.scan = None;
        let notes_path = self.state.config.notes_path();
        if !notes_path.exists() {
            let _ = fs::create_dir_all(&notes_path);
        }
        match crate::vault::Vault::scan(&notes_path) {
            Ok((vault, catalog)) => self.apply_vault_catalog(vault, catalog),
            Err(error) => self.show_error_toast(format!("Could not reload vault: {error}")),
        }
    }
    pub(super) fn apply_vault_catalog(&mut self, vault: crate::vault::Vault, catalog: Vec<crate::vault::CatalogEntry>) {
        let selected_note_id = self.current_note().map(|note| note.id);
        let selected_sidebar = self.vault.sidebar_items.get(self.vault.selected_sidebar_index).map(|item| match &item.kind {
            SidebarItemKind::Folder(folder) => SidebarSelection::Folder(folder.path.clone()),
            SidebarItemKind::Note { note_id } => SidebarSelection::Note(*note_id),
        });
        let selected_file_result = match &self.search.search_picker {
            SearchPickerState::Open { mode: SearchPickerMode::Files, file_results, selected_index, .. } => file_results.get(*selected_index).map(|result| result.note_id),
            _ => None,
        };
        let previous_fingerprints: HashMap<NoteId, crate::vault::FileFingerprint> = self.vault.notes.iter().filter_map(|note| self.vault.fingerprint(note.id).map(|fingerprint| (note.id, fingerprint))).collect();
        self.vault.replace(vault);
        self.vault.catalog_generation = self.vault.catalog_generation.wrapping_add(1);
        self.vault.body_cache.retain_valid(&self.vault.inner);
        self.encryption.retain_valid(&self.vault.inner);
        let mut previous_notes: HashMap<NoteId, Note> = std::mem::take(&mut self.vault.notes).into_iter().map(|note| (note.id, note)).collect();
        self.vault.file_tree.clear();
        self.vault.file_tree = self.build_tree_from_catalog(catalog, 0);
        self.vault.reindex_notes();
        for note in &mut self.vault.notes {
            let unchanged = previous_fingerprints.get(&note.id).copied() == self.vault.inner.fingerprint(note.id);
            if unchanged {
                if let Some(previous) = previous_notes.remove(&note.id) {
                    *note = previous;
                }
            }
        }
        self.sort_tree();
        self.rebuild_sidebar_items();
        let restored_note_id = selected_note_id.filter(|id| self.note_index_for_id(*id).is_some());
        if let Some(note_id) = restored_note_id {
            self.vault.selected_note = self.note_index_for_id(note_id).unwrap_or(0);
        } else {
            self.vault.selected_note = 0;
        }
        self.vault.selected_sidebar_index = selected_sidebar.and_then(|selection| self.sidebar_index_for_selection(&selection)).or_else(|| restored_note_id.and_then(|id| self.sidebar_index_for_note_id(id))).unwrap_or(0);
        if restored_note_id.is_none() {
            if let Some(note_id) = self.vault.sidebar_items.iter().find_map(|item| match item.kind {
                SidebarItemKind::Note { note_id } => Some(note_id),
                SidebarItemKind::Folder(_) => None,
            }) {
                self.vault.selected_note = self.note_index_for_id(note_id).unwrap_or(0);
                self.vault.selected_sidebar_index = self.sidebar_index_for_note_id(note_id).unwrap_or(0);
            }
        }
        let _ = self.load_selected_note_body();
        self.update_content_items();
        self.update_outline();
        let current_ids: HashSet<NoteId> = self.vault.notes.iter().map(|note| note.id).collect();
        self.document.navigation_history.retain(|entry| current_ids.contains(&entry.note_id));
        self.document.navigation_index = self.document.navigation_index.min(self.document.navigation_history.len().saturating_sub(1));
        self.invalidate_graph_service();
        let picker = match &self.search.search_picker {
            SearchPickerState::Open { mode, query, .. } => Some((*mode, query.clone())),
            SearchPickerState::Closed => None,
        };
        self.release_search_service();
        if self.search.search_active && !self.search.search_query.is_empty() {
            self.update_filtered_indices();
        }
        match picker {
            Some((SearchPickerMode::Files, query)) => {
                let results = if query.is_empty() { Vec::new() } else { self.build_file_picker_results(&query) };
                if let SearchPickerState::Open { file_results, content_results, hydrated_content_results, content_preview, hydration_key, selected_index, scroll_offset, search_in_progress, .. } = &mut self.search.search_picker {
                    *selected_index = selected_file_result.and_then(|note_id| results.iter().position(|result| result.note_id == note_id)).unwrap_or(0).min(results.len().saturating_sub(1));
                    *scroll_offset = (*scroll_offset).min(*selected_index);
                    *file_results = results;
                    content_results.clear();
                    hydrated_content_results.clear();
                    *content_preview = None;
                    *hydration_key = None;
                    *search_in_progress = false;
                }
            }
            Some((SearchPickerMode::Content, query)) => {
                if let SearchPickerState::Open { content_results, hydrated_content_results, content_preview, hydration_key, selected_index, scroll_offset, search_in_progress, .. } = &mut self.search.search_picker {
                    content_results.clear();
                    hydrated_content_results.clear();
                    *content_preview = None;
                    *hydration_key = None;
                    *selected_index = 0;
                    *scroll_offset = 0;
                    *search_in_progress = false;
                }
                if !query.is_empty() {
                    self.start_content_search();
                }
            }
            None => {}
        }
    }
    fn build_tree_from_catalog(&mut self, entries: Vec<crate::vault::CatalogEntry>, depth: usize) -> Vec<FileTreeItem> {
        let mut items = Vec::new();
        for entry in entries {
            match entry {
                crate::vault::CatalogEntry::Folder(folder) => {
                    let folder = *folder;
                    let children = self.build_tree_from_catalog(folder.children, depth + 1);
                    if self.state.config.show_empty_dir || Self::tree_has_notes(&children) {
                        let expanded = self.vault.folder_states.get(&folder.absolute_path).copied().unwrap_or(false);
                        items.push(FileTreeItem::Folder(Box::new(FileTreeFolder { name: folder.name, path: folder.absolute_path, expanded, children, depth })));
                    }
                }
                crate::vault::CatalogEntry::Note(note) => {
                    let note = *note;
                    let frontmatter = note.has_frontmatter.then(|| note.metadata.frontmatter.into());
                    self.vault.notes.push(Note {
                        id: note.metadata.id,
                        kind: note.kind,
                        title: note.metadata.title,
                        file_path: Some(self.vault.root().join(note.metadata.path.as_str())),
                        file_size: note.metadata.file_size,
                        modified_time: note.modified_time,
                        created_time: note.created_time,
                        frontmatter,
                        content_start_line: note.content_start_line,
                        encrypted: note.encrypted,
                    });
                    items.push(FileTreeItem::Note { note_id: note.metadata.id, depth });
                }
            }
        }
        items
    }
    pub fn note_index_for_id(&self, note_id: NoteId) -> Option<usize> {
        self.vault.note_position(note_id)
    }

    #[doc(hidden)]
    pub fn current_body(&self) -> Option<&str> {
        let note_id = self.current_note().map(|note| note.id)?;
        (self.document.active_note_id == Some(note_id)).then(|| self.document.active_document.as_ref().map(DocumentSnapshot::body)).flatten()
    }
    pub(super) fn load_selected_note_body(&mut self) -> bool {
        let Some(note_id) = self.current_note().map(|note| note.id) else {
            self.document.active_note_id = None;
            self.document.active_fingerprint = None;
            self.document.active_document = None;
            self.encryption.active_note_locked = false;
            return true;
        };
        self.load_note_body(note_id)
    }
    pub(super) fn load_note_body(&mut self, note_id: NoteId) -> bool {
        let is_encrypted = self.is_note_encrypted(note_id);
        if self.document.active_note_id == Some(note_id) && !self.encryption.active_note_locked && self.document.active_document.is_some() && self.document.active_fingerprint == self.vault.fingerprint(note_id) && self.vault.validate(note_id).is_ok() {
            return true;
        }
        let request_generation = self.document.document_generation.wrapping_add(1);
        self.document.document_generation = request_generation;

        if is_encrypted {
            match self.decrypt_note_with_cached_keys(note_id) {
                Ok(body) => {
                    if self.document.document_generation != request_generation {
                        return false;
                    }
                    self.stash_active_document(note_id);
                    self.document.active_note_id = Some(note_id);
                    self.document.active_fingerprint = self.vault.fingerprint(note_id);
                    self.document.active_document = Some(DocumentSnapshot::new(body));
                    self.encryption.active_note_locked = false;
                    return true;
                }
                Err(DecryptCachedError::Locked | DecryptCachedError::WrongSessionPassphrase) => {
                    self.stash_active_document(note_id);
                    self.document.active_note_id = Some(note_id);
                    self.document.active_fingerprint = None;
                    self.document.active_document = None;
                    self.document.document_parse_key = None;
                    self.document.content_items.clear();
                    self.document.document_tables.clear();
                    self.document.document_links.clear();
                    self.document.document_link_ranges.clear();
                    self.document.outline.clear();
                    self.evict_document_services();
                    self.encryption.active_note_locked = true;
                    return true;
                }
                Err(DecryptCachedError::Vault(error)) => {
                    self.show_error_toast(format!("Could not load note: {error}"));
                    self.encryption.active_note_locked = true;
                    return false;
                }
                Err(DecryptCachedError::Crypto(error)) => {
                    self.show_error_toast(format!("Could not decrypt note: {error}"));
                    self.encryption.active_note_locked = true;
                    return false;
                }
            }
        }

        let body = match self.vault.body_cache.take_or_load(&self.vault.inner, note_id) {
            Ok(body) => body,
            Err(crate::vault::VaultError::Encrypted(_)) => {
                if let Some(index) = self.note_index_for_id(note_id) {
                    self.vault.notes[index].encrypted = true;
                }
                return self.load_note_body(note_id);
            }
            Err(error) => {
                self.show_error_toast(format!("Could not load note: {error}"));
                return false;
            }
        };
        if self.document.document_generation != request_generation {
            return false;
        }
        self.stash_active_document(note_id);
        self.document.active_note_id = Some(note_id);
        self.document.active_fingerprint = self.vault.fingerprint(note_id);
        self.document.active_document = Some(DocumentSnapshot::new(body));
        self.encryption.active_note_locked = false;
        true
    }
    fn stash_active_document(&mut self, incoming_note_id: NoteId) {
        if let (Some(old_id), Some(old_document)) = (self.document.active_note_id, self.document.active_document.take()) {
            if old_id != incoming_note_id {
                if let Some(fingerprint) = self.vault.fingerprint(old_id) {
                    let old_encrypted = self.is_note_encrypted(old_id);
                    self.vault.body_cache.insert_with_encrypted(old_id, fingerprint, old_document.into_body(), old_encrypted);
                }
            }
        }
    }
    pub(crate) fn replace_active_body(&mut self, body: String) {
        let Some(note_id) = self.current_note().map(|note| note.id) else {
            return;
        };
        self.vault.body_cache.invalidate(note_id);
        self.document.active_note_id = Some(note_id);
        self.document.active_document = Some(DocumentSnapshot::new(Arc::<str>::from(body)));
        self.document.document_generation = self.document.document_generation.wrapping_add(1);
    }
    pub(crate) fn refresh_current_note_after_save(&mut self) {
        let Some(note_id) = self.current_note().map(|note| note.id) else {
            return;
        };
        self.vault.body_cache.invalidate(note_id);
        if let Ok(catalog_note) = self.vault.refresh_note(note_id) {
            self.document.active_fingerprint = Some(catalog_note.fingerprint);
            let active_body = self.document.active_document.as_ref().map(DocumentSnapshot::body_arc);
            if let Some(index) = self.note_index_for_id(note_id) {
                let note = &mut self.vault.notes[index];
                note.encrypted = catalog_note.encrypted;
                note.file_size = catalog_note.metadata.file_size;
                note.modified_time = catalog_note.modified_time;
                note.created_time = catalog_note.created_time;
                if !catalog_note.encrypted {
                    note.frontmatter = catalog_note.has_frontmatter.then(|| catalog_note.metadata.frontmatter.into());
                    note.content_start_line = catalog_note.content_start_line;
                }
            }
            if catalog_note.encrypted {
                if let Some(body) = active_body {
                    self.encryption.decrypted_bodies.insert(note_id, (catalog_note.fingerprint, Arc::clone(&body)));
                    self.apply_in_memory_frontmatter(note_id, &body);
                }
            }
        }
    }
    pub(crate) fn persist_active_body(&mut self, body: String) -> bool {
        let Some((note_id, path, encrypted)) = self.current_note().and_then(|note| note.file_path.clone().map(|path| (note.id, path, note.encrypted))) else {
            return false;
        };
        let disk_content = if encrypted {
            match self.encrypt_for_note(note_id, &body) {
                Ok(envelope) => envelope,
                Err(error) => {
                    self.show_error_toast(error);
                    return false;
                }
            }
        } else {
            body.clone()
        };
        if let Err(error) = crate::vault::save_note(&path, &disk_content) {
            self.show_error_toast(format!("Could not save note: {error}"));
            return false;
        }
        self.vault.body_cache.invalidate(note_id);
        self.replace_active_body(body);
        self.refresh_current_note_after_save();
        self.invalidate_graph_service();
        if let SearchPickerState::Open { content_results, hydrated_content_results, content_preview, hydration_key, search_in_progress, .. } = &mut self.search.search_picker {
            *content_results = Vec::new();
            *hydrated_content_results = Vec::new();
            *content_preview = None;
            *hydration_key = None;
            *search_in_progress = false;
        }
        self.release_search_service();
        true
    }
    fn sidebar_index_for_note_id(&self, note_id: NoteId) -> Option<usize> {
        self.vault.sidebar_items.iter().position(|item| matches!(item.kind, SidebarItemKind::Note { note_id: id } if id == note_id))
    }
    fn sidebar_index_for_selection(&self, selection: &SidebarSelection) -> Option<usize> {
        self.vault.sidebar_items.iter().position(|item| match (&item.kind, selection) {
            (SidebarItemKind::Folder(folder), SidebarSelection::Folder(selected)) => &folder.path == selected,
            (SidebarItemKind::Note { note_id }, SidebarSelection::Note(selected)) => note_id == selected,
            _ => false,
        })
    }
    pub(super) fn tree_has_notes(items: &[FileTreeItem]) -> bool {
        items.iter().any(|item| match item {
            FileTreeItem::Note { .. } => true,
            FileTreeItem::Folder(folder) => Self::tree_has_notes(&folder.children),
        })
    }
    pub(super) fn sort_tree(&mut self) {
        let sort_mode = self.vault.sort_mode;
        let folders_first = self.state.config.folders_first;
        let mut file_tree = std::mem::take(&mut self.vault.file_tree);
        Self::sort_tree_items(&mut file_tree, &self.vault, sort_mode, folders_first);
        self.vault.file_tree = file_tree;
    }
    pub(super) fn sort_tree_items(items: &mut [FileTreeItem], vault: &VaultState, sort_mode: SortMode, folders_first: bool) {
        items.sort_by_cached_key(|item| (folders_first && !matches!(item, FileTreeItem::Folder(_)), Self::tree_sort_key(item, vault, sort_mode)));
        for item in items.iter_mut() {
            if let FileTreeItem::Folder(folder) = item {
                Self::sort_tree_items(&mut folder.children, vault, sort_mode, folders_first);
            }
        }
    }
    fn tree_sort_key(item: &FileTreeItem, vault: &VaultState, sort_mode: SortMode) -> TreeSortKey {
        let note = match item {
            FileTreeItem::Note { note_id, .. } => vault.note_by_id(*note_id),
            FileTreeItem::Folder(_) => None,
        };
        let folder_metadata = || match item {
            FileTreeItem::Folder(folder) => fs::metadata(&folder.path).ok(),
            FileTreeItem::Note { .. } => None,
        };
        match sort_mode {
            SortMode::NameAsc | SortMode::NameDesc => {
                let name = match item {
                    FileTreeItem::Folder(folder) => folder.name.to_lowercase(),
                    FileTreeItem::Note { .. } => note.map(|note| note.title.to_lowercase()).unwrap_or_default(),
                };
                if sort_mode == SortMode::NameAsc {
                    TreeSortKey::Name(name)
                } else {
                    TreeSortKey::NameReversed(std::cmp::Reverse(name))
                }
            }
            SortMode::ModifiedOldest | SortMode::ModifiedNewest => {
                let time = note.map_or_else(|| folder_metadata().and_then(|metadata| metadata.modified().ok()), |note| note.modified_time);
                if sort_mode == SortMode::ModifiedOldest {
                    TreeSortKey::Time(time)
                } else {
                    TreeSortKey::TimeReversed(std::cmp::Reverse(time))
                }
            }
            SortMode::CreatedOldest | SortMode::CreatedNewest => {
                let time = note.map_or_else(|| folder_metadata().and_then(|metadata| metadata.created().ok()), |note| note.created_time);
                if sort_mode == SortMode::CreatedOldest {
                    TreeSortKey::Time(time)
                } else {
                    TreeSortKey::TimeReversed(std::cmp::Reverse(time))
                }
            }
        }
    }

    pub fn cycle_sort_mode(&mut self) {
        self.vault.sort_mode = self.vault.sort_mode.next();
        self.sort_tree();
        self.rebuild_sidebar_items();
    }

    pub fn rebuild_sidebar_items(&mut self) {
        self.vault.sidebar_items.clear();
        let notes_path = self.state.config.notes_path();
        let root_name = notes_path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "Notes".to_string());
        let root_expanded = self.vault.folder_states.get(&notes_path).copied().unwrap_or(true); // Root expanded by default
        self.vault.sidebar_items.push(SidebarItem { kind: SidebarItemKind::Folder(Box::new(SidebarFolder { path: notes_path, expanded: root_expanded })), depth: 0, display_name: root_name });
        if root_expanded {
            let file_tree = std::mem::take(&mut self.vault.file_tree);
            self.flatten_tree_into_sidebar(&file_tree, 1);
            self.vault.file_tree = file_tree;
        }
    }
    pub(super) fn flatten_tree_into_sidebar(&mut self, items: &[FileTreeItem], depth_offset: usize) {
        for item in items {
            match item {
                FileTreeItem::Folder(folder) => {
                    self.vault.sidebar_items.push(SidebarItem { kind: SidebarItemKind::Folder(Box::new(SidebarFolder { path: folder.path.clone(), expanded: folder.expanded })), depth: folder.depth + depth_offset, display_name: folder.name.clone() });
                    if folder.expanded {
                        self.flatten_tree_into_sidebar(&folder.children, depth_offset);
                    }
                }
                FileTreeItem::Note { note_id, depth } => {
                    if self.vault.note_position(*note_id).is_some() {
                        self.vault.sidebar_items.push(SidebarItem { kind: SidebarItemKind::Note { note_id: *note_id }, depth: *depth + depth_offset, display_name: String::new() });
                    }
                }
            }
        }
    }

    pub fn sync_selected_note_from_sidebar(&mut self) {
        let note_id = self.vault.sidebar_items.get(self.vault.selected_sidebar_index).and_then(|item| if let SidebarItemKind::Note { note_id } = &item.kind { Some(*note_id) } else { None });
        if let Some(note_id) = note_id {
            let Some(new_note_idx) = self.note_index_for_id(note_id) else {
                return;
            };
            let switching = self.document.parsed_note_id != Some(note_id);
            if self.vault.selected_note != new_note_idx {
                if !self.load_note_body(note_id) {
                    self.select_current_note_in_sidebar();
                    return;
                }
                self.end_buffer_search();
            } else if !self.load_note_body(note_id) {
                return;
            }
            self.vault.selected_note = new_note_idx;
            if switching {
                self.evict_document_services();
            }
        }
    }

    /// find and select the current note in the sidebar after re sorting
    pub(super) fn select_current_note_in_sidebar(&mut self) {
        let Some(selected_id) = self.current_note().map(|note| note.id) else {
            return;
        };
        for (idx, item) in self.vault.sidebar_items.iter().enumerate() {
            if let SidebarItemKind::Note { note_id } = &item.kind {
                if *note_id == selected_id {
                    self.vault.selected_sidebar_index = idx;
                    return;
                }
            }
        }
    }

    pub fn create_document(&mut self, name: &str, kind: crate::vault::VaultFileKind) -> bool {
        let name = name.trim();
        let suffix = format!(".{}", kind.extension());
        let name = name.strip_suffix(&suffix).unwrap_or(name).trim();
        if name.is_empty() {
            self.state.dialog_error = Some("Document name cannot be empty".to_string());
            return false;
        }
        let parent_path = self.vault.target_folder.clone().unwrap_or_else(|| self.state.config.notes_path());
        let file_path = match self.confined_child_path(&parent_path, name, Some(kind.extension())) {
            Ok(path) => path,
            Err(error) => {
                self.state.dialog_error = Some(error);
                return false;
            }
        };
        if file_path.exists() {
            self.state.dialog_error = Some(format!("{} '{name}' already exists", kind.display_name()));
            return false;
        }
        let content = match kind {
            crate::vault::VaultFileKind::Markdown => match crate::frontmatter_templates::initial_note_content(&self.state.config.frontmatter_templates, &self.dependencies.config_dir, &self.state.config.notes_path(), &file_path, name, self.dependencies.clock.today()) {
                Ok(content) => content,
                Err(error) => {
                    self.state.dialog_error = Some(error);
                    return false;
                }
            },
            crate::vault::VaultFileKind::Canvas => "{\n  \"nodes\": [],\n  \"edges\": []\n}\n".to_string(),
            crate::vault::VaultFileKind::Base => "views:\n  - type: table\n    name: Table\n".to_string(),
        };
        if let Err(error) = crate::vault::save_note(&file_path, &content) {
            self.state.dialog_error = Some(format!("Unable to create {}: {error}", kind.display_name().to_ascii_lowercase()));
            return false;
        }
        if let Some(ref folder_path) = self.vault.target_folder {
            self.vault.folder_states.insert(folder_path.clone(), true);
        }
        self.load_notes_from_dir();
        for (idx, item) in self.vault.sidebar_items.iter().enumerate() {
            if let SidebarItemKind::Note { note_id } = &item.kind {
                if self.vault.note_by_id(*note_id).is_some_and(|note| note.file_path.as_deref() == Some(file_path.as_path())) {
                    self.vault.selected_sidebar_index = idx;
                    self.vault.selected_note = self.note_index_for_id(*note_id).unwrap_or(0);
                    break;
                }
            }
        }
        let _ = self.load_selected_note_body();
        self.update_content_items();
        self.update_outline();
        self.state.focus = Focus::Content;
        self.state.dialog_error = None;
        self.vault.target_folder = None;
        true
    }

    pub fn create_note(&mut self, name: &str) -> bool {
        self.create_document(name, crate::vault::VaultFileKind::Markdown)
    }

    pub fn create_folder(&mut self, name: &str) -> bool {
        let name = name.trim();
        if name.is_empty() {
            return false;
        }
        let parent_path = self.vault.target_folder.clone().unwrap_or_else(|| self.state.config.notes_path());
        let folder_path = match self.confined_child_path(&parent_path, name, None) {
            Ok(path) => path,
            Err(error) => {
                self.state.dialog_error = Some(error);
                return false;
            }
        };
        if folder_path.exists() {
            self.state.dialog_error = Some(format!("Folder '{}' already exists", name));
            return false;
        }
        if fs::create_dir(&folder_path).is_ok() {
            self.vault.target_folder = Some(folder_path);
            self.state.dialog_error = None;
            true
        } else {
            self.state.dialog_error = Some("Failed to create folder".to_string());
            false
        }
    }

    pub fn get_current_context_folder(&self) -> Option<PathBuf> {
        if let Some(item) = self.vault.sidebar_items.get(self.vault.selected_sidebar_index) {
            match &item.kind {
                SidebarItemKind::Folder(folder) => Some(folder.path.clone()),
                SidebarItemKind::Note { note_id } => {
                    if let Some(note) = self.vault.note_by_id(*note_id) {
                        if let Some(ref file_path) = note.file_path {
                            return file_path.parent().map(|p| p.to_path_buf());
                        }
                    }
                    None
                }
            }
        } else {
            None
        }
    }

    pub fn get_selected_folder_path(&self) -> Option<PathBuf> {
        if let Some(item) = self.vault.sidebar_items.get(self.vault.selected_sidebar_index) {
            if let SidebarItemKind::Folder(folder) = &item.kind {
                return Some(folder.path.clone());
            }
        }
        None
    }

    pub fn get_selected_folder_name(&self) -> Option<String> {
        if let Some(item) = self.vault.sidebar_items.get(self.vault.selected_sidebar_index) {
            if let SidebarItemKind::Folder(_) = &item.kind {
                return Some(item.display_name.clone());
            }
        }
        None
    }

    pub fn delete_current_note(&mut self) -> bool {
        let path = self.vault.sidebar_items.get(self.vault.selected_sidebar_index).and_then(|item| match item.kind {
            SidebarItemKind::Note { note_id } => self.vault.note_by_id(note_id).and_then(|note| note.file_path.clone()),
            SidebarItemKind::Folder(_) => None,
        });
        let Some(path) = path else {
            return false;
        };
        if let Err(error) = self.ensure_existing_path_in_vault(&path, false) {
            self.show_error_toast(error);
            return false;
        }
        if let Err(error) = fs::remove_file(&path) {
            self.show_error_toast(format!("Could not delete note: {error}"));
            return false;
        }
        self.load_notes_from_dir();
        if self.vault.selected_sidebar_index >= self.vault.sidebar_items.len() {
            self.vault.selected_sidebar_index = self.vault.sidebar_items.len().saturating_sub(1);
        }
        self.sync_selected_note_from_sidebar();
        self.update_content_items();
        self.update_outline();
        true
    }

    pub fn delete_current_folder(&mut self) -> bool {
        let Some(path) = self.get_selected_folder_path() else {
            return false;
        };
        if let Err(error) = self.ensure_existing_path_in_vault(&path, false) {
            self.show_error_toast(error);
            return false;
        }
        if let Err(error) = fs::remove_dir_all(&path) {
            self.show_error_toast(format!("Could not delete folder: {error}"));
            return false;
        }
        self.vault.folder_states.remove(&path);
        self.load_notes_from_dir();
        if self.vault.selected_sidebar_index >= self.vault.sidebar_items.len() {
            self.vault.selected_sidebar_index = self.vault.sidebar_items.len().saturating_sub(1);
        }
        self.sync_selected_note_from_sidebar();
        self.update_content_items();
        self.update_outline();
        true
    }

    pub fn rename_note(&mut self, new_name: &str) -> bool {
        let new_name = new_name.trim();
        if new_name.is_empty() {
            self.state.dialog_error = Some("Note name cannot be empty".to_string());
            return false;
        }
        let note_id = self.vault.sidebar_items.get(self.vault.selected_sidebar_index).and_then(|item| match item.kind {
            SidebarItemKind::Note { note_id } => Some(note_id),
            SidebarItemKind::Folder(_) => None,
        });
        let Some(note_index) = note_id.and_then(|note_id| self.note_index_for_id(note_id)) else {
            return false;
        };
        let old_title = self.vault.notes[note_index].title.clone();
        let extension = self.vault.notes[note_index].extension();
        if old_title == new_name {
            self.state.dialog_error = None;
            return true;
        }
        let Some(old_path) = self.vault.notes[note_index].file_path.clone() else {
            return false;
        };
        if let Err(error) = self.ensure_existing_path_in_vault(&old_path, false) {
            self.state.dialog_error = Some(error);
            return false;
        }
        let Some(parent) = old_path.parent() else {
            return false;
        };
        let new_file_path = match self.confined_child_path(parent, new_name, Some(extension)) {
            Ok(path) => path,
            Err(error) => {
                self.state.dialog_error = Some(error);
                return false;
            }
        };
        if new_file_path.exists() {
            self.state.dialog_error = Some(format!("Note '{new_name}' already exists"));
            return false;
        }
        let notes_root = self.state.config.notes_path();
        let old_wiki = Self::calculate_wiki_path(&old_path, &notes_root);
        let new_wiki = Self::calculate_wiki_path(&new_file_path, &notes_root);
        if let Err(error) = fs::rename(&old_path, &new_file_path) {
            self.state.dialog_error = Some(format!("Failed to rename note: {error}"));
            return false;
        }
        if let Err(error) = self.update_wiki_links_after_moves(&[(old_wiki, new_wiki, old_title)]) {
            let rollback = fs::rename(&new_file_path, &old_path).err().map(|rollback| format!("; rollback failed: {rollback}"));
            self.state.dialog_error = Some(format!("Failed to update wiki links: {error}{}", rollback.unwrap_or_default()));
            return false;
        }
        self.load_notes_from_dir();
        let new_name_owned = new_name.to_string();
        for (idx, item) in self.vault.sidebar_items.iter().enumerate() {
            if let SidebarItemKind::Note { note_id } = &item.kind {
                if self.vault.note_by_id(*note_id).is_some_and(|note| note.title == new_name_owned) {
                    self.vault.selected_sidebar_index = idx;
                    self.vault.selected_note = self.note_index_for_id(*note_id).unwrap_or(0);
                    break;
                }
            }
        }
        let _ = self.load_selected_note_body();
        self.update_content_items();
        self.update_outline();
        self.state.dialog_error = None;
        true
    }

    pub fn rename_folder(&mut self, new_name: &str) -> bool {
        let new_name = new_name.trim();
        if new_name.is_empty() {
            self.state.dialog_error = Some("Folder name cannot be empty".to_string());
            return false;
        }
        let Some(old_path) = self.get_selected_folder_path() else {
            return false;
        };
        if let Err(error) = self.ensure_existing_path_in_vault(&old_path, false) {
            self.state.dialog_error = Some(error);
            return false;
        }
        let old_name = old_path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        if old_name == new_name {
            self.state.dialog_error = None;
            return true;
        }
        let Some(parent) = old_path.parent() else {
            return false;
        };
        let new_path = match self.confined_child_path(parent, new_name, None) {
            Ok(path) => path,
            Err(error) => {
                self.state.dialog_error = Some(error);
                return false;
            }
        };
        if new_path.exists() {
            self.state.dialog_error = Some(format!("Folder '{}' already exists", new_name));
            return false;
        }
        let notes_root = self.state.config.notes_path();
        let mut moves = Vec::new();
        for note in &self.vault.notes {
            if let Some(file_path) = note.file_path.as_ref().filter(|path| path.starts_with(&old_path)) {
                let old_wiki = Self::calculate_wiki_path(file_path, &notes_root);
                let relative = file_path.strip_prefix(&old_path).unwrap_or(file_path);
                let new_wiki = Self::calculate_wiki_path(&new_path.join(relative), &notes_root);
                moves.push((old_wiki, new_wiki, note.title.clone()));
            }
        }
        if let Err(error) = fs::rename(&old_path, &new_path) {
            self.state.dialog_error = Some(format!("Failed to rename folder: {error}"));
            return false;
        }
        if let Err(error) = self.update_wiki_links_after_moves(&moves) {
            let rollback = fs::rename(&new_path, &old_path).err().map(|rollback| format!("; rollback failed: {rollback}"));
            self.state.dialog_error = Some(format!("Failed to update wiki links: {error}{}", rollback.unwrap_or_default()));
            return false;
        }
        if let Some(expanded) = self.vault.folder_states.remove(&old_path) {
            self.vault.folder_states.insert(new_path.clone(), expanded);
        }
        self.load_notes_from_dir();
        let new_name_owned = new_name.to_string();
        for (idx, item) in self.vault.sidebar_items.iter().enumerate() {
            if let SidebarItemKind::Folder(folder) = &item.kind {
                if folder.path == new_path {
                    self.vault.selected_sidebar_index = idx;
                    break;
                }
            }
            if item.display_name == new_name_owned && matches!(item.kind, SidebarItemKind::Folder(_)) {
                self.vault.selected_sidebar_index = idx;
                break;
            }
        }
        self.update_content_items();
        self.update_outline();
        self.state.dialog_error = None;
        true
    }
    pub fn cut_selected_item(&mut self) -> bool {
        if let Some(item) = self.vault.sidebar_items.get(self.vault.selected_sidebar_index) {
            match &item.kind {
                SidebarItemKind::Note { note_id } => {
                    if let Some((path, title)) = self.vault.note_by_id(*note_id).and_then(|note| note.file_path.clone().map(|path| (path, note.title.clone()))) {
                        if let Err(error) = self.ensure_existing_path_in_vault(&path, false) {
                            self.state.status_message = Some(error);
                            return false;
                        }
                        self.state.status_message = Some(format!("Cut: {title}"));
                        self.vault.cut_buffer = Some(CutItem::Note { source_path: path, title });
                        return true;
                    }
                }
                SidebarItemKind::Folder(folder) => {
                    if let Err(error) = self.ensure_existing_path_in_vault(&folder.path, false) {
                        self.state.status_message = Some(error);
                        return false;
                    }
                    let name = item.display_name.clone();
                    self.vault.cut_buffer = Some(CutItem::Folder { source_path: folder.path.clone(), name: name.clone() });
                    self.state.status_message = Some(format!("Cut: {}/", name));
                    return true;
                }
            }
        }
        false
    }
    pub fn clear_cut_buffer(&mut self) {
        if self.vault.cut_buffer.is_some() {
            self.vault.cut_buffer = None;
            self.state.status_message = Some("Cut cancelled".to_string());
        }
    }
    pub fn paste_cut_item(&mut self) -> Result<(), String> {
        let cut_item = match self.vault.cut_buffer.clone() {
            Some(item) => item,
            None => return Err("Nothing to paste".to_string()),
        };
        let dest_folder = self.get_paste_destination_folder();
        let result = match cut_item {
            CutItem::Note { source_path, title } => self.move_note(&source_path, &dest_folder, &title),
            CutItem::Folder { source_path, name } => self.move_folder(&source_path, &dest_folder, &name),
        };
        if result.is_ok() {
            self.vault.cut_buffer = None;
        }
        result
    }
    pub(super) fn get_paste_destination_folder(&self) -> PathBuf {
        if let Some(item) = self.vault.sidebar_items.get(self.vault.selected_sidebar_index) {
            match &item.kind {
                SidebarItemKind::Folder(folder) => {
                    return folder.path.clone();
                }
                SidebarItemKind::Note { note_id } => {
                    if let Some(note) = self.vault.note_by_id(*note_id) {
                        if let Some(ref file_path) = note.file_path {
                            if let Some(parent) = file_path.parent() {
                                return parent.to_path_buf();
                            }
                        }
                    }
                }
            }
        }
        self.state.config.notes_path()
    }
    pub(super) fn move_note(&mut self, source: &std::path::Path, dest_folder: &std::path::Path, title: &str) -> Result<(), String> {
        if !source.exists() {
            return Err("Source file no longer exists".to_string());
        }
        self.ensure_existing_path_in_vault(source, false)?;
        let extension = source.extension().and_then(|extension| extension.to_str()).filter(|_| crate::vault::VaultFileKind::from_path(source).is_some());
        let Some(extension) = extension else {
            return Err("Unsupported document type".to_string());
        };
        let dest_path = self.confined_child_path(dest_folder, title, Some(extension))?;
        if source == dest_path {
            return Err("Already in this location".to_string());
        }
        if source.parent() == Some(dest_folder) {
            return Err("Already in this location".to_string());
        }
        if dest_path.exists() {
            return Err(format!("'{}' already exists in destination", title));
        }
        let notes_root = self.state.config.notes_path();
        let old_wiki_path = Self::calculate_wiki_path(source, &notes_root);
        let new_wiki_path = Self::calculate_wiki_path(&dest_path, &notes_root);
        fs::rename(source, &dest_path).map_err(|e| format!("Failed to move file: {}", e))?;
        if let Err(error) = self.update_wiki_links_after_moves(&[(old_wiki_path, new_wiki_path, title.to_string())]) {
            let rollback = fs::rename(&dest_path, source).err().map(|rollback| format!("; rollback failed: {rollback}")).unwrap_or_default();
            return Err(format!("Failed to update wiki links: {error}{rollback}"));
        }
        self.load_notes_from_dir();
        for (idx, item) in self.vault.sidebar_items.iter().enumerate() {
            if let SidebarItemKind::Note { note_id } = &item.kind {
                if let Some(note) = self.vault.note_by_id(*note_id) {
                    if note.file_path.as_ref() == Some(&dest_path) {
                        self.vault.selected_sidebar_index = idx;
                        self.vault.selected_note = self.note_index_for_id(*note_id).unwrap_or(0);
                        break;
                    }
                }
            }
        }
        let _ = self.load_selected_note_body();
        self.update_content_items();
        self.update_outline();
        self.state.status_message = Some(format!("Moved: {}", title));
        Ok(())
    }
    pub(super) fn move_folder(&mut self, source: &std::path::Path, dest_folder: &std::path::Path, name: &str) -> Result<(), String> {
        if !source.exists() {
            return Err("Source folder no longer exists".to_string());
        }
        self.ensure_existing_path_in_vault(source, false)?;
        let dest_path = self.confined_child_path(dest_folder, name, None)?;
        if dest_folder.starts_with(source) {
            return Err("Cannot move folder into itself".to_string());
        }
        if source == dest_path {
            return Err("Already in this location".to_string());
        }
        if source.parent() == Some(dest_folder) {
            return Err("Already in this location".to_string());
        }
        if dest_path.exists() {
            return Err(format!("Folder '{}' already exists in destination", name));
        }
        let notes_root = self.state.config.notes_path();
        let mut old_new_paths: Vec<(String, String, String)> = Vec::new(); // (old_wiki, new_wiki, title)
        for note in &self.vault.notes {
            if let Some(ref file_path) = note.file_path {
                if file_path.starts_with(source) {
                    let old_wiki = Self::calculate_wiki_path(file_path, &notes_root);
                    let relative = file_path.strip_prefix(source).unwrap_or(file_path.as_path());
                    let new_file_path = dest_path.join(relative);
                    let new_wiki = Self::calculate_wiki_path(&new_file_path, &notes_root);
                    old_new_paths.push((old_wiki, new_wiki, note.title.clone()));
                }
            }
        }
        fs::rename(source, &dest_path).map_err(|e| format!("Failed to move folder: {}", e))?;
        if let Err(error) = self.update_wiki_links_after_moves(&old_new_paths) {
            let rollback = fs::rename(&dest_path, source).err().map(|rollback| format!("; rollback failed: {rollback}")).unwrap_or_default();
            return Err(format!("Failed to update wiki links: {error}{rollback}"));
        }
        let keys_to_update: Vec<PathBuf> = self.vault.folder_states.keys().filter(|k| k.starts_with(source)).cloned().collect();
        for old_key in keys_to_update {
            if let Some(expanded) = self.vault.folder_states.remove(&old_key) {
                let relative = old_key.strip_prefix(source).unwrap_or(&old_key);
                let new_key = dest_path.join(relative);
                self.vault.folder_states.insert(new_key, expanded);
            }
        }
        self.load_notes_from_dir();
        for (idx, item) in self.vault.sidebar_items.iter().enumerate() {
            if let SidebarItemKind::Folder(folder) = &item.kind {
                if folder.path == dest_path {
                    self.vault.selected_sidebar_index = idx;
                    break;
                }
            }
        }
        self.update_content_items();
        self.update_outline();
        self.state.status_message = Some(format!("Moved: {}/", name));
        Ok(())
    }
    pub(super) fn update_wiki_links_after_moves(&self, moves: &[(String, String, String)]) -> Result<(), String> {
        if moves.is_empty() {
            return Ok(());
        }
        let notes_root = self.state.config.notes_path();
        let md_files = Self::collect_markdown_files(&notes_root);
        let mut updates = Vec::new();
        for file_path in md_files {
            let content = fs::read_to_string(&file_path).map_err(|error| format!("Could not read {}: {error}", file_path.display()))?;
            if crate::crypto::is_encrypted_content(&content) {
                let note_id = self.vault.notes.iter().find(|note| note.file_path.as_ref() == Some(&file_path)).map(|note| note.id);
                let passphrase = note_id.and_then(|id| self.encryption.passphrase_for(id)).or(self.encryption.session_passphrase.as_ref());
                let Some(passphrase) = passphrase else {
                    continue;
                };
                let Ok(plaintext) = crate::crypto::decrypt_note(&content, passphrase) else {
                    continue;
                };
                let modified_plain = self.replace_wiki_links_in_content(&plaintext, moves);
                if modified_plain != plaintext {
                    let re_encrypted = crate::crypto::encrypt_note(&modified_plain, passphrase).map_err(|error| format!("Could not re-encrypt {}: {error}", file_path.display()))?;
                    updates.push(WikiLinkUpdate { path: file_path, original: content, modified: re_encrypted });
                }
                continue;
            }
            let modified_content = self.replace_wiki_links_in_content(&content, moves);
            if modified_content != content {
                updates.push(WikiLinkUpdate { path: file_path, original: content, modified: modified_content });
            }
        }
        for (applied, update) in updates.iter().enumerate() {
            if let Err(error) = crate::vault::save_note(&update.path, &update.modified) {
                let mut rollback_errors = Vec::new();
                for previous in updates[..applied].iter().rev() {
                    if let Err(rollback) = crate::vault::save_note(&previous.path, &previous.original) {
                        rollback_errors.push(format!("{}: {rollback}", previous.path.display()));
                    }
                }
                let rollback = if rollback_errors.is_empty() { String::new() } else { format!("; rollback failed for {}", rollback_errors.join(", ")) };
                return Err(format!("Could not update {}: {error}{rollback}", update.path.display()));
            }
        }
        Ok(())
    }
    pub(super) fn collect_markdown_files(dir: &std::path::Path) -> Vec<PathBuf> {
        let mut files = Vec::new();
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                let Ok(file_type) = entry.file_type() else {
                    continue;
                };
                if file_type.is_symlink() {
                    continue;
                }
                if file_type.is_dir() {
                    files.extend(Self::collect_markdown_files(&path));
                } else if file_type.is_file() && crate::vault::VaultFileKind::from_path(&path) == Some(crate::vault::VaultFileKind::Markdown) {
                    files.push(path);
                }
            }
        }
        files
    }
    pub(super) fn replace_wiki_links_in_content(&self, content: &str, moves: &[(String, String, String)]) -> String {
        let mut line_offsets = Vec::new();
        let mut offset = 0usize;
        for line in content.split_inclusive('\n') {
            line_offsets.push(offset);
            offset = offset.saturating_add(line.len());
        }
        let mut replacements = Vec::new();
        let frontmatter_end = crate::core::markdown::frontmatter_end(content);
        crate::core::markdown::visit_document_wiki_links_with_tilde_fences(content, frontmatter_end, true, |located| {
            let Some(line_offset) = line_offsets.get(located.row).copied() else {
                return;
            };
            let target_lower = located.link.target.to_lowercase();
            let replacement = moves.iter().find(|(old_path, _, old_title)| target_lower == old_path.to_lowercase() || target_lower == old_title.to_lowercase());
            let Some((_, new_path, _)) = replacement else {
                return;
            };
            let start = line_offset.saturating_add(located.link.range.start).saturating_add(2);
            let end = start.saturating_add(located.link.target.len());
            if start <= end && end <= content.len() {
                replacements.push((start..end, new_path.clone()));
            }
        });
        if replacements.is_empty() {
            return content.to_string();
        }
        let mut result = String::with_capacity(content.len());
        let mut cursor = 0usize;
        for (range, replacement) in replacements {
            if range.start < cursor {
                continue;
            }
            result.push_str(&content[cursor..range.start]);
            result.push_str(&replacement);
            cursor = range.end;
        }
        result.push_str(&content[cursor..]);
        result
    }
    pub(super) fn calculate_wiki_path(file_path: &std::path::Path, notes_root: &std::path::Path) -> String {
        if let Ok(relative) = file_path.strip_prefix(notes_root) {
            let path_str = relative.to_string_lossy();
            if let Some(stripped) = crate::vault::strip_markdown_extension(&path_str) {
                return stripped.to_string();
            }
            path_str.to_string()
        } else {
            file_path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()
        }
    }

    pub fn complete_onboarding(&mut self) {
        self.state.config.notes_dir = self.state.input_buffer.clone();
        self.state.config.opened_dir = None;
        let _ = self.state.config.save_to_dir(&self.dependencies.config_dir);
        let notes_path = self.state.config.notes_path();
        let _ = fs::create_dir_all(&notes_path);
        let _ = fs::write(notes_path.join("01-Getting Started.md"), GETTING_STARTED_CONTENT);
        let _ = fs::write(notes_path.join("02-Demo Note.md"), DEMO_NOTE_CONTENT);
        self.state.dialog = DialogState::None;
        self.state.show_welcome = true;
        self.start_vault_scan(VaultScanKind::Launch, None);
        self.state.needs_full_clear = true;
    }

    /// Create the notes directory when it doesn't exist
    pub fn create_notes_directory(&mut self) {
        let notes_path = self.state.config.notes_path();
        if fs::create_dir_all(&notes_path).is_ok() {
            self.load_notes_from_dir();
            if self.vault.notes.is_empty() {
                self.state.dialog = DialogState::EmptyDirectory;
            } else {
                self.state.dialog = DialogState::None;
            }
        }
    }

    pub fn dismiss_welcome(&mut self) {
        self.state.show_welcome = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_DIRECTORY: AtomicU64 = AtomicU64::new(0);

    struct FixedClock;

    impl Clock for FixedClock {
        fn now(&self) -> std::time::Instant {
            std::time::Instant::now()
        }

        fn today(&self) -> NaiveDate {
            NaiveDate::from_ymd_opt(2026, 9, 10).unwrap()
        }

        fn local_now(&self) -> chrono::NaiveDateTime {
            self.today().and_hms_opt(9, 30, 0).unwrap()
        }
    }

    struct Fixture {
        app: App,
        root: PathBuf,
        vault: PathBuf,
        config_dir: PathBuf,
    }

    impl Fixture {
        fn new(mappings: impl IntoIterator<Item = (&'static str, &'static str)>) -> Self {
            let id = NEXT_DIRECTORY.fetch_add(1, Ordering::Relaxed);
            let root = std::env::temp_dir().join(format!("ekphos-note-templates-{}-{id}", std::process::id()));
            let vault = root.join("vault");
            let config_dir = root.join("config");
            fs::create_dir_all(&vault).unwrap();
            fs::create_dir_all(Config::templates_dir_in(&config_dir)).unwrap();
            let mut config = Config { general: crate::config::GeneralConfig { welcome_shown: false, check_updates: false, ..Default::default() }, ..Default::default() };
            config.frontmatter_templates = mappings.into_iter().map(|(folder, template)| (folder.to_string(), template.to_string())).collect();
            let mut dependencies = AppDependencies::headless(config_dir.clone(), root.join("cache"));
            dependencies.clock = Arc::new(FixedClock);
            let app = App::new_injected(config, vault.clone(), None, dependencies);
            Self { app, root, vault, config_dir }
        }

        fn write_template(&self, name: &str, content: &str) {
            fs::write(Config::templates_dir_in(&self.config_dir).join(name), content).unwrap();
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn dialog_created_note_uses_the_root_template() {
        let mut fixture = Fixture::new([(".", "default.yaml")]);
        fixture.write_template("default.yaml", "title: \"{{title}}\"\ncreated: \"{{date}}\"\nfolder: \"{{folder}}\"\n");
        assert!(fixture.app.create_note("Manual"));
        let content = fs::read_to_string(fixture.vault.join("Manual.md")).unwrap();
        let (frontmatter, _) = crate::vault::Frontmatter::parse(&content);
        let frontmatter = frontmatter.unwrap();
        assert_eq!(frontmatter.title.as_deref(), Some("Manual"));
        assert_eq!(frontmatter.extra["created"].as_str(), Some("2026-09-10"));
        assert_eq!(frontmatter.extra["folder"].as_str(), Some("."));
        assert!(content.ends_with("# Manual\n\n"));
    }

    #[test]
    fn rename_and_move_keep_mdx_extension() {
        let mut fixture = Fixture::new([]);
        let path = fixture.vault.join("Energy.mdx");
        fs::write(&path, "Energy $E=mc^2$").unwrap();
        fixture.app.load_notes_from_dir();
        assert!(fixture.app.select_note_by_path(&path));
        assert!(fixture.app.rename_note("Physics"));
        let folder = fixture.vault.join("Science");
        fs::create_dir(&folder).unwrap();
        fixture.app.move_note(&fixture.vault.join("Physics.mdx"), &folder, "Physics").unwrap();
        assert_eq!(fs::read_to_string(folder.join("Physics.mdx")).unwrap(), "Energy $E=mc^2$");
    }

    #[test]
    fn dialog_creates_and_opens_valid_canvas_and_base_documents() {
        let mut fixture = Fixture::new([]);

        assert!(fixture.app.create_document("Ideas.canvas", crate::vault::VaultFileKind::Canvas));
        let canvas_path = fixture.vault.join("Ideas.canvas");
        let canvas_source = fs::read_to_string(&canvas_path).unwrap();
        let (canvas, diagnostics) = crate::canvas::parse_canvas(&canvas_source).unwrap();
        assert!(canvas.nodes.is_empty());
        assert!(canvas.edges.is_empty());
        assert!(diagnostics.is_empty());
        assert_eq!(fixture.app.active_document_kind(), Some(crate::vault::VaultFileKind::Canvas));
        assert_eq!(fixture.app.current_note().and_then(|note| note.file_path.as_deref()), Some(canvas_path.as_path()));

        assert!(fixture.app.create_document("Projects.base", crate::vault::VaultFileKind::Base));
        let base_path = fixture.vault.join("Projects.base");
        let base_source = fs::read_to_string(&base_path).unwrap();
        let base = crate::bases::parse_base(&base_source).unwrap();
        assert_eq!(base.views.len(), 1);
        assert_eq!(base.views[0].kind, "table");
        assert_eq!(base.views[0].name, "Table");
        assert_eq!(fixture.app.active_document_kind(), Some(crate::vault::VaultFileKind::Base));
        assert_eq!(fixture.app.current_note().and_then(|note| note.file_path.as_deref()), Some(base_path.as_path()));
    }

    #[test]
    fn structured_document_creation_reports_duplicates_without_overwriting() {
        let mut fixture = Fixture::new([]);
        let existing = "{\"nodes\":[],\"edges\":[],\"vendor\":true}\n";
        fs::write(fixture.vault.join("Ideas.canvas"), existing).unwrap();

        assert!(!fixture.app.create_document("Ideas", crate::vault::VaultFileKind::Canvas));
        assert_eq!(fs::read_to_string(fixture.vault.join("Ideas.canvas")).unwrap(), existing);
        assert_eq!(fixture.app.state.dialog_error.as_deref(), Some("Canvas 'Ideas' already exists"));
    }

    #[test]
    fn wiki_created_note_inherits_a_template_before_creating_folders() {
        let mut fixture = Fixture::new([("Projects", "project.yaml")]);
        fixture.write_template("project.yaml", "folder: \"{{folder}}\"\ntags: [project]\n");
        assert!(fixture.app.create_note_from_wiki_target("Projects/2026/Wiki Note"));
        let content = fs::read_to_string(fixture.vault.join("Projects/2026/Wiki Note.md")).unwrap();
        let (frontmatter, _) = crate::vault::Frontmatter::parse(&content);
        let frontmatter = frontmatter.unwrap();
        assert_eq!(frontmatter.tags, ["project"]);
        assert_eq!(frontmatter.extra["folder"].as_str(), Some("Projects/2026"));
    }

    #[test]
    fn broken_wiki_template_creates_neither_note_nor_directories() {
        let mut fixture = Fixture::new([("Projects", "missing.yaml")]);
        assert!(!fixture.app.create_note_from_wiki_target("Projects/2026/Wiki Note"));
        assert!(!fixture.vault.join("Projects").exists());
        let toast = fixture.app.state.toast.as_ref().expect("template error toast");
        assert_eq!(toast.kind, ToastKind::Error);
        assert!(toast.message.contains("missing.yaml"));
    }

    #[test]
    fn broken_dialog_template_keeps_the_note_uncreated_and_reports_the_error() {
        let mut fixture = Fixture::new([(".", "missing.yaml")]);
        assert!(!fixture.app.create_note("Manual"));
        assert!(!fixture.vault.join("Manual.md").exists());
        assert!(fixture.app.state.dialog_error.as_deref().is_some_and(|error| error.contains("missing.yaml")));
    }
}
