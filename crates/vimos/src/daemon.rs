//! `vimos daemon`: an accessory NSApplication on the main thread. Socket commands, key
//! capture and workspace notifications all hop onto the main queue to reach the controller.
//! The run loop, socket and hotkeys start at once; the controller only once Accessibility
//! is granted.
use crate::config_path::{config_path, write_config};
use crate::controller::{Command, Controller};
use crate::ipc;
use block2::RcBlock;
use dispatch2::{DispatchQueue, DispatchTime};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate, NSRunningApplication,
    NSWorkspace, NSWorkspaceApplicationKey, NSWorkspaceDidActivateApplicationNotification,
    NSWorkspaceDidLaunchApplicationNotification,
};
use objc2_foundation::{NSNotification, NSObject, NSObjectProtocol, NSOperationQueue};
use std::cell::{Cell, RefCell};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;
use vimos_core::{Config, ConfigDoc, Edit, HINT_IDLE_TIMEOUT, Hotkey, Hotkeys, PageId};
use vimos_macos::hotkeys::{HotkeyRegistry, hotkey_list, status_lines};
use vimos_macos::platform::MacPlatform;
use vimos_macos::settings::{SettingsHost, SettingsWindow};
use vimos_macos::status_item::StatusItem;
use vimos_platform::CaptureEvent;

thread_local! {
    static CONTROLLER: RefCell<Option<Controller<MacPlatform>>> = const { RefCell::new(None) };
    static HOTKEYS: RefCell<Option<HotkeyRegistry>> = const { RefCell::new(None) };
    static STATUS_ITEM: RefCell<Option<StatusItem>> = const { RefCell::new(None) };
    /// Created the first time it's opened, then kept.
    static SETTINGS: RefCell<Option<SettingsWindow>> = const { RefCell::new(None) };
    /// What the system said to each hotkey the last time they were registered.
    static HOTKEY_STATUS: RefCell<Vec<(u32, bool)>> = const { RefCell::new(Vec::new()) };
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

/// Opens the Settings window on `page` (main thread): from the menu bar, `vimos settings`,
/// first launch, and commands that need a permission vimos doesn't have yet. False when it
/// couldn't be opened.
fn open_settings(page: PageId) -> bool {
    let Some(mtm) = MainThreadMarker::new() else {
        return false;
    };
    SETTINGS.with(|cell| {
        let Ok(mut settings) = cell.try_borrow_mut() else {
            // Asked again while it's opening: it's already on its way.
            return false;
        };
        settings
            .get_or_insert_with(|| SettingsWindow::new(mtm, Rc::new(DaemonHost), config_path()))
            .open(page);
        true
    })
}

/// The page Settings last showed: where the menu bar item and `vimos settings` reopen it.
fn last_settings_page() -> PageId {
    SETTINGS.with(|cell| {
        cell.try_borrow()
            .ok()
            .and_then(|s| s.as_ref().map(SettingsWindow::page))
            .unwrap_or_default()
    })
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements; `AppDelegate` doesn't implement
    // Drop.
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[name = "VimosAppDelegate"]
    struct AppDelegate;

    // SAFETY: `NSObjectProtocol` has no safety requirements.
    unsafe impl NSObjectProtocol for AppDelegate {}

    // SAFETY: the method below matches its declaration in `NSApplicationDelegate`.
    unsafe impl NSApplicationDelegate for AppDelegate {
        /// Opening Vimos.app while the daemon runs: macOS hands the open to this running
        /// copy instead of starting another, so show Settings, as a fresh open would.
        #[unsafe(method(applicationShouldHandleReopen:hasVisibleWindows:))]
        fn should_handle_reopen(&self, _sender: &NSApplication, _visible: bool) -> bool {
            open_settings(last_settings_page());
            false
        }
    }
);

impl AppDelegate {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(());
        unsafe { msg_send![super(this), init] }
    }
}

/// The Settings window's way into the daemon (main thread only).
struct DaemonHost;

impl SettingsHost for DaemonHost {
    fn config_text(&self) -> Result<String, String> {
        read_config_text(&config_path())
    }

    fn apply(&self, edit: Edit) -> Result<(), String> {
        let text = edit.apply_to(&read_config_text(&config_path())?)?;
        save_config(&text)
    }

    fn permissions(&self) -> (bool, bool) {
        let (accessibility, screen_recording) = permissions();
        (
            accessibility == Permission::Granted,
            screen_recording == Permission::Granted,
        )
    }

    fn suspend_hotkeys(&self) {
        HOTKEYS.with(|cell| {
            if let Some(reg) = cell.borrow_mut().as_mut() {
                reg.suspend();
            }
        });
    }

    fn resume_hotkeys(&self) -> Vec<(u32, bool)> {
        let (results, keys) = HOTKEYS.with(|cell| {
            cell.borrow_mut()
                .as_mut()
                .map(|reg| (reg.resume(), reg.keys().to_vec()))
                .unwrap_or_default()
        });
        record_hotkey_status(&results, &keys);
        results
    }

    fn hotkey_status(&self) -> Vec<(u32, bool)> {
        HOTKEY_STATUS.with(|s| s.borrow().clone())
    }
}

/// The text of `config.toml`: empty when there is none, an error when it can't be read.
fn read_config_text(path: &Path) -> Result<String, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(format!(
            "can't read {}: {e}",
            path.file_name().unwrap_or(path.as_os_str()).display()
        )),
    }
}

/// Whether `new` may replace a config file holding `current`: both must parse, so a file
/// that wouldn't parse is never written and a broken one is never overwritten.
fn may_replace(current: &str, new: &str) -> Result<(), String> {
    ConfigDoc::parse(current).map_err(|e| format!("config.toml has an error: {e}"))?;
    ConfigDoc::parse(new).map_err(|e| format!("not saved, the new config has an error: {e}"))?;
    Ok(())
}

/// Writes `text` as `config.toml` and applies it everywhere, as if reloaded.
fn save_config(text: &str) -> Result<(), String> {
    let path = config_path();
    may_replace(&read_config_text(&path)?, text)?;
    write_config(text).map_err(|e| format!("can't write {}: {e}", path.display()))?;
    let (config, warnings) = Config::parse(text);
    for w in warnings {
        eprintln!("vimos: {}: {w}", path.display());
    }
    register_hotkeys(&config.hotkeys);
    show_menu_bar_icon(config.general.menu_bar_icon);
    with_controller(move |c| {
        c.platform_mut().set_font_size(config.hint.font_size);
        c.set_config(config);
    });
    Ok(())
}

/// Shows or hides the menu bar icon (main thread), following `general.menu_bar_icon`.
fn show_menu_bar_icon(visible: bool) {
    STATUS_ITEM.with(|cell| {
        if let Some(item) = cell.borrow().as_ref() {
            item.set_visible(visible);
        }
    });
}

/// Marks that the first-launch Settings window has been shown.
fn onboarded_marker(home: &Path) -> PathBuf {
    home.join("Library/Application Support/vimos/onboarded")
}

fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp"))
}

/// True when the onboarding marker is missing: Settings hasn't been shown yet.
fn first_launch() -> bool {
    !onboarded_marker(&home_dir()).exists()
}

fn mark_onboarded(marker: &Path) -> std::io::Result<()> {
    if let Some(dir) = marker.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(marker, b"")
}

fn handle(c: &mut Controller<MacPlatform>, command: Command) {
    if command == Command::Reload {
        let config = load_config();
        register_hotkeys(&config.hotkeys);
        show_menu_bar_icon(config.general.menu_bar_icon);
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
        5 => Some(Command::Points { move_only: false }),
        _ => None,
    }
}

/// (Re)registers the global hotkeys (main thread) and records how that went. While a
/// Settings field is recording they're only remembered, and recorded once it ends.
fn register_hotkeys(hotkeys: &Hotkeys) {
    let keys = hotkey_list(hotkeys);
    let (results, suspended) = HOTKEYS.with(|cell| {
        let mut reg = cell.borrow_mut();
        let reg = reg.get_or_insert_with(|| {
            HotkeyRegistry::new(Box::new(|id| {
                if let Some(command) = hotkey_command(id) {
                    DispatchQueue::main().exec_async(move || on_command(command));
                }
            }))
        });
        (reg.register(&keys), reg.is_suspended())
    });
    if !suspended {
        record_hotkey_status(&results, &keys);
    }
}

/// Keeps what the system said to each hotkey, for Settings, and rewrites the status file
/// for `vimos doctor`: one line per refused hotkey, removed when there are none.
fn record_hotkey_status(results: &[(u32, bool)], keys: &[(u32, Hotkey)]) {
    HOTKEY_STATUS.with(|s| *s.borrow_mut() = results.to_vec());
    let lines = status_lines(results, keys);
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

/// How many times this daemon has re-exec'd itself for a grant, so a fresh process that
/// still isn't trusted doesn't restart itself in a loop.
const REEXECED: &str = "VIMOS_REEXECED";
/// Re-execs allowed before falling back to building the controller in-process.
const MAX_RESTARTS: u32 = 3;
/// Set on the re-exec after a grant when the Settings window was open, to reopen it.
const OPEN_SETTINGS: &str = "VIMOS_OPEN_SETTINGS";

thread_local! {
    static REOPEN_SETTINGS: Cell<bool> = const { Cell::new(false) };
}

/// True once if this process was started by a re-exec that wants Settings reopened.
pub fn take_reopen_request() -> bool {
    REOPEN_SETTINGS.with(|r| r.replace(false))
}

/// Whether the Settings window is open.
fn settings_window_open() -> bool {
    // Borrowed means it's being opened right now.
    SETTINGS.with(|cell| {
        cell.try_borrow()
            .map_or(true, |s| s.as_ref().is_some_and(SettingsWindow::is_open))
    })
}

/// How often the trust poll wakes to see whether a check is due.
const POLL_TICK: Duration = Duration::from_secs(2);

/// Delay before trust poll number `attempt` (0-based): every 2 s while the Settings window
/// is open (the user is likely granting it right now) and for the first minute, then every
/// 15 s; 15 s too once re-exec'ing is off the table (`in_process`), unless Settings is open.
fn poll_interval(attempt: u32, in_process: bool, settings_open: bool) -> Duration {
    let fast = settings_open || (attempt < 30 && !in_process);
    if fast {
        POLL_TICK
    } else {
        Duration::from_secs(15)
    }
}

/// The restart count from `VIMOS_REEXECED`: 0 when unset; a value that isn't a number
/// counts as the cap, so a mangled variable can't cause a restart loop.
fn parse_restarts(value: Option<&OsStr>) -> u32 {
    match value {
        None => 0,
        Some(v) => v
            .to_str()
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(MAX_RESTARTS),
    }
}

/// What to do once Accessibility looks granted.
#[derive(Debug, PartialEq, Eq)]
enum OnTrusted {
    /// Re-exec, so the fresh process sees the grant macOS cached as "no" here.
    Restart,
    /// Re-exec'd too often (or can't): try building the controller in this process.
    StartInProcess,
}

fn on_trusted(restarts: u32, can_exec: bool) -> OnTrusted {
    if can_exec && restarts < MAX_RESTARTS {
        OnTrusted::Restart
    } else {
        OnTrusted::StartInProcess
    }
}

/// What a command does before the controller exists (no Accessibility permission yet).
#[derive(Debug, PartialEq, Eq)]
enum BeforeTrust {
    /// Reload config and hotkeys; there is no controller to hand the config to.
    Reload,
    /// Doesn't need the controller.
    OpenSettings,
    /// Needs the controller: tell the user permission is missing, and show Settings.
    NeedsPermission,
}

fn before_trust(command: Command) -> BeforeTrust {
    match command {
        Command::Reload => BeforeTrust::Reload,
        Command::Settings => BeforeTrust::OpenSettings,
        Command::Hint
        | Command::Points { .. }
        | Command::Scroll
        | Command::Grid
        | Command::Visual => BeforeTrust::NeedsPermission,
    }
}

/// A socket or hotkey command arriving before Accessibility is granted (main thread).
fn on_command_before_trust(command: Command) {
    match before_trust(command) {
        BeforeTrust::Reload => {
            let config = load_config();
            register_hotkeys(&config.hotkeys);
            show_menu_bar_icon(config.general.menu_bar_icon);
            eprintln!("vimos: config reloaded");
        }
        BeforeTrust::OpenSettings => {
            open_settings(last_settings_page());
        }
        BeforeTrust::NeedsPermission => {
            eprintln!("vimos: needs Accessibility permission");
            open_settings(PageId::General);
        }
    }
}

/// Routes a socket or hotkey command (main thread) to the controller, or, before it
/// exists, to `on_command_before_trust`. Settings never needs the controller.
fn on_command(command: Command) {
    if command == Command::Settings {
        open_settings(last_settings_page());
        return;
    }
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

/// Where the trust poll stands.
struct Poll {
    /// This executable, to ask a fresh `vimos trusted` child and to re-exec; `None` when it
    /// can't be found, in which case every poll tries the controller in-process.
    exe: Option<PathBuf>,
    restarts: u32,
    attempt: u32,
    /// An in-process attempt already failed and said so: don't repeat it every poll.
    logged_failure: bool,
    /// Time since the last check, in `POLL_TICK`s: the poll wakes every tick so opening
    /// Settings speeds it up at once, not after a 15 s wait.
    waited: Duration,
}

/// Without Accessibility permission the controller can't be built. Since macOS caches the
/// answer inside a running process, a grant is usually not seen here: instead a fresh
/// `vimos trusted` child is asked on a timer (off the main thread), and once it says yes
/// this process replaces itself with a fresh copy of the daemon. After `MAX_RESTARTS`
/// re-execs it builds the controller in-process instead, polling until that works.
fn poll_for_trust(mut poll: Poll) {
    let when = DispatchTime::try_from(POLL_TICK).unwrap_or(DispatchTime::NOW);
    let _ = DispatchQueue::main().after(when, move || {
        poll.waited += POLL_TICK;
        let in_process = on_trusted(poll.restarts, poll.exe.is_some()) == OnTrusted::StartInProcess;
        if poll.waited < poll_interval(poll.attempt, in_process, settings_window_open()) {
            return poll_for_trust(poll);
        }
        poll.waited = Duration::ZERO;
        std::thread::spawn(move || {
            let granted = poll.exe.as_ref().is_none_or(|exe| {
                std::process::Command::new(exe)
                    .arg("trusted")
                    .status()
                    .is_ok_and(|s| s.success())
            });
            DispatchQueue::main().exec_async(move || on_poll(poll, granted));
        });
    });
}

/// A poll's answer, back on the main thread.
fn on_poll(mut poll: Poll, granted: bool) {
    poll.attempt += 1;
    if !granted {
        return poll_for_trust(poll);
    }
    match (on_trusted(poll.restarts, poll.exe.is_some()), &poll.exe) {
        (OnTrusted::Restart, Some(exe)) => restart(exe, poll.restarts + 1),
        _ => {
            let Some(mtm) = MainThreadMarker::new() else {
                return;
            };
            match start_controller(mtm, load_config()) {
                Ok(()) => eprintln!("vimos: Accessibility permission granted"),
                Err(e) => {
                    if !poll.logged_failure {
                        eprintln!("vimos: {e}");
                        poll.logged_failure = true;
                    }
                    poll_for_trust(poll);
                }
            }
        }
    }
}

/// Replaces this process with a fresh daemon (main thread), reopening Settings if open.
fn restart(exe: &Path, restarts: u32) -> ! {
    eprintln!("vimos: Accessibility permission granted, restarting");
    use std::os::unix::process::CommandExt;
    let mut cmd = std::process::Command::new(exe);
    cmd.arg("daemon").env(REEXECED, restarts.to_string());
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
    // The application holds its delegate weakly; this one lives as long as `run`.
    let delegate = AppDelegate::new(mtm);
    app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));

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

    let status_item = StatusItem::new(
        mtm,
        Box::new(|| {
            open_settings(last_settings_page());
        }),
        // Exit 0: the LaunchAgent only restarts a daemon that failed.
        Box::new(|| std::process::exit(0)),
    );
    status_item.set_visible(config.general.menu_bar_icon);
    STATUS_ITEM.with(|cell| *cell.borrow_mut() = Some(status_item));

    // Once the run loop is going, so the app can activate itself in front.
    let reopen = take_reopen_request();
    DispatchQueue::main().exec_async(move || {
        if reopen {
            // Re-exec'd after a grant while Settings was open: bring it back.
            open_settings(PageId::General);
        }
        // Only marked once the window really opened, so a failed first launch tries again.
        if first_launch() && open_settings(PageId::General) {
            let marker = onboarded_marker(&home_dir());
            if let Err(e) = mark_onboarded(&marker) {
                eprintln!("vimos: can't create {}: {e}", marker.display());
            }
        }
    });

    if vimos_macos::ax::is_trusted() {
        start_controller(mtm, config)?;
    } else {
        let restarts = parse_restarts(std::env::var_os(REEXECED).as_deref());
        if restarts == 0 {
            // Asks macOS to show its prompt; the answer is cached, so poll from a child.
            vimos_macos::ax::prompt_for_trust();
        }
        eprintln!(
            "vimos: waiting for Accessibility permission (System Settings → Privacy & Security → Accessibility → Vimos)"
        );
        let exe = std::env::current_exe()
            .inspect_err(|e| eprintln!("vimos: can't find own executable to restart: {e}"))
            .ok();
        poll_for_trust(Poll {
            exe,
            restarts,
            attempt: 0,
            logged_failure: false,
            waited: Duration::ZERO,
        });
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
    drop(delegate);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn polls_every_2s_for_a_minute_then_every_15s() {
        assert_eq!(poll_interval(0, false, false), Duration::from_secs(2));
        assert_eq!(poll_interval(29, false, false), Duration::from_secs(2));
        assert_eq!(poll_interval(30, false, false), Duration::from_secs(15));
        assert_eq!(poll_interval(500, false, false), Duration::from_secs(15));
    }

    #[test]
    fn in_process_polls_every_15s() {
        assert_eq!(poll_interval(0, true, false), Duration::from_secs(15));
        assert_eq!(poll_interval(30, true, false), Duration::from_secs(15));
    }

    #[test]
    fn polls_every_2s_while_settings_is_open() {
        assert_eq!(poll_interval(500, false, true), Duration::from_secs(2));
        assert_eq!(poll_interval(0, true, true), Duration::from_secs(2));
        assert_eq!(poll_interval(30, true, true), POLL_TICK);
    }

    #[test]
    fn restart_count_parses_missing_numbers_and_garbage() {
        assert_eq!(parse_restarts(None), 0);
        assert_eq!(parse_restarts(Some(OsStr::new("1"))), 1);
        assert_eq!(parse_restarts(Some(OsStr::new("2"))), 2);
        assert_eq!(parse_restarts(Some(OsStr::new("junk"))), MAX_RESTARTS);
        assert_eq!(parse_restarts(Some(OsStr::new(""))), MAX_RESTARTS);
        assert_eq!(parse_restarts(Some(OsStr::new("-1"))), MAX_RESTARTS);
    }

    #[test]
    fn trusted_answer_restarts_below_cap_then_starts_in_process() {
        assert_eq!(on_trusted(0, true), OnTrusted::Restart);
        assert_eq!(on_trusted(MAX_RESTARTS - 1, true), OnTrusted::Restart);
        assert_eq!(on_trusted(MAX_RESTARTS, true), OnTrusted::StartInProcess);
        assert_eq!(
            on_trusted(MAX_RESTARTS + 5, true),
            OnTrusted::StartInProcess
        );
        // Without our own executable there's nothing to re-exec.
        assert_eq!(on_trusted(0, false), OnTrusted::StartInProcess);
    }

    #[test]
    fn every_hotkey_id_runs_its_mode() {
        let names = vimos_core::Hotkeys::NAMES;
        let commands: Vec<_> = (1..=names.len() as u32).map(hotkey_command).collect();
        assert_eq!(
            commands,
            [
                Some(Command::Hint),
                Some(Command::Scroll),
                Some(Command::Grid),
                Some(Command::Visual),
                Some(Command::Points { move_only: false }),
            ]
        );
        assert_eq!(names[4], "points");
        assert_eq!(hotkey_command(names.len() as u32 + 1), None);
    }

    #[test]
    fn before_trust_only_reload_and_settings_run() {
        assert_eq!(before_trust(Command::Reload), BeforeTrust::Reload);
        assert_eq!(before_trust(Command::Settings), BeforeTrust::OpenSettings);
        for c in [
            Command::Hint,
            Command::Points { move_only: false },
            Command::Scroll,
            Command::Grid,
            Command::Visual,
        ] {
            assert_eq!(before_trust(c), BeforeTrust::NeedsPermission);
        }
    }

    #[test]
    fn onboarded_marker_lives_in_application_support() {
        assert_eq!(
            onboarded_marker(Path::new("/Users/me")),
            PathBuf::from("/Users/me/Library/Application Support/vimos/onboarded")
        );
    }

    #[test]
    fn mark_onboarded_creates_dirs_and_marker() {
        let home = std::env::temp_dir().join(format!("vimos-test-home-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let marker = onboarded_marker(&home);
        assert!(!marker.exists());
        mark_onboarded(&marker).unwrap();
        assert!(marker.is_file());
        // Again is fine.
        mark_onboarded(&marker).unwrap();
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn saves_only_a_parsable_config_over_a_parsable_one() {
        assert_eq!(
            may_replace("", "[general]\nmenu_bar_icon = false\n"),
            Ok(())
        );
        let broken_new = may_replace("", "[general\n").unwrap_err();
        assert!(broken_new.starts_with("not saved"), "{broken_new}");
        let broken_old = may_replace("[hint\n", "").unwrap_err();
        assert!(
            broken_old.starts_with("config.toml has an error"),
            "{broken_old}"
        );
    }

    #[test]
    fn missing_config_reads_as_empty() {
        let path =
            std::env::temp_dir().join(format!("vimos-no-config-{}.toml", std::process::id()));
        assert_eq!(read_config_text(&path), Ok(String::new()));
        // A directory can't be read as text: that's an error, not an empty config.
        assert!(read_config_text(&std::env::temp_dir()).is_err());
    }

    #[test]
    fn permission_from_bool() {
        assert_eq!(Permission::from(true), Permission::Granted);
        assert_eq!(Permission::from(false), Permission::Missing);
    }
}
