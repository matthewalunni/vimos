//! `vimos daemon`: an accessory NSApplication on the main thread. Socket commands, key
//! capture and workspace notifications all hop onto the main queue to reach the controller.
//! The run loop, socket and hotkeys start at once; the controller only once Accessibility
//! is granted.
use crate::config_path::config_path;
use crate::controller::{Command, Controller};
use crate::ipc;
use block2::RcBlock;
use dispatch2::{DispatchQueue, DispatchTime};
use objc2::MainThreadMarker;
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSRunningApplication, NSWorkspace,
    NSWorkspaceApplicationKey, NSWorkspaceDidActivateApplicationNotification,
    NSWorkspaceDidLaunchApplicationNotification,
};
use objc2_foundation::{NSNotification, NSOperationQueue};
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::ptr::NonNull;
use std::sync::Arc;
use std::time::Duration;
use vimos_core::{Config, HINT_IDLE_TIMEOUT, Hotkeys};
use vimos_macos::hotkeys::{HotkeyRegistry, hotkey_list, status_lines};
use vimos_macos::platform::MacPlatform;
use vimos_platform::CaptureEvent;

thread_local! {
    static CONTROLLER: RefCell<Option<Controller<MacPlatform>>> = const { RefCell::new(None) };
    static HOTKEYS: RefCell<Option<HotkeyRegistry>> = const { RefCell::new(None) };
}

/// Runs `f` on the controller (main thread only), then re-arms the hint idle timer.
fn with_controller(f: impl FnOnce(&mut Controller<MacPlatform>) + Send + 'static) {
    run_on_controller(Box::new(f));
}

type Job = Box<dyn FnOnce(&mut Controller<MacPlatform>) + Send>;

fn run_on_controller(f: Job) {
    CONTROLLER.with(|cell| {
        let Ok(mut guard) = cell.try_borrow_mut() else {
            // Re-entered from inside the controller: try again on the next turn.
            DispatchQueue::main().exec_async(move || run_on_controller(f));
            return;
        };
        if let Some(c) = guard.as_mut() {
            f(c);
            if let Some(g) = c.hint_idle_generation() {
                let when = DispatchTime::try_from(HINT_IDLE_TIMEOUT).unwrap_or(DispatchTime::NOW);
                let _ = DispatchQueue::main()
                    .after(when, move || with_controller(move |c| c.on_idle(g)));
            }
            if let Some(req) = c.take_text_request() {
                // Capture and OCR take a few hundred ms: never on the main thread, where
                // the key tap runs.
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(req.delay_ms));
                    let result = vimos_macos::ocr::read_text(req.area, req.window);
                    DispatchQueue::main().exec_async(move || {
                        with_controller(move |c| c.on_text(req.generation, result))
                    });
                });
            }
        }
    });
}

fn load_config() -> Config {
    let path = config_path();
    let (config, warnings) = Config::load(&path);
    for w in warnings {
        eprintln!("vimos: {}: {w}", path.display());
    }
    config
}

fn handle(c: &mut Controller<MacPlatform>, command: Command) {
    if command == Command::Reload {
        let config = load_config();
        register_hotkeys(&config.hotkeys);
        c.set_config(config);
        eprintln!("vimos: config reloaded");
    }
    c.command(command);
}

/// Hotkey id (see `vimos_macos::hotkeys`) → the socket command it stands for.
fn hotkey_command(id: u32) -> Option<Command> {
    match id {
        1 => Some(Command::Hint),
        2 => Some(Command::Scroll),
        3 => Some(Command::Grid),
        4 => Some(Command::Visual),
        _ => None,
    }
}

/// (Re)registers the global hotkeys (main thread) and rewrites the status file for
/// `vimos doctor`: one line per refused hotkey, removed when there are none.
fn register_hotkeys(hotkeys: &Hotkeys) {
    let keys = hotkey_list(hotkeys);
    let results = HOTKEYS.with(|cell| {
        let mut reg = cell.borrow_mut();
        let reg = reg.get_or_insert_with(|| {
            HotkeyRegistry::new(Box::new(|id| {
                if let Some(command) = hotkey_command(id) {
                    DispatchQueue::main().exec_async(move || on_command(command));
                }
            }))
        });
        reg.register(&keys)
    });
    let lines = status_lines(&results, &keys);
    for l in &lines {
        eprintln!("vimos: {l}");
    }
    let path = ipc::status_path();
    let written = if lines.is_empty() {
        match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    } else {
        std::fs::create_dir_all(path.parent().unwrap_or(&path))
            .and_then(|()| std::fs::write(&path, lines.join("\n") + "\n"))
    };
    if let Err(e) = written {
        eprintln!("vimos: can't update {}: {e}", path.display());
    }
}

/// The pid of the app a workspace notification is about.
fn pid_of(n: &NSNotification) -> Option<i32> {
    n.userInfo()
        .and_then(|info| info.objectForKey(unsafe { NSWorkspaceApplicationKey }))
        .and_then(|app| app.downcast::<NSRunningApplication>().ok())
        .map(|app| app.processIdentifier())
}

/// Whether a permission vimos needs is granted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Permission {
    Granted,
    Missing,
}

impl From<bool> for Permission {
    fn from(granted: bool) -> Self {
        if granted {
            Permission::Granted
        } else {
            Permission::Missing
        }
    }
}

/// (Accessibility, Screen Recording) for this process.
///
/// macOS caches the Accessibility answer inside a running process: a grant made after
/// launch only shows up here once the daemon has re-exec'd itself (see `poll_for_trust`).
pub fn permissions() -> (Permission, Permission) {
    (
        vimos_macos::ax::is_trusted().into(),
        vimos_macos::ocr::screen_recording_allowed().into(),
    )
}

/// Set on the re-exec after a grant, so a fresh process that still isn't trusted doesn't
/// restart itself in a loop.
const REEXECED: &str = "VIMOS_REEXECED";
/// Set on the re-exec after a grant when the Settings window was open, to reopen it.
const OPEN_SETTINGS: &str = "VIMOS_OPEN_SETTINGS";

thread_local! {
    static REOPEN_SETTINGS: Cell<bool> = const { Cell::new(false) };
}

/// True once if this process was started by a re-exec that wants Settings reopened.
pub fn take_reopen_request() -> bool {
    REOPEN_SETTINGS.with(|r| r.replace(false))
}

/// Whether the Settings window is open (replaced by the real window in Task 8).
fn settings_window_open() -> bool {
    false
}

/// Delay before trust poll number `attempt` (0-based): every 2 s for the first minute,
/// then every 15 s.
fn poll_interval(attempt: u32) -> Duration {
    Duration::from_secs(if attempt < 30 { 2 } else { 15 })
}

/// What a command does before the controller exists (no Accessibility permission yet).
#[derive(Debug, PartialEq, Eq)]
enum BeforeTrust {
    /// Reload config and hotkeys; there is no controller to hand the config to.
    Reload,
    /// Needs the controller: tell the user permission is missing.
    NeedsPermission,
}

fn before_trust(command: Command) -> BeforeTrust {
    match command {
        Command::Reload => BeforeTrust::Reload,
        Command::Hint | Command::Scroll | Command::Grid | Command::Visual => {
            BeforeTrust::NeedsPermission
        }
    }
}

/// A socket or hotkey command arriving before Accessibility is granted (main thread).
fn on_command_before_trust(command: Command) {
    match before_trust(command) {
        BeforeTrust::Reload => {
            register_hotkeys(&load_config().hotkeys);
            eprintln!("vimos: config reloaded");
        }
        BeforeTrust::NeedsPermission => eprintln!("vimos: needs Accessibility permission"),
    }
}

/// Routes a socket or hotkey command (main thread) to the controller, or, before it
/// exists, to `on_command_before_trust`.
fn on_command(command: Command) {
    // Already borrowed means we're inside the controller, so it exists.
    let started = CONTROLLER.with(|cell| cell.try_borrow().map_or(true, |c| c.is_some()));
    if started {
        with_controller(move |c| handle(c, command));
    } else {
        on_command_before_trust(command);
    }
}

/// Builds the controller. Needs Accessibility permission.
fn start_controller(mtm: MainThreadMarker, config: Config) -> Result<(), String> {
    let platform = MacPlatform::new(mtm, config.hint.font_size).map_err(|e| {
        format!("{e}. Grant Accessibility to the app running vimos (System Settings → Privacy & Security → Accessibility).")
    })?;
    platform.prime_running();
    let sink = Arc::new(|e: CaptureEvent| {
        DispatchQueue::main().exec_async(move || with_controller(move |c| c.on_event(e)))
    });
    CONTROLLER.with(|cell| *cell.borrow_mut() = Some(Controller::new(platform, config, sink)));
    Ok(())
}

/// Without Accessibility permission the controller can't be built. Since macOS caches the
/// answer inside a running process, a grant is never seen here: instead a fresh
/// `vimos trusted` child is asked on a timer (off the main thread), and once it says yes
/// this process replaces itself with a fresh copy of the daemon.
fn poll_for_trust(exe: PathBuf, attempt: u32) {
    let when = DispatchTime::try_from(poll_interval(attempt)).unwrap_or(DispatchTime::NOW);
    let _ = DispatchQueue::main().after(when, move || {
        std::thread::spawn(move || {
            let granted = std::process::Command::new(&exe)
                .arg("trusted")
                .status()
                .is_ok_and(|s| s.success());
            DispatchQueue::main().exec_async(move || {
                if granted {
                    restart(&exe);
                } else {
                    poll_for_trust(exe, attempt + 1);
                }
            });
        });
    });
}

/// Replaces this process with a fresh daemon (main thread), reopening Settings if open.
fn restart(exe: &Path) -> ! {
    eprintln!("vimos: Accessibility permission granted, restarting");
    use std::os::unix::process::CommandExt;
    let mut cmd = std::process::Command::new(exe);
    cmd.arg("daemon").env(REEXECED, "1");
    if settings_window_open() {
        cmd.env(OPEN_SETTINGS, "general");
    }
    let err = cmd.exec();
    eprintln!("vimos: restart failed: {err}");
    std::process::exit(1);
}

pub fn run() -> Result<(), String> {
    let mtm = MainThreadMarker::new().ok_or("vimos daemon must run on the main thread")?;
    if std::env::var_os(OPEN_SETTINGS).is_some() {
        REOPEN_SETTINGS.with(|r| r.set(true));
        // SAFETY: no other threads exist yet (the socket listener starts below).
        unsafe { std::env::remove_var(OPEN_SETTINGS) };
    }
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);

    let config = load_config();
    match ipc::listen(|command| DispatchQueue::main().exec_async(move || on_command(command))) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => {
            // Exit cleanly so launchd (KeepAlive on failure only) doesn't keep retrying.
            eprintln!("vimos: another daemon is already running; exiting");
            std::process::exit(0);
        }
        Err(e) => {
            return Err(format!(
                "can't listen on {}: {e}",
                ipc::socket_path().display()
            ));
        }
    }

    // Only once the socket is ours, so a duplicate daemon can't touch the status file.
    register_hotkeys(&config.hotkeys);

    if vimos_macos::ax::is_trusted() {
        start_controller(mtm, config)?;
    } else if std::env::var_os(REEXECED).is_some() {
        // Already restarted once for a grant and this process still disagrees: don't
        // loop. Stay up without a controller until vimos is restarted.
        eprintln!(
            "vimos: still no Accessibility permission after restarting; restart vimos once it is granted"
        );
    } else {
        // Asks macOS to show its prompt; the answer is cached, so poll from a child.
        vimos_macos::ax::prompt_for_trust();
        eprintln!(
            "vimos: waiting for Accessibility permission (System Settings → Privacy & Security → Accessibility → Vimos)"
        );
        match std::env::current_exe() {
            Ok(exe) => poll_for_trust(exe, 0),
            Err(e) => eprintln!("vimos: can't find own executable to restart after a grant: {e}"),
        }
    }

    let center = NSWorkspace::sharedWorkspace().notificationCenter();
    let main_queue = NSOperationQueue::mainQueue();
    let on_activate = RcBlock::new(|n: NonNull<NSNotification>| {
        let pid = pid_of(unsafe { n.as_ref() });
        with_controller(move |c| {
            if pid != Some(c.platform().current_pid()) {
                c.on_event(CaptureEvent::FocusChanged);
            }
        });
    });
    let on_launch = RcBlock::new(|n: NonNull<NSNotification>| {
        let Some(pid) = pid_of(unsafe { n.as_ref() }) else {
            return;
        };
        let when = DispatchTime::try_from(Duration::from_secs(1)).unwrap_or(DispatchTime::NOW);
        // Priming can block for up to a second; never do it while keys are being captured.
        let _ = DispatchQueue::main().after(when, move || {
            with_controller(move |c| {
                if !c.is_active() {
                    c.platform().prime(pid);
                }
            })
        });
    });
    let tokens = unsafe {
        [
            center.addObserverForName_object_queue_usingBlock(
                Some(NSWorkspaceDidActivateApplicationNotification),
                None,
                Some(&main_queue),
                &on_activate,
            ),
            center.addObserverForName_object_queue_usingBlock(
                Some(NSWorkspaceDidLaunchApplicationNotification),
                None,
                Some(&main_queue),
                &on_launch,
            ),
        ]
    };

    eprintln!(
        "vimos: daemon running, listening on {}",
        ipc::socket_path().display()
    );
    app.run();
    drop(tokens);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn polls_every_2s_for_a_minute_then_every_15s() {
        assert_eq!(poll_interval(0), Duration::from_secs(2));
        assert_eq!(poll_interval(29), Duration::from_secs(2));
        assert_eq!(poll_interval(30), Duration::from_secs(15));
        assert_eq!(poll_interval(500), Duration::from_secs(15));
    }

    #[test]
    fn before_trust_only_reload_runs() {
        assert_eq!(before_trust(Command::Reload), BeforeTrust::Reload);
        for c in [
            Command::Hint,
            Command::Scroll,
            Command::Grid,
            Command::Visual,
        ] {
            assert_eq!(before_trust(c), BeforeTrust::NeedsPermission);
        }
    }

    #[test]
    fn permission_from_bool() {
        assert_eq!(Permission::from(true), Permission::Granted);
        assert_eq!(Permission::from(false), Permission::Missing);
    }
}
