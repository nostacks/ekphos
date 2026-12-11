use super::*;

/// Time source used by transient UI state.
pub trait Clock: Send + Sync {
    fn now(&self) -> std::time::Instant;
    fn today(&self) -> chrono::NaiveDate;
    fn local_now(&self) -> chrono::NaiveDateTime;
}

#[derive(Debug, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> std::time::Instant {
        std::time::Instant::now()
    }
    fn today(&self) -> chrono::NaiveDate {
        chrono::Local::now().date_naive()
    }
    fn local_now(&self) -> chrono::NaiveDateTime {
        chrono::Local::now().naive_local()
    }
}

pub trait AppearanceProbe: Send + Sync {
    fn detect(&self) -> Option<Appearance>;
}

#[derive(Debug, Default)]
pub struct TerminalAppearance;

impl AppearanceProbe for TerminalAppearance {
    fn detect(&self) -> Option<Appearance> {
        match terminal_colorsaurus::theme_mode(terminal_colorsaurus::QueryOptions::default()).ok()? {
            terminal_colorsaurus::ThemeMode::Light => Some(Appearance::Light),
            _ => Some(Appearance::Dark),
        }
    }
}

#[derive(Debug, Default)]
pub struct FixedAppearance(pub Option<Appearance>);

impl AppearanceProbe for FixedAppearance {
    fn detect(&self) -> Option<Appearance> {
        self.0
    }
}

pub use crate::image_service::{DisabledNetworkImageService, NetworkImageService, SystemNetworkImageService};

#[derive(Clone)]
pub struct AppDependencies {
    pub config_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub clipboard: Arc<dyn crate::clipboard::Clipboard>,
    pub clock: Arc<dyn Clock>,
    pub network_images: Arc<dyn NetworkImageService>,
    pub appearance: Arc<dyn AppearanceProbe>,
    pub background_scans: bool,
}

impl AppDependencies {
    pub fn production() -> Self {
        Self { config_dir: Config::config_dir(), cache_dir: default_cache_dir(), clipboard: crate::clipboard::default_clipboard(), clock: Arc::new(SystemClock), network_images: Arc::new(SystemNetworkImageService), appearance: Arc::new(TerminalAppearance), background_scans: true }
    }

    pub fn headless(config_dir: PathBuf, cache_dir: PathBuf) -> Self {
        Self { config_dir, cache_dir, clipboard: Arc::new(crate::clipboard::MemoryClipboard::default()), clock: Arc::new(SystemClock), network_images: Arc::new(DisabledNetworkImageService), appearance: Arc::new(FixedAppearance::default()), background_scans: false }
    }

    pub fn appearance_for(&self, config: &Config) -> Option<Appearance> {
        config.follows_appearance().then(|| self.appearance.detect()).flatten()
    }
}
