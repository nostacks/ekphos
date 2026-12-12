use super::*;

const SPINNER_FRAMES: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
const SPINNER_FRAME_MILLIS: u128 = 100;

type ScanResult = std::io::Result<(crate::vault::Vault, Vec<crate::vault::CatalogEntry>)>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum VaultScanKind {
    Launch,
    Refresh,
    Watch,
}

pub(crate) struct VaultScan {
    kind: VaultScanKind,
    root: PathBuf,
    progress: Arc<crate::vault::ScanProgress>,
    receiver: Receiver<ScanResult>,
    started: std::time::Instant,
    spinner_frame: u128,
    focus_lost: bool,
    rescan: bool,
    launch_target: Option<PathBuf>,
}

impl Drop for VaultScan {
    fn drop(&mut self) {
        self.progress.cancel();
    }
}

pub struct VaultScanStatus {
    pub spinner: &'static str,
    pub documents: usize,
}

impl App {
    pub fn vault_scan_status(&self) -> Option<VaultScanStatus> {
        let scan = self.vault.scan.as_ref().filter(|scan| scan.kind != VaultScanKind::Watch)?;
        Some(VaultScanStatus { spinner: SPINNER_FRAMES[(scan.spinner_frame % SPINNER_FRAMES.len() as u128) as usize], documents: scan.progress.documents() })
    }

    pub fn launch_scan_status(&self) -> Option<VaultScanStatus> {
        let scan = self.vault.scan.as_ref().filter(|scan| scan.kind == VaultScanKind::Launch)?;
        Some(VaultScanStatus { spinner: SPINNER_FRAMES[(scan.spinner_frame % SPINNER_FRAMES.len() as u128) as usize], documents: scan.progress.documents() })
    }

    pub fn is_launch_scanning(&self) -> bool {
        self.vault.scan.as_ref().is_some_and(|scan| scan.kind == VaultScanKind::Launch)
    }

    pub fn is_scanning_vault(&self) -> bool {
        self.vault.scan.is_some()
    }

    pub fn cancel_vault_scan(&mut self) {
        self.vault.scan = None;
    }

    #[cfg(test)]
    pub(crate) fn set_test_vault_scan(&mut self, kind: VaultScanKind, documents: usize) -> mpsc::Sender<ScanResult> {
        let progress = Arc::new(crate::vault::ScanProgress::with_documents_for_test(documents));
        let (sender, receiver) = mpsc::channel();
        self.vault.scan = Some(VaultScan {
            kind,
            root: self.state.config.notes_path(),
            progress,
            receiver,
            started: self.dependencies.clock.now(),
            spinner_frame: 0,
            focus_lost: false,
            rescan: false,
            launch_target: None,
        });
        sender
    }

    pub fn reload_files(&mut self) {
        self.request_vault_scan(VaultScanKind::Refresh, true);
    }

    pub fn note_focus_lost(&mut self) {
        if let Some(scan) = self.vault.scan.as_mut() {
            scan.focus_lost = true;
        }
    }

    pub(crate) fn request_vault_scan(&mut self, kind: VaultScanKind, explicit: bool) {
        if self.editor.mode == Mode::Edit {
            return;
        }
        if let Some(scan) = self.vault.scan.as_mut() {
            if kind != VaultScanKind::Watch {
                if scan.kind == VaultScanKind::Watch {
                    scan.kind = kind;
                }
                scan.rescan |= explicit || scan.focus_lost;
            }
            return;
        }
        self.start_vault_scan(kind, None);
    }

    pub(crate) fn start_vault_scan(&mut self, kind: VaultScanKind, launch_target: Option<PathBuf>) {
        self.vault.scan = None;
        let root = self.state.config.notes_path();
        if !root.exists() {
            let _ = fs::create_dir_all(&root);
        }
        let progress = Arc::new(crate::vault::ScanProgress::default());
        let (sender, receiver) = mpsc::channel();
        let scan = VaultScan { kind, root: root.clone(), progress: Arc::clone(&progress), receiver, started: self.dependencies.clock.now(), spinner_frame: 0, focus_lost: false, rescan: false, launch_target };
        if self.dependencies.background_scans {
            let spawned = std::thread::Builder::new().name("ekphos-vault-scan".to_string()).spawn(move || {
                let _ = sender.send(crate::vault::Vault::scan_with_progress(&root, &progress));
            });
            if spawned.is_ok() {
                self.vault.scan = Some(scan);
                return;
            }
        }
        let result = crate::vault::Vault::scan_with_progress(&scan.root, &scan.progress);
        self.finish_vault_scan(scan, result);
    }

    pub(crate) fn poll_vault_scan(&mut self) -> bool {
        let now = self.dependencies.clock.now();
        let Some(scan) = self.vault.scan.as_mut() else {
            return false;
        };
        let frame = now.saturating_duration_since(scan.started).as_millis() / SPINNER_FRAME_MILLIS;
        let spinner_changed = scan.kind != VaultScanKind::Watch && frame != scan.spinner_frame;
        scan.spinner_frame = frame;
        if self.editor.mode == Mode::Edit {
            return spinner_changed;
        }
        let result = match scan.receiver.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return spinner_changed,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.vault.scan = None;
                return true;
            }
        };
        let Some(scan) = self.vault.scan.take() else {
            return true;
        };
        self.finish_vault_scan(scan, result);
        true
    }

    fn finish_vault_scan(&mut self, mut scan: VaultScan, result: ScanResult) {
        if scan.kind == VaultScanKind::Watch {
            self.structured.last_vault_poll = self.dependencies.clock.now();
        }
        if scan.root != self.state.config.notes_path() {
            self.start_vault_scan(VaultScanKind::Refresh, None);
            return;
        }
        let (vault, catalog) = match result {
            Ok(scanned) => scanned,
            Err(error) => {
                self.show_error_toast(format!("Could not reload vault: {error}"));
                return;
            }
        };
        match scan.kind {
            VaultScanKind::Launch => {
                self.apply_vault_catalog(vault, catalog);
                if self.vault.notes.is_empty() {
                    self.state.show_welcome = false;
                    if self.state.dialog == DialogState::None {
                        self.state.dialog = DialogState::EmptyDirectory;
                    }
                } else if let Some(target) = scan.launch_target.take() {
                    self.select_note_by_path(&target);
                }
            }
            VaultScanKind::Refresh => self.apply_refreshed_catalog(vault, catalog),
            VaultScanKind::Watch => {
                if !self.vault.inner.same_documents(&vault) {
                    self.apply_refreshed_catalog(vault, catalog);
                }
            }
        }
        if scan.rescan {
            self.start_vault_scan(VaultScanKind::Refresh, None);
        }
    }

    fn apply_refreshed_catalog(&mut self, vault: crate::vault::Vault, catalog: Vec<crate::vault::CatalogEntry>) {
        let scroll_offset = self.document.content_scroll_offset;
        let content_cursor = self.document.content_cursor;
        self.apply_vault_catalog(vault, catalog);
        self.refresh_changed_images();
        let len = self.document.content_items.len();
        self.document.content_cursor = content_cursor.min(len.saturating_sub(1));
        self.document.content_scroll_offset = if len == 0 { 0 } else { scroll_offset.clamp(1, len) };
        self.update_outline();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU64;

    static NEXT_DIRECTORY: AtomicU64 = AtomicU64::new(0);

    struct Fixture {
        app: App,
        root: PathBuf,
        vault: PathBuf,
    }

    impl Fixture {
        fn new(notes: &[&str], target: Option<&str>) -> Self {
            let id = NEXT_DIRECTORY.fetch_add(1, Ordering::Relaxed);
            let root = std::env::temp_dir().join(format!("ekphos-vault-scan-{}-{id}", std::process::id()));
            let vault = root.join("vault");
            fs::create_dir_all(&vault).unwrap();
            for note in notes {
                let path = vault.join(note);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, "# Note\n").unwrap();
            }
            let mut dependencies = AppDependencies::headless(root.join("config"), root.join("cache"));
            dependencies.background_scans = true;
            let config = Config { general: crate::config::GeneralConfig { welcome_shown: false, check_updates: false, ..Default::default() }, ..Default::default() };
            let app = App::new_injected(config, vault.clone(), target.map(|target| vault.join(target)), dependencies);
            Self { app, root, vault }
        }

        fn wait_for_scan(&mut self) {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while self.app.is_scanning_vault() {
                assert!(std::time::Instant::now() < deadline, "vault scan did not finish");
                self.app.poll_vault_scan();
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn launch_returns_before_the_scan_and_selects_the_target_when_it_lands() {
        let mut fixture = Fixture::new(&["Alpha.md", "deep/a/b/Beta.md"], Some("deep/a/b/Beta.md"));
        assert!(fixture.app.vault.notes.is_empty());
        assert!(fixture.app.vault_scan_status().is_some());
        fixture.wait_for_scan();
        assert!(fixture.app.vault_scan_status().is_none());
        assert_eq!(fixture.app.vault.notes.len(), 2);
        assert_eq!(fixture.app.current_note().map(|note| note.title.as_str()), Some("Beta"));
        assert_eq!(fixture.app.state.dialog, DialogState::None);
    }

    #[test]
    fn an_empty_folder_shows_the_empty_directory_dialog_after_the_scan() {
        let mut fixture = Fixture::new(&[], None);
        assert_eq!(fixture.app.state.dialog, DialogState::None);
        fixture.wait_for_scan();
        assert_eq!(fixture.app.state.dialog, DialogState::EmptyDirectory);
    }

    #[test]
    fn a_synchronous_reload_cancels_the_background_scan() {
        let mut fixture = Fixture::new(&["Alpha.md"], None);
        fixture.app.load_notes_from_dir();
        assert!(!fixture.app.is_scanning_vault());
        assert_eq!(fixture.app.vault.notes.len(), 1);
    }

    #[test]
    fn focus_regained_after_leaving_mid_scan_queues_another_scan() {
        let mut fixture = Fixture::new(&["Alpha.md"], None);
        fixture.app.reload_on_focus();
        assert!(!fixture.app.vault.scan.as_ref().unwrap().rescan);
        fixture.app.note_focus_lost();
        fs::write(fixture.vault.join("Gamma.md"), "# Gamma\n").unwrap();
        fixture.app.reload_on_focus();
        assert!(fixture.app.vault.scan.as_ref().unwrap().rescan);
        fixture.wait_for_scan();
        assert!(fixture.app.vault.notes.iter().any(|note| note.title == "Gamma"));
    }

    #[test]
    fn a_refresh_keeps_new_files_and_drops_deleted_ones() {
        let mut fixture = Fixture::new(&["Alpha.md", "Beta.md"], None);
        fixture.wait_for_scan();
        fs::remove_file(fixture.vault.join("Beta.md")).unwrap();
        fs::write(fixture.vault.join("Gamma.md"), "# Gamma\n").unwrap();
        fixture.app.reload_on_focus();
        assert!(fixture.app.vault_scan_status().is_some());
        fixture.wait_for_scan();
        let mut titles: Vec<&str> = fixture.app.vault.notes.iter().map(|note| note.title.as_str()).collect();
        titles.sort_unstable();
        assert_eq!(titles, ["Alpha", "Gamma"]);
    }

    #[test]
    fn an_unchanged_watch_scan_keeps_the_catalog() {
        let mut fixture = Fixture::new(&["Alpha.md"], None);
        fixture.wait_for_scan();
        let generation = fixture.app.vault.catalog_generation;
        fixture.app.request_vault_scan(VaultScanKind::Watch, false);
        assert!(fixture.app.vault_scan_status().is_none());
        fixture.wait_for_scan();
        assert_eq!(fixture.app.vault.catalog_generation, generation);
        fs::write(fixture.vault.join("Alpha.md"), "# Alpha changed\n").unwrap();
        fixture.app.request_vault_scan(VaultScanKind::Watch, false);
        fixture.wait_for_scan();
        assert_ne!(fixture.app.vault.catalog_generation, generation);
    }
}
