use super::*;
use crate::crypto::{self, CryptoError, Passphrase};
use rayon::prelude::*;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use zeroize::Zeroize;

/// What to do after the user supplies a valid passphrase in the Unlock dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnlockAction {
    ViewNote { note_id: NoteId, focus_content: bool },
    EditNote { note_id: NoteId },
    DecryptNote { note_id: NoteId },
    DecryptFolder { folder_path: PathBuf },
    ChangePassphrase { note_id: NoteId },
}

/// What to do after the user sets and confirms a new passphrase.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SetPasswordAction {
    EncryptNote { note_id: NoteId },
    EncryptFolder { folder_path: PathBuf },
    ChangeNotePassphrase { note_id: NoteId },
}

/// Target for the permanent-decryption confirmation dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfirmDecryptTarget {
    Note(NoteId),
    Folder(PathBuf),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PasswordField {
    #[default]
    Primary,
    Confirm,
}

/// Transient input buffers for encryption modals. Always zeroized on close/drop.
#[derive(Default)]
pub struct EncryptionPromptState {
    pub primary: String,
    pub confirm: String,
    pub active_field: PasswordField,
    pub title: String,
    pub subtitle: Option<String>,
    pub unlock_action: Option<UnlockAction>,
    pub set_password_action: Option<SetPasswordAction>,
    pub confirm_decrypt_target: Option<ConfirmDecryptTarget>,
}

impl EncryptionPromptState {
    pub fn clear(&mut self) {
        self.primary.zeroize();
        self.primary.clear();
        self.confirm.zeroize();
        self.confirm.clear();
        self.active_field = PasswordField::Primary;
        self.title.clear();
        self.subtitle = None;
        self.unlock_action = None;
        self.set_password_action = None;
        self.confirm_decrypt_target = None;
    }

    pub fn active_input_mut(&mut self) -> &mut String {
        match self.active_field {
            PasswordField::Primary => &mut self.primary,
            PasswordField::Confirm => &mut self.confirm,
        }
    }
}

impl Drop for EncryptionPromptState {
    fn drop(&mut self) {
        self.primary.zeroize();
        self.confirm.zeroize();
    }
}

/// In-memory vault encryption session state (keyring + decrypted RAM cache).
/// All secrets and decrypted bodies live strictly in memory and are wiped on
/// lock or drop.
pub struct EncryptionState {
    pub(crate) session_passphrase: Option<Passphrase>,
    pub(crate) note_passphrases: HashMap<NoteId, Passphrase>,
    pub(crate) decrypted_bodies: HashMap<NoteId, (crate::vault::FileFingerprint, Arc<str>)>,
    pub(crate) mismatch_notes: HashSet<NoteId>,
    pub active_note_locked: bool,
    pub last_activity: Instant,
    pub prompt: EncryptionPromptState,
}

impl EncryptionState {
    pub fn new(now: Instant) -> Self {
        Self { session_passphrase: None, note_passphrases: HashMap::new(), decrypted_bodies: HashMap::new(), mismatch_notes: HashSet::new(), active_note_locked: false, last_activity: now, prompt: EncryptionPromptState::default() }
    }

    pub fn is_unlocked(&self) -> bool {
        self.session_passphrase.is_some() || !self.note_passphrases.is_empty()
    }

    pub fn has_session_passphrase(&self) -> bool {
        self.session_passphrase.is_some()
    }

    pub fn passphrase_for(&self, note_id: NoteId) -> Option<&Passphrase> {
        self.note_passphrases.get(&note_id).or(self.session_passphrase.as_ref())
    }

    pub fn clear_secrets(&mut self) {
        self.session_passphrase = None;
        self.note_passphrases.clear();
        self.decrypted_bodies.clear();
        self.mismatch_notes.clear();
        self.prompt.clear();
    }

    pub fn invalidate_note(&mut self, note_id: NoteId) {
        self.decrypted_bodies.remove(&note_id);
        self.mismatch_notes.remove(&note_id);
    }

    pub fn retain_valid(&mut self, vault: &crate::vault::Vault) {
        self.decrypted_bodies.retain(|&id, (fp, _)| vault.is_encrypted(id) && vault.fingerprint(id) == Some(*fp));
        self.note_passphrases.retain(|&id, _| vault.is_encrypted(id));
        self.mismatch_notes.retain(|&id| vault.is_encrypted(id));
    }
}

pub(crate) enum DecryptCachedError {
    Locked,
    WrongSessionPassphrase,
    Vault(crate::vault::VaultError),
    Crypto(CryptoError),
}

impl App {
    pub fn is_vault_unlocked(&self) -> bool {
        self.encryption.is_unlocked()
    }

    pub fn is_note_encrypted(&self, note_id: NoteId) -> bool {
        self.vault.note_by_id(note_id).is_some_and(|note| note.encrypted)
    }

    pub fn is_note_unlocked(&self, note_id: NoteId) -> bool {
        if !self.is_note_encrypted(note_id) {
            return true;
        }
        if self.encryption.mismatch_notes.contains(&note_id) {
            return false;
        }
        if let Some(fp) = self.vault.fingerprint(note_id) {
            if self.encryption.decrypted_bodies.get(&note_id).is_some_and(|(cached_fp, _)| *cached_fp == fp) {
                return true;
            }
        }
        self.encryption.note_passphrases.contains_key(&note_id) || self.encryption.session_passphrase.is_some()
    }

    pub fn current_note_is_encrypted(&self) -> bool {
        self.current_note().is_some_and(|note| note.encrypted)
    }

    pub fn current_note_is_locked(&self) -> bool {
        self.current_note_is_encrypted() && self.encryption.active_note_locked
    }

    pub fn has_any_encrypted_notes(&self) -> bool {
        self.vault.notes.iter().any(|note| note.encrypted)
    }

    pub fn has_locked_encrypted_notes(&self) -> bool {
        self.vault.notes.iter().any(|note| note.encrypted && !self.is_note_unlocked(note.id))
    }

    pub fn record_encryption_activity(&mut self) {
        self.encryption.last_activity = self.dependencies.clock.now();
    }

    /// Check if idle auto-lock timeout has elapsed while the vault is unlocked.
    pub fn check_auto_lock(&mut self) -> bool {
        let minutes = self.state.config.auto_lock_minutes;
        if minutes == 0 || !self.encryption.is_unlocked() {
            return false;
        }
        let elapsed = self.dependencies.clock.now().saturating_duration_since(self.encryption.last_activity);
        if elapsed >= Duration::from_secs(u64::from(minutes) * 60) {
            self.lock_vault_with_reason(Some("Vault auto-locked after inactivity"));
            return true;
        }
        false
    }

    pub fn auto_lock_poll_interval(&self) -> Option<Duration> {
        let minutes = self.state.config.auto_lock_minutes;
        if minutes == 0 || !self.encryption.is_unlocked() {
            return None;
        }
        let timeout = Duration::from_secs(u64::from(minutes) * 60);
        let elapsed = self.dependencies.clock.now().saturating_duration_since(self.encryption.last_activity);
        Some(timeout.saturating_sub(elapsed).min(Duration::from_secs(5)).max(Duration::from_millis(250)))
    }

    pub(crate) fn apply_in_memory_frontmatter(&mut self, note_id: NoteId, body: &str) {
        if let Some(index) = self.note_index_for_id(note_id) {
            if !self.vault.notes[index].kind.is_markdown() {
                return;
            }
            let (frontmatter, content_start_line) = crate::vault::Frontmatter::parse(body);
            let compact = frontmatter.map(|fm| CompactFrontmatter { tags: fm.tags.into_iter().map(String::into_boxed_str).collect(), date: fm.date.map(String::into_boxed_str) });
            self.vault.notes[index].frontmatter = compact;
            self.vault.notes[index].content_start_line = content_start_line;
        }
    }

    /// Attempt to decrypt an encrypted note using cached session or per-note keys.
    pub(crate) fn decrypt_note_with_cached_keys(&mut self, note_id: NoteId) -> Result<Arc<str>, DecryptCachedError> {
        let fingerprint = self.vault.validate(note_id).map_err(DecryptCachedError::Vault)?;
        if let Some((cached_fp, body)) = self.encryption.decrypted_bodies.get(&note_id) {
            if *cached_fp == fingerprint {
                self.encryption.mismatch_notes.remove(&note_id);
                return Ok(Arc::clone(body));
            }
        }
        let note_pass = self.encryption.note_passphrases.get(&note_id).cloned();
        let session_pass = self.encryption.session_passphrase.clone();
        if note_pass.is_none() && session_pass.is_none() {
            return Err(DecryptCachedError::Locked);
        }
        let raw = self.vault.load_raw_body(note_id).map_err(DecryptCachedError::Vault)?;
        if !crypto::is_encrypted_content(&raw) {
            return Ok(raw);
        }

        if let Some(ref pass) = note_pass {
            match crypto::decrypt_note(&raw, pass) {
                Ok(plaintext) => {
                    let body: Arc<str> = Arc::from(plaintext);
                    self.encryption.decrypted_bodies.insert(note_id, (fingerprint, Arc::clone(&body)));
                    self.encryption.mismatch_notes.remove(&note_id);
                    self.apply_in_memory_frontmatter(note_id, &body);
                    return Ok(body);
                }
                Err(CryptoError::WrongPassword) => {
                    self.encryption.note_passphrases.remove(&note_id);
                }
                Err(err) => return Err(DecryptCachedError::Crypto(err)),
            }
        }

        if let Some(ref pass) = session_pass {
            match crypto::decrypt_note(&raw, pass) {
                Ok(plaintext) => {
                    let body: Arc<str> = Arc::from(plaintext);
                    self.encryption.decrypted_bodies.insert(note_id, (fingerprint, Arc::clone(&body)));
                    self.encryption.mismatch_notes.remove(&note_id);
                    self.apply_in_memory_frontmatter(note_id, &body);
                    return Ok(body);
                }
                Err(CryptoError::WrongPassword) => {
                    self.encryption.mismatch_notes.insert(note_id);
                    return Err(DecryptCachedError::WrongSessionPassphrase);
                }
                Err(err) => return Err(DecryptCachedError::Crypto(err)),
            }
        }

        Err(DecryptCachedError::Locked)
    }

    /// Decrypt all unlocked encrypted notes into RAM (in parallel when uncached)
    /// so in-memory search, graph, tasks, and bases can operate on unlocked notes
    /// without ever persisting plaintext to disk caches.
    pub(crate) fn unlocked_encrypted_bodies(&mut self) -> HashMap<NoteId, Arc<str>> {
        if !self.encryption.is_unlocked() {
            return HashMap::new();
        }
        self.encryption.retain_valid(&self.vault.inner);

        let mut result: HashMap<NoteId, Arc<str>> = HashMap::new();
        struct DecryptJob {
            id: NoteId,
            path: PathBuf,
            fp: crate::vault::FileFingerprint,
            note_pass: Option<Passphrase>,
            session_pass: Option<Passphrase>,
        }
        let mut to_decrypt: Vec<DecryptJob> = Vec::new();

        for note in &self.vault.notes {
            if !note.encrypted {
                continue;
            }
            let Some(fp) = self.vault.fingerprint(note.id) else {
                continue;
            };
            if self.document.active_note_id == Some(note.id) && !self.encryption.active_note_locked {
                if let Some(doc) = self.document.active_document.as_ref() {
                    result.insert(note.id, doc.body_arc());
                    continue;
                }
            }
            if let Some((cached_fp, body)) = self.encryption.decrypted_bodies.get(&note.id) {
                if *cached_fp == fp {
                    result.insert(note.id, Arc::clone(body));
                    continue;
                }
            }
            if self.encryption.mismatch_notes.contains(&note.id) {
                continue;
            }
            let Some(path) = note.file_path.clone() else {
                continue;
            };
            let note_pass = self.encryption.note_passphrases.get(&note.id).cloned();
            let session_pass = self.encryption.session_passphrase.clone();
            if note_pass.is_some() || session_pass.is_some() {
                to_decrypt.push(DecryptJob { id: note.id, path, fp, note_pass, session_pass });
            }
        }

        if !to_decrypt.is_empty() {
            let decrypted: Vec<(NoteId, crate::vault::FileFingerprint, Result<Arc<str>, bool>)> = to_decrypt
                .into_par_iter()
                .filter_map(|job| {
                    let DecryptJob { id, path, fp, note_pass, session_pass } = job;
                    let raw = fs::read_to_string(&path).ok()?;
                    if !crypto::is_encrypted_content(&raw) {
                        return Some((id, fp, Ok(Arc::from(raw))));
                    }
                    if let Some(pass) = note_pass {
                        if let Ok(plain) = crypto::decrypt_note(&raw, &pass) {
                            return Some((id, fp, Ok(Arc::from(plain))));
                        }
                    }
                    if let Some(pass) = session_pass {
                        match crypto::decrypt_note(&raw, &pass) {
                            Ok(plain) => return Some((id, fp, Ok(Arc::from(plain)))),
                            Err(CryptoError::WrongPassword) => return Some((id, fp, Err(true))),
                            Err(_) => return None,
                        }
                    }
                    None
                })
                .collect();

            for (id, fp, outcome) in decrypted {
                match outcome {
                    Ok(body) => {
                        self.encryption.decrypted_bodies.insert(id, (fp, Arc::clone(&body)));
                        self.encryption.mismatch_notes.remove(&id);
                        self.apply_in_memory_frontmatter(id, &body);
                        result.insert(id, body);
                    }
                    Err(true) => {
                        self.encryption.mismatch_notes.insert(id);
                    }
                    Err(false) => {}
                }
            }
        }

        result
    }

    /// Read a note's plaintext body from active document, decrypted RAM cache,
    /// or disk (for plain notes). Returns `None` for locked encrypted notes.
    pub(crate) fn read_plain_or_unlocked_body(&mut self, note_id: NoteId) -> Option<Arc<str>> {
        if self.document.active_note_id == Some(note_id) && !self.encryption.active_note_locked {
            if let Some(doc) = self.document.active_document.as_ref() {
                return Some(doc.body_arc());
            }
        }
        if self.is_note_encrypted(note_id) {
            return self.decrypt_note_with_cached_keys(note_id).ok();
        }
        if let Some(fp) = self.vault.fingerprint(note_id) {
            if let Some(cached) = self.vault.body_cache.peek_valid(note_id, fp) {
                return Some(cached);
            }
        }
        self.vault.load_body(note_id).ok()
    }

    /// Non-mutating read used in `&self` contexts (like `has_unsaved_changes` or search hydration).
    pub(crate) fn read_cached_or_plain_body(&self, note_id: NoteId) -> Option<Arc<str>> {
        if self.document.active_note_id == Some(note_id) && !self.encryption.active_note_locked {
            if let Some(doc) = self.document.active_document.as_ref() {
                return Some(doc.body_arc());
            }
        }
        if self.is_note_encrypted(note_id) {
            if let Some(fp) = self.vault.fingerprint(note_id) {
                if let Some((cached_fp, body)) = self.encryption.decrypted_bodies.get(&note_id) {
                    if *cached_fp == fp {
                        return Some(Arc::clone(body));
                    }
                }
                if let Some(cached) = self.vault.body_cache.peek_valid(note_id, fp) {
                    return Some(cached);
                }
            }
            if let Some(pass) = self.encryption.passphrase_for(note_id) {
                if let Ok(raw) = self.vault.load_raw_body(note_id) {
                    if let Ok(plain) = crypto::decrypt_note(&raw, pass) {
                        return Some(Arc::from(plain));
                    }
                }
            }
            return None;
        }
        let path = self.vault.note_by_id(note_id)?.file_path.as_ref()?;
        fs::read_to_string(path).ok().map(Arc::from)
    }

    /// Re-encrypt plaintext for an encrypted note using its active passphrase.
    pub(crate) fn encrypt_for_note(&self, note_id: NoteId, plaintext: &str) -> Result<String, String> {
        let Some(pass) = self.encryption.passphrase_for(note_id) else {
            return Err("Note is locked; unlock it before saving".to_string());
        };
        crypto::encrypt_note(plaintext, pass).map_err(|error| format!("Encryption failed: {error}"))
    }

    /// Open the Unlock Password modal for a pending action.
    pub fn open_unlock_dialog(&mut self, action: UnlockAction) {
        self.encryption.prompt.clear();
        self.state.dialog_error = None;
        let (title, subtitle) = match &action {
            UnlockAction::ViewNote { note_id, .. } | UnlockAction::EditNote { note_id } => {
                let name = self.vault.note_by_id(*note_id).map(|n| n.title.clone()).unwrap_or_else(|| "note".to_string());
                let sub = if self.encryption.mismatch_notes.contains(note_id) { format!("'{}' uses a different password than your session password", name) } else { format!("Enter password to unlock '{}'", name) };
                ("Unlock Note".to_string(), Some(sub))
            }
            UnlockAction::DecryptNote { note_id } => {
                let name = self.vault.note_by_id(*note_id).map(|n| n.title.clone()).unwrap_or_else(|| "note".to_string());
                ("Decrypt Note".to_string(), Some(format!("Enter password to permanently decrypt '{}'", name)))
            }
            UnlockAction::DecryptFolder { folder_path } => {
                let name = folder_path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "folder".to_string());
                ("Decrypt Folder".to_string(), Some(format!("Enter password to permanently decrypt notes in '{}'", name)))
            }
            UnlockAction::ChangePassphrase { note_id } => {
                let name = self.vault.note_by_id(*note_id).map(|n| n.title.clone()).unwrap_or_else(|| "note".to_string());
                ("Unlock Note".to_string(), Some(format!("Enter current password for '{}'", name)))
            }
        };
        self.encryption.prompt.title = title;
        self.encryption.prompt.subtitle = subtitle;
        self.encryption.prompt.unlock_action = Some(action);
        self.state.dialog = DialogState::UnlockNote;
    }

    /// Open the 2-field Set Password modal (password + confirmation).
    pub fn open_set_password_dialog(&mut self, action: SetPasswordAction) {
        self.encryption.prompt.clear();
        self.state.dialog_error = None;
        let (title, subtitle) = match &action {
            SetPasswordAction::EncryptNote { note_id } => {
                let name = self.vault.note_by_id(*note_id).map(|n| n.title.clone()).unwrap_or_else(|| "note".to_string());
                ("Encrypt Note".to_string(), Some(format!("Set a password to encrypt '{}'", name)))
            }
            SetPasswordAction::EncryptFolder { folder_path } => {
                let name = folder_path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "folder".to_string());
                ("Encrypt Folder".to_string(), Some(format!("Set a password to encrypt all notes in '{}'", name)))
            }
            SetPasswordAction::ChangeNotePassphrase { note_id } => {
                let name = self.vault.note_by_id(*note_id).map(|n| n.title.clone()).unwrap_or_else(|| "note".to_string());
                ("Change Password".to_string(), Some(format!("Set a new password for '{}'", name)))
            }
        };
        self.encryption.prompt.title = title;
        self.encryption.prompt.subtitle = subtitle;
        self.encryption.prompt.set_password_action = Some(action);
        self.state.dialog = DialogState::SetEncryptionPassword;
    }

    /// Open the permanent-decryption confirmation dialog.
    pub fn open_confirm_decrypt_dialog(&mut self, target: ConfirmDecryptTarget) {
        self.encryption.prompt.clear();
        self.state.dialog_error = None;
        let (title, subtitle) = match &target {
            ConfirmDecryptTarget::Note(note_id) => {
                let name = self.vault.note_by_id(*note_id).map(|n| n.title.clone()).unwrap_or_else(|| "note".to_string());
                ("Decrypt Note".to_string(), Some(format!("Save '{}' as plain unencrypted text on disk?", name)))
            }
            ConfirmDecryptTarget::Folder(folder_path) => {
                let name = folder_path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "folder".to_string());
                ("Decrypt Folder".to_string(), Some(format!("Decrypt all encrypted notes in '{}' to plaintext on disk?", name)))
            }
        };
        self.encryption.prompt.title = title;
        self.encryption.prompt.subtitle = subtitle;
        self.encryption.prompt.confirm_decrypt_target = Some(target);
        self.state.dialog = DialogState::ConfirmDecrypt;
    }

    pub fn close_encryption_dialog(&mut self) {
        self.encryption.prompt.clear();
        self.state.dialog_error = None;
        self.state.dialog = DialogState::None;
    }

    /// Trigger encryption or decryption for the currently selected note or folder.
    pub fn toggle_encryption_for_selection(&mut self) {
        if self.state.focus == Focus::Sidebar {
            if let Some(item) = self.vault.sidebar_items.get(self.vault.selected_sidebar_index) {
                if let SidebarItemKind::Folder(folder) = &item.kind {
                    let folder_path = folder.path.clone();
                    let note_ids = self.note_ids_under_folder(&folder_path);
                    if note_ids.is_empty() {
                        self.show_toast("Folder contains no notes", ToastKind::Info);
                        return;
                    }
                    let any_plain = note_ids.iter().any(|id| !self.is_note_encrypted(*id));
                    if any_plain {
                        if let Some(pass) = self.encryption.session_passphrase.clone() {
                            match self.encrypt_folder_with_passphrase(&folder_path, &pass) {
                                Ok((encrypted, skipped)) => {
                                    let msg = if skipped > 0 { format!("Encrypted {encrypted} note(s) ({skipped} already encrypted)") } else { format!("Encrypted {encrypted} note(s)") };
                                    self.show_toast(msg, ToastKind::Success);
                                }
                                Err(error) => self.show_error_toast(error),
                            }
                        } else {
                            self.open_set_password_dialog(SetPasswordAction::EncryptFolder { folder_path });
                        }
                    } else if self.encryption.is_unlocked() {
                        self.open_confirm_decrypt_dialog(ConfirmDecryptTarget::Folder(folder_path));
                    } else {
                        self.open_unlock_dialog(UnlockAction::DecryptFolder { folder_path });
                    }
                    return;
                }
            }
        }

        let Some(note) = self.current_note().cloned() else {
            self.show_toast("No note selected", ToastKind::Info);
            return;
        };

        if note.encrypted {
            if self.encryption.passphrase_for(note.id).is_some() && !self.encryption.mismatch_notes.contains(&note.id) {
                self.open_confirm_decrypt_dialog(ConfirmDecryptTarget::Note(note.id));
            } else {
                self.open_unlock_dialog(UnlockAction::DecryptNote { note_id: note.id });
            }
        } else if let Some(pass) = self.encryption.session_passphrase.clone() {
            match self.encrypt_note_with_passphrase(note.id, &pass) {
                Ok(()) => self.show_toast(format!("Encrypted '{}'", note.title), ToastKind::Success),
                Err(error) => self.show_error_toast(error),
            }
        } else {
            self.open_set_password_dialog(SetPasswordAction::EncryptNote { note_id: note.id });
        }
    }

    /// Explicitly trigger encryption (e.g. `:encrypt` command in Vim/Helix).
    pub fn encrypt_current_note_action(&mut self) {
        let Some(note) = self.current_note().cloned() else {
            return;
        };
        if note.encrypted {
            self.show_toast("Note is already encrypted", ToastKind::Info);
            return;
        }
        if self.editor.mode == Mode::Edit && !self.save_edit_in_place() {
            return;
        }
        if let Some(pass) = self.encryption.session_passphrase.clone() {
            match self.encrypt_note_with_passphrase(note.id, &pass) {
                Ok(()) => self.show_toast(format!("Encrypted '{}'", note.title), ToastKind::Success),
                Err(error) => self.show_error_toast(error),
            }
        } else {
            self.open_set_password_dialog(SetPasswordAction::EncryptNote { note_id: note.id });
        }
    }

    /// Explicitly trigger permanent decryption (e.g. `:decrypt` command in Vim/Helix).
    pub fn decrypt_current_note_action(&mut self) {
        let Some(note) = self.current_note().cloned() else {
            return;
        };
        if !note.encrypted {
            self.show_toast("Note is not encrypted", ToastKind::Info);
            return;
        }
        if self.editor.mode == Mode::Edit && !self.save_edit_in_place() {
            return;
        }
        if self.encryption.passphrase_for(note.id).is_some() && !self.encryption.mismatch_notes.contains(&note.id) {
            self.open_confirm_decrypt_dialog(ConfirmDecryptTarget::Note(note.id));
        } else {
            self.open_unlock_dialog(UnlockAction::DecryptNote { note_id: note.id });
        }
    }

    /// Handle Enter in the Unlock Password dialog.
    pub fn submit_unlock_dialog(&mut self) {
        let raw_pass = self.encryption.prompt.primary.clone();
        if raw_pass.is_empty() {
            self.state.dialog_error = Some("Password cannot be empty".to_string());
            return;
        }
        let passphrase = Passphrase::new(raw_pass);
        let Some(action) = self.encryption.prompt.unlock_action.clone() else {
            self.close_encryption_dialog();
            return;
        };

        match action {
            UnlockAction::ViewNote { note_id, focus_content } => {
                if let Err(err) = self.verify_and_store_passphrase(note_id, passphrase) {
                    self.state.dialog_error = Some(err);
                    return;
                }
                self.close_encryption_dialog();
                self.record_encryption_activity();
                self.finish_unlock_for_note(note_id, focus_content, false);
            }
            UnlockAction::EditNote { note_id } => {
                if let Err(err) = self.verify_and_store_passphrase(note_id, passphrase) {
                    self.state.dialog_error = Some(err);
                    return;
                }
                self.close_encryption_dialog();
                self.record_encryption_activity();
                self.finish_unlock_for_note(note_id, true, true);
            }
            UnlockAction::DecryptNote { note_id } => {
                if let Err(err) = self.verify_and_store_passphrase(note_id, passphrase) {
                    self.state.dialog_error = Some(err);
                    return;
                }
                self.record_encryption_activity();
                self.open_confirm_decrypt_dialog(ConfirmDecryptTarget::Note(note_id));
            }
            UnlockAction::DecryptFolder { folder_path } => {
                let note_ids = self.note_ids_under_folder(&folder_path);
                let first_encrypted = note_ids.into_iter().find(|id| self.is_note_encrypted(*id));
                let Some(sample_id) = first_encrypted else {
                    self.close_encryption_dialog();
                    return;
                };
                if let Err(err) = self.verify_and_store_passphrase(sample_id, passphrase) {
                    self.state.dialog_error = Some(err);
                    return;
                }
                self.record_encryption_activity();
                self.open_confirm_decrypt_dialog(ConfirmDecryptTarget::Folder(folder_path));
            }
            UnlockAction::ChangePassphrase { note_id } => {
                if let Err(err) = self.verify_and_store_passphrase(note_id, passphrase) {
                    self.state.dialog_error = Some(err);
                    return;
                }
                self.record_encryption_activity();
                self.open_set_password_dialog(SetPasswordAction::ChangeNotePassphrase { note_id });
            }
        }
    }

    fn verify_and_store_passphrase(&mut self, note_id: NoteId, passphrase: Passphrase) -> Result<(), String> {
        let raw = self.vault.load_raw_body(note_id).map_err(|error| format!("Could not read note: {error}"))?;
        let fingerprint = self.vault.fingerprint(note_id).ok_or_else(|| "Note is no longer in the vault".to_string())?;
        let plaintext = crypto::decrypt_note(&raw, &passphrase).map_err(|error| match error {
            CryptoError::WrongPassword => "Incorrect password".to_string(),
            other => format!("Decryption failed: {other}"),
        })?;
        let body: Arc<str> = Arc::from(plaintext);
        if self.encryption.session_passphrase.is_none() {
            self.encryption.session_passphrase = Some(passphrase);
        } else if self.encryption.session_passphrase.as_ref() != Some(&passphrase) {
            self.encryption.note_passphrases.insert(note_id, passphrase);
        }
        self.encryption.mismatch_notes.remove(&note_id);
        self.encryption.decrypted_bodies.insert(note_id, (fingerprint, Arc::clone(&body)));
        self.apply_in_memory_frontmatter(note_id, &body);
        Ok(())
    }

    fn finish_unlock_for_note(&mut self, note_id: NoteId, focus_content: bool, enter_edit: bool) {
        if let Some(index) = self.note_index_for_id(note_id) {
            self.vault.selected_note = index;
        }
        let _ = self.load_note_body(note_id);
        self.update_content_items();
        self.update_outline();
        self.invalidate_graph_service();
        self.mark_tasks_dirty();
        self.structured.parse_key = None;
        if focus_content {
            self.state.focus = Focus::Content;
        }
        if enter_edit {
            self.enter_edit_mode();
        }
        self.show_toast("Unlocked", ToastKind::Success);
    }

    /// Handle Enter in the 2-field Set Encryption Password dialog.
    pub fn submit_set_password_dialog(&mut self) {
        if self.encryption.prompt.active_field == PasswordField::Primary {
            if self.encryption.prompt.primary.is_empty() {
                self.state.dialog_error = Some("Password cannot be empty".to_string());
                return;
            }
            self.state.dialog_error = None;
            self.encryption.prompt.active_field = PasswordField::Confirm;
            return;
        }

        if self.encryption.prompt.primary.is_empty() {
            self.state.dialog_error = Some("Password cannot be empty".to_string());
            self.encryption.prompt.active_field = PasswordField::Primary;
            return;
        }
        if self.encryption.prompt.primary != self.encryption.prompt.confirm {
            self.state.dialog_error = Some("Passwords do not match".to_string());
            self.encryption.prompt.confirm.zeroize();
            self.encryption.prompt.confirm.clear();
            return;
        }

        let passphrase = Passphrase::new(self.encryption.prompt.primary.clone());
        let Some(action) = self.encryption.prompt.set_password_action.clone() else {
            self.close_encryption_dialog();
            return;
        };
        self.close_encryption_dialog();
        self.record_encryption_activity();

        match action {
            SetPasswordAction::EncryptNote { note_id } => {
                if self.encryption.session_passphrase.is_none() {
                    self.encryption.session_passphrase = Some(passphrase.clone());
                }
                let title = self.vault.note_by_id(note_id).map(|n| n.title.clone()).unwrap_or_else(|| "note".to_string());
                match self.encrypt_note_with_passphrase(note_id, &passphrase) {
                    Ok(()) => self.show_toast(format!("Encrypted '{title}'"), ToastKind::Success),
                    Err(error) => self.show_error_toast(error),
                }
            }
            SetPasswordAction::EncryptFolder { folder_path } => {
                if self.encryption.session_passphrase.is_none() {
                    self.encryption.session_passphrase = Some(passphrase.clone());
                }
                match self.encrypt_folder_with_passphrase(&folder_path, &passphrase) {
                    Ok((encrypted, skipped)) => {
                        let msg = if skipped > 0 { format!("Encrypted {encrypted} note(s) ({skipped} already encrypted)") } else { format!("Encrypted {encrypted} note(s)") };
                        self.show_toast(msg, ToastKind::Success);
                    }
                    Err(error) => self.show_error_toast(error),
                }
            }
            SetPasswordAction::ChangeNotePassphrase { note_id } => match self.rekey_note_with_passphrase(note_id, &passphrase) {
                Ok(()) => {
                    if self.encryption.session_passphrase.as_ref() != Some(&passphrase) {
                        self.encryption.note_passphrases.insert(note_id, passphrase);
                    }
                    self.show_toast("Password updated", ToastKind::Success);
                }
                Err(error) => self.show_error_toast(error),
            },
        }
    }

    /// Execute permanent decryption after confirmation.
    pub fn confirm_decrypt_target(&mut self) {
        let Some(target) = self.encryption.prompt.confirm_decrypt_target.clone() else {
            self.close_encryption_dialog();
            return;
        };
        self.close_encryption_dialog();
        self.record_encryption_activity();

        match target {
            ConfirmDecryptTarget::Note(note_id) => {
                let Some(pass) = self.encryption.passphrase_for(note_id).cloned() else {
                    self.open_unlock_dialog(UnlockAction::DecryptNote { note_id });
                    return;
                };
                let title = self.vault.note_by_id(note_id).map(|n| n.title.clone()).unwrap_or_else(|| "note".to_string());
                match self.decrypt_note_permanently(note_id, &pass) {
                    Ok(()) => self.show_toast(format!("Decrypted '{title}'"), ToastKind::Success),
                    Err(error) => self.show_error_toast(error),
                }
            }
            ConfirmDecryptTarget::Folder(folder_path) => {
                let Some(pass) = self.encryption.session_passphrase.clone() else {
                    self.open_unlock_dialog(UnlockAction::DecryptFolder { folder_path });
                    return;
                };
                match self.decrypt_folder_permanently(&folder_path, &pass) {
                    Ok((decrypted, skipped)) => {
                        let msg = if skipped > 0 { format!("Decrypted {decrypted} note(s) ({skipped} skipped)") } else { format!("Decrypted {decrypted} note(s)") };
                        self.show_toast(msg, ToastKind::Success);
                    }
                    Err(error) => self.show_error_toast(error),
                }
            }
        }
    }

    pub fn encrypt_note_with_passphrase(&mut self, note_id: NoteId, passphrase: &Passphrase) -> Result<(), String> {
        let path = self.vault.note_by_id(note_id).and_then(|n| n.file_path.clone()).ok_or_else(|| "Note has no file path".to_string())?;
        let plaintext =
            if self.document.active_note_id == Some(note_id) && !self.encryption.active_note_locked { self.document.active_document.as_ref().map(|d| d.body().to_string()) } else { None }.map(Ok).unwrap_or_else(|| fs::read_to_string(&path).map_err(|error| format!("Could not read note: {error}")))?;

        if crypto::is_encrypted_content(&plaintext) {
            return Err("Note is already encrypted".to_string());
        }

        let envelope = crypto::encrypt_note(&plaintext, passphrase).map_err(|error| format!("Could not encrypt note: {error}"))?;
        crate::vault::save_note(&path, &envelope).map_err(|error| format!("Could not save encrypted note: {error}"))?;

        self.vault.body_cache.invalidate(note_id);
        let catalog_note = self.vault.refresh_note(note_id).map_err(|error| format!("Could not refresh note metadata: {error}"))?;
        let body_arc: Arc<str> = Arc::from(plaintext);
        self.encryption.decrypted_bodies.insert(note_id, (catalog_note.fingerprint, Arc::clone(&body_arc)));
        self.encryption.mismatch_notes.remove(&note_id);
        if self.encryption.session_passphrase.as_ref() != Some(passphrase) {
            self.encryption.note_passphrases.insert(note_id, passphrase.clone());
        }

        if let Some(index) = self.note_index_for_id(note_id) {
            let note = &mut self.vault.notes[index];
            note.encrypted = true;
            note.file_size = catalog_note.metadata.file_size;
            note.modified_time = catalog_note.modified_time;
            note.created_time = catalog_note.created_time;
        }
        self.apply_in_memory_frontmatter(note_id, &body_arc);

        if self.document.active_note_id == Some(note_id) {
            self.document.active_fingerprint = Some(catalog_note.fingerprint);
            self.document.active_document = Some(DocumentSnapshot::new(body_arc));
            self.encryption.active_note_locked = false;
            self.update_content_items();
            self.update_outline();
        }
        self.after_encryption_mutation();
        Ok(())
    }

    pub fn rekey_note_with_passphrase(&mut self, note_id: NoteId, new_passphrase: &Passphrase) -> Result<(), String> {
        let path = self.vault.note_by_id(note_id).and_then(|n| n.file_path.clone()).ok_or_else(|| "Note has no file path".to_string())?;
        let plaintext = self.read_plain_or_unlocked_body(note_id).ok_or_else(|| "Unlock the note before changing its password".to_string())?;
        let envelope = crypto::encrypt_note(&plaintext, new_passphrase).map_err(|error| format!("Could not encrypt note: {error}"))?;
        crate::vault::save_note(&path, &envelope).map_err(|error| format!("Could not save encrypted note: {error}"))?;
        self.vault.body_cache.invalidate(note_id);
        let catalog_note = self.vault.refresh_note(note_id).map_err(|error| format!("Could not refresh note metadata: {error}"))?;
        self.encryption.decrypted_bodies.insert(note_id, (catalog_note.fingerprint, Arc::clone(&plaintext)));
        self.encryption.mismatch_notes.remove(&note_id);
        if self.document.active_note_id == Some(note_id) {
            self.document.active_fingerprint = Some(catalog_note.fingerprint);
        }
        Ok(())
    }

    pub fn decrypt_note_permanently(&mut self, note_id: NoteId, passphrase: &Passphrase) -> Result<(), String> {
        let path = self.vault.note_by_id(note_id).and_then(|n| n.file_path.clone()).ok_or_else(|| "Note has no file path".to_string())?;
        let raw = fs::read_to_string(&path).map_err(|error| format!("Could not read note: {error}"))?;
        let plaintext = if crypto::is_encrypted_content(&raw) {
            crypto::decrypt_note(&raw, passphrase).map_err(|error| match error {
                CryptoError::WrongPassword => "Incorrect password".to_string(),
                other => format!("Could not decrypt note: {other}"),
            })?
        } else {
            raw
        };

        crate::vault::save_note(&path, &plaintext).map_err(|error| format!("Could not save decrypted note: {error}"))?;
        self.vault.body_cache.invalidate(note_id);
        self.encryption.decrypted_bodies.remove(&note_id);
        self.encryption.note_passphrases.remove(&note_id);
        self.encryption.mismatch_notes.remove(&note_id);

        let catalog_note = self.vault.refresh_note(note_id).map_err(|error| format!("Could not refresh note metadata: {error}"))?;
        if let Some(index) = self.note_index_for_id(note_id) {
            let note = &mut self.vault.notes[index];
            note.encrypted = false;
            note.file_size = catalog_note.metadata.file_size;
            note.modified_time = catalog_note.modified_time;
            note.created_time = catalog_note.created_time;
            note.frontmatter = catalog_note.has_frontmatter.then(|| catalog_note.metadata.frontmatter.into());
            note.content_start_line = catalog_note.content_start_line;
        }
        if self.document.active_note_id == Some(note_id) {
            self.document.active_fingerprint = Some(catalog_note.fingerprint);
            self.document.active_document = Some(DocumentSnapshot::new(Arc::from(plaintext)));
            self.encryption.active_note_locked = false;
            self.update_content_items();
            self.update_outline();
        }
        self.after_encryption_mutation();
        Ok(())
    }

    pub fn encrypt_folder_with_passphrase(&mut self, folder_path: &Path, passphrase: &Passphrase) -> Result<(usize, usize), String> {
        let note_ids = self.note_ids_under_folder(folder_path);
        let mut encrypted = 0usize;
        let mut skipped = 0usize;
        for note_id in note_ids {
            if self.is_note_encrypted(note_id) {
                skipped += 1;
                continue;
            }
            self.encrypt_note_with_passphrase(note_id, passphrase)?;
            encrypted += 1;
        }
        Ok((encrypted, skipped))
    }

    pub fn decrypt_folder_permanently(&mut self, folder_path: &Path, passphrase: &Passphrase) -> Result<(usize, usize), String> {
        let note_ids = self.note_ids_under_folder(folder_path);
        let mut decrypted = 0usize;
        let mut skipped = 0usize;
        for note_id in note_ids {
            if !self.is_note_encrypted(note_id) {
                continue;
            }
            let pass = self.encryption.note_passphrases.get(&note_id).cloned().unwrap_or_else(|| passphrase.clone());
            match self.decrypt_note_permanently(note_id, &pass) {
                Ok(()) => decrypted += 1,
                Err(_) => skipped += 1,
            }
        }
        Ok((decrypted, skipped))
    }

    fn note_ids_under_folder(&self, folder_path: &Path) -> Vec<NoteId> {
        self.vault.notes.iter().filter(|note| note.file_path.as_ref().is_some_and(|path| path.starts_with(folder_path))).map(|note| note.id).collect()
    }

    /// Lock the vault: save any dirty encrypted edit safely first, zeroize all
    /// in-memory passphrases, evict all decrypted bodies from RAM caches, and
    /// restore the locked screen for encrypted notes.
    pub fn lock_vault(&mut self) {
        self.lock_vault_with_reason(None);
    }

    pub(crate) fn lock_vault_with_reason(&mut self, reason: Option<&str>) {
        if !self.encryption.is_unlocked() && !self.has_any_encrypted_notes() {
            self.show_toast("No unlocked encrypted notes to lock", ToastKind::Info);
            return;
        }
        if !self.encryption.is_unlocked() {
            self.show_toast("Vault is already locked", ToastKind::Info);
            return;
        }

        let active_encrypted = self.current_note_is_encrypted();
        if self.editor.mode == Mode::Edit && active_encrypted {
            if self.has_unsaved_changes() {
                if !self.save_edit() {
                    self.show_error_toast("Could not save changes before locking");
                    return;
                }
            } else {
                self.cancel_edit();
            }
        }

        self.encryption.clear_secrets();
        self.vault.body_cache.evict_encrypted();

        for note in &mut self.vault.notes {
            if note.encrypted {
                note.frontmatter = None;
                note.content_start_line = 0;
            }
        }

        if active_encrypted {
            self.document.active_document = None;
            self.document.active_fingerprint = None;
            self.document.document_parse_key = None;
            self.document.content_items.clear();
            self.document.document_tables.clear();
            self.document.document_links.clear();
            self.document.document_link_ranges.clear();
            self.document.outline.clear();
            self.evict_document_services();
            self.encryption.active_note_locked = true;
            self.structured.parse_key = None;
            self.structured.base.result = None;
            self.structured.canvas.document = None;
        }

        self.after_encryption_mutation();
        self.request_memory_reclaim();
        self.show_toast(reason.unwrap_or("Vault locked"), ToastKind::Info);
    }

    fn after_encryption_mutation(&mut self) {
        self.invalidate_graph_service();
        self.mark_tasks_dirty();
        self.structured.parse_key = None;
        if let SearchPickerState::Open { content_results, hydrated_content_results, content_preview, hydration_key, search_in_progress, .. } = &mut self.search.search_picker {
            *content_results = Vec::new();
            *hydrated_content_results = Vec::new();
            *content_preview = None;
            *hydration_key = None;
            *search_in_progress = false;
        }
        self.release_search_service();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::Mutex;

    static NEXT_ENC_FIXTURE: AtomicU64 = AtomicU64::new(0);

    struct ControllableClock {
        now: Mutex<Instant>,
    }

    impl ControllableClock {
        fn new() -> Self {
            Self { now: Mutex::new(Instant::now()) }
        }

        fn advance(&self, duration: Duration) {
            let mut guard = self.now.lock().unwrap();
            *guard += duration;
        }
    }

    impl Clock for ControllableClock {
        fn now(&self) -> Instant {
            *self.now.lock().unwrap()
        }

        fn today(&self) -> NaiveDate {
            NaiveDate::from_ymd_opt(2026, 12, 12).unwrap()
        }

        fn local_now(&self) -> chrono::NaiveDateTime {
            self.today().and_hms_opt(12, 0, 0).unwrap()
        }
    }

    struct EncFixture {
        app: App,
        root: PathBuf,
        vault: PathBuf,
        cache_dir: PathBuf,
        clock: Arc<ControllableClock>,
    }

    impl EncFixture {
        fn new(setup: impl FnOnce(&Path), auto_lock_minutes: u32) -> Self {
            let id = NEXT_ENC_FIXTURE.fetch_add(1, Ordering::Relaxed);
            let root = std::env::temp_dir().join(format!("ekphos-enc-test-{}-{id}", std::process::id()));
            let vault = root.join("vault");
            let config_dir = root.join("config");
            let cache_dir = root.join("cache");
            fs::create_dir_all(&vault).unwrap();
            fs::create_dir_all(&config_dir).unwrap();
            fs::create_dir_all(&cache_dir).unwrap();
            setup(&vault);
            let config = Config { general: crate::config::GeneralConfig { welcome_shown: false, check_updates: false, auto_lock_minutes, ..Default::default() }, ..Default::default() };
            let clock = Arc::new(ControllableClock::new());
            let mut dependencies = AppDependencies::headless(config_dir, cache_dir.clone());
            dependencies.clock = Arc::clone(&clock) as Arc<dyn Clock>;
            let app = App::new_injected(config, vault.clone(), None, dependencies);
            Self { app, root, vault, cache_dir, clock }
        }

        fn select_note(&mut self, title: &str) -> NoteId {
            let idx = self.app.vault.notes.iter().position(|n| n.title == title).expect("note must exist");
            let id = self.app.vault.notes[idx].id;
            assert!(self.app.navigate_to_note(idx));
            id
        }

        fn unlock_note_via_dialog(&mut self, note_id: NoteId, password: &str) {
            self.app.open_unlock_dialog(UnlockAction::ViewNote { note_id, focus_content: true });
            self.app.encryption.prompt.primary = password.to_string();
            self.app.submit_unlock_dialog();
        }
    }

    impl Drop for EncFixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn encrypted_notes_stay_locked_on_navigation_and_unlock_across_session() {
        let pass = Passphrase::new("session-pass");
        let other_pass = Passphrase::new("other-pass");
        let mut fx = EncFixture::new(
            |vault| {
                fs::write(vault.join("Plain.md"), "# Plain\nPublic text").unwrap();
                fs::write(vault.join("SecretA.md"), crypto::encrypt_note("---\ntags: [vault]\n---\n# Secret A\nAlpha secret", &pass).unwrap()).unwrap();
                fs::write(vault.join("SecretB.md"), crypto::encrypt_note("# Secret B\nBeta secret", &pass).unwrap()).unwrap();
                fs::write(vault.join("SecretOther.md"), crypto::encrypt_note("# Other\nDifferent key", &other_pass).unwrap()).unwrap();
            },
            0,
        );

        let a_id = fx.select_note("SecretA");
        assert!(fx.app.current_note_is_encrypted());
        assert!(fx.app.current_note_is_locked());
        assert_eq!(fx.app.state.dialog, DialogState::None, "navigating must not steal focus with a modal");
        assert!(fx.app.current_body().is_none());
        assert!(fx.app.current_note().unwrap().frontmatter.is_none());
        assert!(matches!(fx.app.vault.load_body(a_id), Err(crate::vault::VaultError::Encrypted(_))));

        // Wrong password keeps dialog open with error.
        fx.unlock_note_via_dialog(a_id, "wrong");
        assert_eq!(fx.app.state.dialog, DialogState::UnlockNote);
        assert!(fx.app.state.dialog_error.is_some());
        assert!(fx.app.current_note_is_locked());

        // Right password unlocks SecretA and parses in-memory frontmatter.
        fx.app.encryption.prompt.primary = "session-pass".to_string();
        fx.app.submit_unlock_dialog();
        assert_eq!(fx.app.state.dialog, DialogState::None);
        assert!(!fx.app.current_note_is_locked());
        assert!(fx.app.current_body().unwrap().contains("Alpha secret"));
        assert!(fx.app.current_note().unwrap().frontmatter.is_some());

        // Navigating to SecretB decrypts transparently using the session password.
        fx.select_note("SecretB");
        assert!(!fx.app.current_note_is_locked());
        assert!(fx.app.current_body().unwrap().contains("Beta secret"));

        // Navigating to SecretOther (different password) fails gracefully and stays locked.
        let other_id = fx.select_note("SecretOther");
        assert!(fx.app.current_note_is_locked());
        assert!(fx.app.encryption.mismatch_notes.contains(&other_id));

        // Unlocking SecretOther with its own password succeeds without clobbering session password.
        fx.unlock_note_via_dialog(other_id, "other-pass");
        assert!(!fx.app.current_note_is_locked());
        assert!(fx.app.current_body().unwrap().contains("Different key"));
        fx.select_note("SecretA");
        assert!(!fx.app.current_note_is_locked());
    }

    #[test]
    fn editing_saving_locking_and_auto_locking_preserve_encryption_on_disk() {
        let pass = Passphrase::new("edit-pass");
        let mut fx = EncFixture::new(
            |vault| {
                fs::write(vault.join("Journal.md"), crypto::encrypt_note("# Journal\nInitial entry", &pass).unwrap()).unwrap();
            },
            5,
        );

        let id = fx.select_note("Journal");
        // Pressing edit on a locked note prompts for unlock instead of failing.
        fx.app.enter_edit_mode();
        assert_eq!(fx.app.state.dialog, DialogState::UnlockNote);
        assert_eq!(fx.app.editor.mode, Mode::Normal);

        fx.app.encryption.prompt.primary = "edit-pass".to_string();
        fx.app.submit_unlock_dialog();
        assert_eq!(fx.app.editor.mode, Mode::Edit);
        assert!(!fx.app.has_unsaved_changes(), "decrypted buffer matches encrypted file on disk");

        let disk_before = fs::read_to_string(fx.vault.join("Journal.md")).unwrap();
        fx.app.editor.insert_str(" + edited");
        assert!(fx.app.has_unsaved_changes());
        assert!(fx.app.save_edit());
        assert_eq!(fx.app.editor.mode, Mode::Normal);

        let disk_after = fs::read_to_string(fx.vault.join("Journal.md")).unwrap();
        assert!(crypto::is_encrypted_content(&disk_after));
        assert!(!disk_after.contains("Initial entry"));
        assert!(!disk_after.contains("edited"));
        assert_ne!(disk_before, disk_after, "saving must rotate nonce/salt");
        assert!(crypto::decrypt_note(&disk_after, &pass).unwrap().contains("+ edited"));

        // Advance clock past auto_lock_minutes (5m) -> vault locks automatically.
        fx.clock.advance(Duration::from_secs(5 * 60 + 1));
        assert!(fx.app.check_auto_lock());
        assert!(!fx.app.is_vault_unlocked());
        assert!(fx.app.current_note_is_locked());
        assert!(fx.app.current_body().is_none());
        assert!(fx.app.vault.body_cache.peek_valid(id, fx.app.vault.fingerprint(id).unwrap()).is_none());
    }

    #[test]
    fn search_and_graph_exclude_encrypted_notes_from_disk_caches_and_work_in_memory_when_unlocked() {
        let pass = Passphrase::new("search-pass");
        let mut fx = EncFixture::new(
            |vault| {
                fs::write(vault.join("Public.md"), "# Public\npublicword [[Secret]]\n").unwrap();
                fs::write(vault.join("Secret.md"), crypto::encrypt_note("---\ntags: [hidden]\n---\n# Secret\nsecretword [[Public]]\n", &pass).unwrap()).unwrap();
            },
            0,
        );

        // Disk search index must exclude encrypted notes.
        let index_sources = fx.app.vault.notes.iter().filter(|n| n.kind.is_markdown() && !n.encrypted).count();
        assert_eq!(index_sources, 1);

        // While locked, content search returns no hits for secretword.
        assert!(fx.app.headless_content_search("secretword").is_empty());
        assert_eq!(fx.app.headless_content_search("publicword").len(), 1);

        // Unlock -> live in-memory content search finds secretword and hydrates snippet!
        let secret_id = fx.select_note("Secret");
        fx.unlock_note_via_dialog(secret_id, "search-pass");
        let hits = fx.app.headless_content_search("secretword");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].display_name, "Secret");
        assert!(hits[0].matched_line.contains("secretword"));

        // Graph disk cache must never store encrypted note targets/tags, yet in-memory graph has the edge.
        let graph_cache = fx.cache_dir.join("graph_index.bin");
        let plain_sources: Vec<GraphSourceFile> = fx
            .app
            .vault
            .notes
            .iter()
            .filter(|n| !n.encrypted)
            .map(|n| GraphSourceFile { metadata: GraphSourceMetadata { note_id: n.id, title: n.title.clone(), path: n.title.clone(), tags: Vec::new() }, absolute_path: n.file_path.clone().unwrap(), fingerprint: GraphFileFingerprint { size: 1, modified_nanos: 1 } })
            .collect();
        let unlocked = fx.app.unlocked_encrypted_bodies();
        let ephemeral = vec![(GraphSourceMetadata { note_id: secret_id, title: "Secret".to_string(), path: "Secret".to_string(), tags: vec!["hidden".to_string()] }, unlocked.get(&secret_id).cloned().unwrap())];
        let outcome = GraphIndex::load_or_build_with_ephemeral(plain_sources, ephemeral, &graph_cache, || false).unwrap();
        assert_eq!(outcome.index.nodes.len(), 2);
        let cache_bytes = fs::read(&graph_cache).unwrap();
        assert!(!String::from_utf8_lossy(&cache_bytes).contains("hidden"), "encrypted tags must never touch disk cache");

        // Lock again -> search returns 0 hits for secretword.
        fx.app.lock_vault();
        assert!(fx.app.headless_content_search("secretword").is_empty());
    }

    #[test]
    fn tasks_bases_folder_encryption_and_wikilink_renames_respect_encryption() {
        let pass = Passphrase::new("full-pass");
        let mut fx = EncFixture::new(
            |vault| {
                fs::create_dir_all(vault.join("Private")).unwrap();
                fs::write(vault.join("Target.md"), "# Target\n").unwrap();
                fs::write(vault.join("Private/One.md"), "---\nstatus: open\n---\n# One\n- [ ] #task Secret todo\nSee [[Target]]\n").unwrap();
                fs::write(vault.join("Private/Two.md"), "# Two\nSecond private note\n").unwrap();
            },
            0,
        );

        // Encrypt whole folder.
        let (count, skipped) = fx.app.encrypt_folder_with_passphrase(&fx.vault.join("Private"), &pass).unwrap();
        assert_eq!((count, skipped), (2, 0));
        fx.app.encryption.session_passphrase = Some(pass.clone());
        assert!(crypto::is_encrypted_content(&fs::read_to_string(fx.vault.join("Private/One.md")).unwrap()));
        assert!(crypto::is_encrypted_content(&fs::read_to_string(fx.vault.join("Private/Two.md")).unwrap()));

        // Unlocked task view sees task and toggling it keeps the file encrypted on disk!
        fx.app.open_task_view();
        let started = Instant::now();
        while !fx.app.poll_task_scan() {
            assert!(started.elapsed() < Duration::from_secs(5));
            std::thread::yield_now();
        }
        assert_eq!(fx.app.tasks.tasks.len(), 1);
        assert_eq!(fx.app.tasks.tasks[0].text, "Secret todo");
        fx.app.toggle_task_from_view();
        let disk_after_toggle = fs::read_to_string(fx.vault.join("Private/One.md")).unwrap();
        assert!(crypto::is_encrypted_content(&disk_after_toggle));
        assert!(crypto::decrypt_note(&disk_after_toggle, &pass).unwrap().contains("- [x] #task Secret todo"));

        // Wikilink rename while unlocked updates link inside encrypted note and keeps it encrypted.
        fx.app.update_wiki_links_after_moves(&[("Target".to_string(), "Renamed".to_string(), "Target".to_string())]).unwrap();
        let disk_after_rename = fs::read_to_string(fx.vault.join("Private/One.md")).unwrap();
        assert!(crypto::is_encrypted_content(&disk_after_rename));
        assert!(crypto::decrypt_note(&disk_after_rename, &pass).unwrap().contains("[[Renamed]]"));

        // Decrypt whole folder back to plaintext.
        let (dec_count, dec_skipped) = fx.app.decrypt_folder_permanently(&fx.vault.join("Private"), &pass).unwrap();
        assert_eq!((dec_count, dec_skipped), (2, 0));
        assert!(!crypto::is_encrypted_content(&fs::read_to_string(fx.vault.join("Private/One.md")).unwrap()));
    }

    #[test]
    fn locked_screen_and_password_modals_render_cleanly_and_mask_passwords() {
        let pass = Passphrase::new("ultra-secret-pw");
        let mut fx = EncFixture::new(
            |vault| {
                fs::write(vault.join("Locked.md"), crypto::encrypt_note("# Hidden\nSecret body", &pass).unwrap()).unwrap();
            },
            0,
        );
        let id = fx.select_note("Locked");
        let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();

        // Locked view renders cleanly in both Outlined and Flat styles.
        for style in [StyleMode::Outlined, StyleMode::Flat] {
            fx.app.state.config.style = style;
            terminal.draw(|frame| crate::ui::render(frame, &mut fx.app)).unwrap();
            let rendered: String = terminal.backend().buffer().content.iter().map(|cell| cell.symbol()).collect();
            assert!(rendered.contains("Encrypted note"), "locked screen must render title in {style:?}");
            assert!(!rendered.contains("Secret body"));

            // Unlock modal masks typed password characters.
            fx.app.open_unlock_dialog(UnlockAction::ViewNote { note_id: id, focus_content: true });
            fx.app.encryption.prompt.primary = "ultra-secret-pw".to_string();
            terminal.draw(|frame| crate::ui::render(frame, &mut fx.app)).unwrap();
            let modal: String = terminal.backend().buffer().content.iter().map(|cell| cell.symbol()).collect();
            assert!(modal.contains("Unlock Note"));
            assert!(modal.contains("•••••"));
            assert!(!modal.contains("ultra-secret-pw"), "password must never be rendered in plaintext");
            fx.app.close_encryption_dialog();
        }
    }
}
