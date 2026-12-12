use super::*;
use chrono::{Datelike, NaiveDate};
use std::time::{Duration, Instant};

const FRAME: Duration = Duration::from_millis(80);

#[derive(Debug, Clone, Copy)]
pub(crate) struct WelcomeSnow {
    started: Instant,
    frame: u32,
}

impl WelcomeSnow {
    pub(crate) fn elapsed(&self) -> Duration {
        FRAME * self.frame
    }
}

fn is_christmas_season(date: NaiveDate) -> bool {
    date.month() == 12 && date.day() <= 26
}

fn frame_at(started: Instant, now: Instant) -> u32 {
    (now.saturating_duration_since(started).as_millis() / FRAME.as_millis()) as u32
}

impl App {
    fn should_snow(&self) -> bool {
        self.state.show_welcome && self.state.dialog == DialogState::None && self.state.config.easter_egg && !self.is_launch_scanning() && is_christmas_season(self.dependencies.clock.today())
    }

    pub(crate) fn poll_welcome_snow(&mut self) -> bool {
        if !self.should_snow() {
            return self.state.welcome_snow.take().is_some();
        }
        let now = self.dependencies.clock.now();
        let Some(snow) = self.state.welcome_snow.as_mut() else {
            self.state.welcome_snow = Some(WelcomeSnow { started: now, frame: 0 });
            return true;
        };
        let frame = frame_at(snow.started, now);
        let changed = frame != snow.frame;
        snow.frame = frame;
        changed
    }

    pub(crate) fn welcome_snow_poll_interval(&self) -> Option<Duration> {
        let snow = self.state.welcome_snow.as_ref()?;
        let elapsed = self.dependencies.clock.now().saturating_duration_since(snow.started);
        Some((FRAME * (snow.frame + 1)).saturating_sub(elapsed).max(Duration::from_millis(1)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::Mutex;

    static NEXT_DIRECTORY: AtomicU64 = AtomicU64::new(0);

    struct ManualClock {
        date: NaiveDate,
        now: Mutex<Instant>,
    }

    impl ManualClock {
        fn advance(&self, duration: Duration) {
            *self.now.lock().unwrap() += duration;
        }
    }

    impl Clock for ManualClock {
        fn now(&self) -> Instant {
            *self.now.lock().unwrap()
        }

        fn today(&self) -> NaiveDate {
            self.date
        }

        fn local_now(&self) -> chrono::NaiveDateTime {
            self.date.and_hms_opt(9, 30, 0).unwrap()
        }
    }

    struct Fixture {
        app: App,
        clock: Arc<ManualClock>,
        root: PathBuf,
    }

    impl Fixture {
        fn new(month: u32, day: u32, easter_egg: bool) -> Self {
            let id = NEXT_DIRECTORY.fetch_add(1, Ordering::Relaxed);
            let root = std::env::temp_dir().join(format!("ekphos-welcome-snow-{}-{id}", std::process::id()));
            let vault = root.join("vault");
            fs::create_dir_all(&vault).unwrap();
            fs::write(vault.join("note.md"), "# Note\n").unwrap();
            let config = Config { general: crate::config::GeneralConfig { check_updates: false, easter_egg, ..Default::default() }, ..Default::default() };
            let clock = Arc::new(ManualClock { date: NaiveDate::from_ymd_opt(2026, month, day).unwrap(), now: Mutex::new(Instant::now()) });
            let mut dependencies = AppDependencies::headless(root.join("config"), root.join("cache"));
            dependencies.clock = clock.clone();
            let mut app = App::new_injected(config, vault, None, dependencies);
            app.state.dialog = DialogState::None;
            app.state.show_welcome = true;
            Self { app, clock, root }
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn it_snows_from_december_first_through_the_twenty_sixth() {
        for (month, day, expected) in [(11, 30, false), (12, 1, true), (12, 25, true), (12, 26, true), (12, 27, false), (1, 1, false)] {
            let mut fixture = Fixture::new(month, day, true);
            assert_eq!(fixture.app.poll_welcome_snow(), expected, "{month}-{day}");
            assert_eq!(fixture.app.state.welcome_snow.is_some(), expected, "{month}-{day}");
        }
    }

    #[test]
    fn the_easter_egg_option_turns_snow_off() {
        let mut fixture = Fixture::new(12, 25, false);
        assert!(!fixture.app.poll_welcome_snow());
        assert!(fixture.app.welcome_snow_poll_interval().is_none());
    }

    #[test]
    fn frames_advance_with_the_clock_and_stop_when_the_dialog_closes() {
        let mut fixture = Fixture::new(12, 25, true);
        assert!(fixture.app.poll_welcome_snow());
        assert!(!fixture.app.poll_welcome_snow());
        assert_eq!(fixture.app.welcome_snow_poll_interval(), Some(FRAME));
        fixture.clock.advance(FRAME * 3);
        assert!(fixture.app.poll_welcome_snow());
        assert_eq!(fixture.app.state.welcome_snow.unwrap().elapsed(), FRAME * 3);
        fixture.app.dismiss_welcome();
        assert!(fixture.app.poll_welcome_snow());
        assert!(!fixture.app.poll_welcome_snow());
        assert!(fixture.app.welcome_snow_poll_interval().is_none());
    }
}
