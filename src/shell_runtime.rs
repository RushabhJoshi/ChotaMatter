use gpui_kit::QuitMode;

use crate::close_lifecycle::{ClosePlatform, should_hide_on_start};
use crate::servers::ViewId;

/// App-level quit policy mirrored from GPUI's [`QuitMode`] for sans-I/O testing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShellQuitMode {
    Default,
    Explicit,
}

impl ShellQuitMode {
    pub const fn to_gpui_quit_mode(self) -> QuitMode {
        match self {
            Self::Default => QuitMode::Default,
            Self::Explicit => QuitMode::Explicit,
        }
    }
}

/// Startup decision for whether to open the **Main Window** immediately or start headlessly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartupWindowDecision {
    OpenMainWindow,
    StartHeadless,
}

/// Outcome returned when an attached **Main Window** is closed or destroyed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MainWindowDetachOutcome {
    /// Keep **Server Runtime**, WebSockets, IPC, and any open **Popout Windows** alive.
    StayHeadless,
    /// Follow the platform default quit policy when the last window closes.
    FollowDefaultQuit,
    /// Explicit quit is already underway; continue teardown.
    Quitting,
}

/// Decision returned when foregrounding/restoring the **Main Window** is requested
/// (notification click, Dock reopen, second-instance IPC, or tray click).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActivateMainWindowAction {
    /// Activate the currently attached **Main Window**.
    ActivateExisting,
    /// Recreate and re-attach the **Main Window** from live app state.
    RecreateAndAttach,
    /// Ignore activation because an explicit quit is already in progress.
    IgnoreQuitting,
}

/// Ordered teardown plan produced for an explicit `Quit` command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExplicitQuitPlan {
    pub flush_main_window_bounds: bool,
    pub popouts_to_close: Vec<ViewId>,
    pub release_single_instance_lock: bool,
    pub exit_app: bool,
}

/// Sans-I/O coordinator for app-level headless runtime ownership and **Main Window**
/// attach/detach lifecycle under `ADR-0007`.
#[derive(Debug, Clone)]
pub struct HeadlessShellCoordinator {
    tray_active: bool,
    quit_mode: ShellQuitMode,
    main_window_attached: bool,
    will_app_quit: bool,
}

impl HeadlessShellCoordinator {
    pub const fn new(tray_active: bool) -> Self {
        Self {
            tray_active,
            quit_mode: Self::quit_mode_for_tray(tray_active),
            main_window_attached: false,
            will_app_quit: false,
        }
    }

    pub const fn quit_mode_for_tray(tray_active: bool) -> ShellQuitMode {
        if tray_active {
            ShellQuitMode::Explicit
        } else {
            ShellQuitMode::Default
        }
    }

    #[allow(dead_code)]
    pub const fn tray_active(&self) -> bool {
        self.tray_active
    }

    #[allow(dead_code)]
    pub const fn quit_mode(&self) -> ShellQuitMode {
        self.quit_mode
    }

    #[allow(dead_code)]
    pub const fn is_main_window_attached(&self) -> bool {
        self.main_window_attached
    }

    #[allow(dead_code)]
    pub const fn will_app_quit(&self) -> bool {
        self.will_app_quit
    }

    /// Updates **System Tray** availability and returns the new [`ShellQuitMode`] when it changed.
    pub fn set_tray_active(&mut self, tray_active: bool) -> Option<ShellQuitMode> {
        let prev_mode = self.quit_mode;
        self.tray_active = tray_active;
        self.quit_mode = Self::quit_mode_for_tray(tray_active);
        (self.quit_mode != prev_mode).then_some(self.quit_mode)
    }

    /// Chooses whether startup opens the **Main Window** immediately or stays headless.
    pub const fn startup_window_decision(&self, hide_on_start: bool) -> StartupWindowDecision {
        if should_hide_on_start(hide_on_start, self.tray_active) {
            StartupWindowDecision::StartHeadless
        } else {
            StartupWindowDecision::OpenMainWindow
        }
    }

    pub fn on_main_window_attached(&mut self) {
        self.main_window_attached = true;
    }

    /// Records **Main Window** detachment and returns whether headless execution continues.
    pub fn on_main_window_detached(&mut self, platform: ClosePlatform) -> MainWindowDetachOutcome {
        self.main_window_attached = false;
        if self.will_app_quit {
            return MainWindowDetachOutcome::Quitting;
        }
        match self.quit_mode {
            ShellQuitMode::Explicit => MainWindowDetachOutcome::StayHeadless,
            ShellQuitMode::Default => match platform {
                ClosePlatform::MacOs => MainWindowDetachOutcome::StayHeadless,
                ClosePlatform::Linux | ClosePlatform::Windows => {
                    MainWindowDetachOutcome::FollowDefaultQuit
                }
            },
        }
    }

    /// Decides how to handle a foreground/restore request.
    pub const fn on_activate_requested(&self) -> ActivateMainWindowAction {
        if self.will_app_quit {
            ActivateMainWindowAction::IgnoreQuitting
        } else if self.main_window_attached {
            ActivateMainWindowAction::ActivateExisting
        } else {
            ActivateMainWindowAction::RecreateAndAttach
        }
    }

    /// Begins an explicit `Quit` and returns the ordered teardown steps.
    ///
    /// Returns `None` if teardown has already started so duplicate quit requests are idempotent.
    pub fn begin_explicit_quit(&mut self, open_popouts: Vec<ViewId>) -> Option<ExplicitQuitPlan> {
        if self.will_app_quit {
            return None;
        }
        self.will_app_quit = true;
        Some(ExplicitQuitPlan {
            flush_main_window_bounds: true,
            popouts_to_close: open_popouts,
            release_single_instance_lock: true,
            exit_app: true,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tray_availability_switches_quit_mode_between_explicit_and_default() {
        let mut coordinator = HeadlessShellCoordinator::new(false);
        assert_eq!(coordinator.quit_mode(), ShellQuitMode::Default);
        assert_eq!(
            coordinator.quit_mode().to_gpui_quit_mode(),
            QuitMode::Default
        );

        assert_eq!(
            coordinator.set_tray_active(true),
            Some(ShellQuitMode::Explicit)
        );
        assert_eq!(coordinator.quit_mode(), ShellQuitMode::Explicit);
        assert_eq!(
            coordinator.quit_mode().to_gpui_quit_mode(),
            QuitMode::Explicit
        );
        assert_eq!(coordinator.set_tray_active(true), None);

        assert_eq!(
            coordinator.set_tray_active(false),
            Some(ShellQuitMode::Default)
        );
        assert_eq!(coordinator.quit_mode(), ShellQuitMode::Default);
    }

    #[test]
    fn startup_window_decision_requires_active_tray_for_headless_start() {
        let no_tray = HeadlessShellCoordinator::new(false);
        assert_eq!(
            no_tray.startup_window_decision(true),
            StartupWindowDecision::OpenMainWindow
        );
        assert_eq!(
            no_tray.startup_window_decision(false),
            StartupWindowDecision::OpenMainWindow
        );

        let with_tray = HeadlessShellCoordinator::new(true);
        assert_eq!(
            with_tray.startup_window_decision(true),
            StartupWindowDecision::StartHeadless
        );
        assert_eq!(
            with_tray.startup_window_decision(false),
            StartupWindowDecision::OpenMainWindow
        );
    }

    #[test]
    fn detaching_main_window_stays_headless_under_explicit_and_follows_default_otherwise() {
        let mut explicit = HeadlessShellCoordinator::new(true);
        explicit.on_main_window_attached();
        assert_eq!(
            explicit.on_activate_requested(),
            ActivateMainWindowAction::ActivateExisting
        );
        assert_eq!(
            explicit.on_main_window_detached(ClosePlatform::Linux),
            MainWindowDetachOutcome::StayHeadless
        );
        assert!(!explicit.is_main_window_attached());
        assert_eq!(
            explicit.on_activate_requested(),
            ActivateMainWindowAction::RecreateAndAttach
        );

        let mut default_linux = HeadlessShellCoordinator::new(false);
        default_linux.on_main_window_attached();
        assert_eq!(
            default_linux.on_main_window_detached(ClosePlatform::Linux),
            MainWindowDetachOutcome::FollowDefaultQuit
        );

        let mut default_windows = HeadlessShellCoordinator::new(false);
        default_windows.on_main_window_attached();
        assert_eq!(
            default_windows.on_main_window_detached(ClosePlatform::Windows),
            MainWindowDetachOutcome::FollowDefaultQuit
        );

        let mut default_macos = HeadlessShellCoordinator::new(false);
        default_macos.on_main_window_attached();
        assert_eq!(
            default_macos.on_main_window_detached(ClosePlatform::MacOs),
            MainWindowDetachOutcome::StayHeadless
        );
    }

    #[test]
    fn explicit_quit_teardown_runs_cleanly_without_main_window_and_is_idempotent() {
        let mut coordinator = HeadlessShellCoordinator::new(true);
        let popout_ids = vec![
            ViewId("popout-1".to_string()),
            ViewId("popout-2".to_string()),
        ];

        let plan = coordinator
            .begin_explicit_quit(popout_ids.clone())
            .expect("first quit returns teardown plan");
        assert_eq!(
            plan,
            ExplicitQuitPlan {
                flush_main_window_bounds: true,
                popouts_to_close: popout_ids,
                release_single_instance_lock: true,
                exit_app: true,
            }
        );
        assert!(coordinator.will_app_quit());
        assert_eq!(
            coordinator.on_activate_requested(),
            ActivateMainWindowAction::IgnoreQuitting
        );
        assert_eq!(
            coordinator.on_main_window_detached(ClosePlatform::Linux),
            MainWindowDetachOutcome::Quitting
        );
        assert_eq!(coordinator.begin_explicit_quit(Vec::new()), None);
    }
}
