//! `vimos daemon`: an accessory NSApplication on the main thread. Socket commands, key
//! capture and workspace notifications all hop onto the main queue to reach the controller.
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
use std::cell::RefCell;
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
                    DispatchQueue::main()
                        .exec_async(move || with_controller(move |c| handle(c, command)));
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

/// Without Accessibility permission nothing works. Ask once, then wait for it instead of
/// exiting, so launchd's KeepAlive doesn't restart the daemon in a loop.
///
/// macOS caches the answer inside a running process, so a grant made while we wait is
/// never seen here. Instead a fresh `vimos trusted` child is asked every 2 s; once it says
/// yes, this process replaces itself with a fresh copy of the daemon.
fn wait_for_accessibility() {
    const REEXECED: &str = "VIMOS_REEXECED";
    if std::env::var_os(REEXECED).is_some() {
        // Already restarted once for a grant. If the fresh process still disagrees, don't
        // loop: carry on and let startup fail (launchd throttles the retry).
        return;
    }
    if vimos_macos::ax::prompt_for_trust() {
        return;
    }
    eprintln!(
        "vimos: waiting for Accessibility permission (System Settings → Privacy & Security → Accessibility → Vimos)"
    );
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let mut waited = 0u32;
    loop {
        std::thread::sleep(Duration::from_secs(if waited < 30 { 2 } else { 15 }));
        waited += 1;
        let granted = std::process::Command::new(&exe)
            .arg("trusted")
            .status()
            .is_ok_and(|s| s.success());
        if granted {
            eprintln!("vimos: Accessibility permission granted, restarting");
            use std::os::unix::process::CommandExt;
            let err = std::process::Command::new(&exe)
                .arg("daemon")
                .env(REEXECED, "1")
                .exec();
            eprintln!("vimos: restart failed: {err}");
            std::process::exit(1);
        }
    }
}

pub fn run() -> Result<(), String> {
    let mtm = MainThreadMarker::new().ok_or("vimos daemon must run on the main thread")?;
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);

    wait_for_accessibility();
    let config = load_config();
    let platform = MacPlatform::new(mtm, config.hint.font_size).map_err(|e| {
        format!("{e}. Grant Accessibility to the app running vimos (System Settings → Privacy & Security → Accessibility).")
    })?;
    platform.prime_running();

    let sink = Arc::new(|e: CaptureEvent| {
        DispatchQueue::main().exec_async(move || with_controller(move |c| c.on_event(e)))
    });
    let hotkeys = config.hotkeys.clone();
    CONTROLLER.with(|cell| *cell.borrow_mut() = Some(Controller::new(platform, config, sink)));

    match ipc::listen(|command| {
        DispatchQueue::main().exec_async(move || with_controller(move |c| handle(c, command)))
    }) {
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
    register_hotkeys(&hotkeys);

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
