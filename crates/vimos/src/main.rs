use std::time::{Duration, Instant};
use vimos::{config_path::config_path, daemon, ipc};
use vimos_core::Config;
use vimos_platform::Platform;

const USAGE: &str = "usage: vimos daemon | hint | scroll | grid | visual | reload | settings | doctor | dump [delay-seconds | --pid PID]";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match args.first().map(String::as_str) {
        Some("daemon") => match daemon::run() {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("vimos: {e}");
                1
            }
        },
        Some(cmd @ ("hint" | "scroll" | "grid" | "visual" | "reload" | "settings")) => {
            match ipc::send(cmd) {
                Ok(()) => 0,
                Err(_) => {
                    eprintln!(
                        "vimos isn't answering: run `vimos doctor`, or see ~/Library/Logs/vimos.log"
                    );
                    1
                }
            }
        }
        Some("doctor") => doctor(),
        // Internal: exit 0 when this process has Accessibility permission (used by the daemon).
        Some("trusted") => i32::from(!vimos_macos::ax::is_trusted()),
        Some("dump") => dump(&args[1..]),
        _ => {
            eprintln!("{USAGE}");
            2
        }
    };
    std::process::exit(code);
}

fn doctor() -> i32 {
    // This checks the terminal running `vimos doctor`, not the daemon; a daemon without
    // permission still answers on its socket and logs that it's waiting for it.
    let trusted = vimos_macos::ax::is_trusted();
    println!(
        "accessibility permission (this terminal): {}",
        if trusted { "granted" } else { "missing" }
    );
    // Visual mode reads the screen; the daemon asks for this the first time it's used.
    let recording = vimos_macos::ocr::screen_recording_allowed();
    println!(
        "screen recording permission (this terminal, for visual mode): {}",
        if recording { "granted" } else { "missing" }
    );
    let sock = ipc::socket_path();
    let running = std::os::unix::net::UnixStream::connect(&sock).is_ok();
    println!(
        "daemon: {} ({})",
        if running {
            "running"
        } else {
            "not running — see ~/Library/Logs/vimos.log"
        },
        sock.display()
    );
    let path = config_path();
    let (_, warnings) = Config::load(&path);
    println!(
        "config: {}{}",
        path.display(),
        if path.exists() {
            ""
        } else {
            " (not created, using defaults)"
        }
    );
    // Hotkeys the running daemon couldn't register (a stale file from a dead daemon is ignored).
    let status = if running {
        std::fs::read_to_string(ipc::status_path()).unwrap_or_default()
    } else {
        String::new()
    };
    let refused: Vec<&str> = status.lines().filter(|l| !l.trim().is_empty()).collect();
    for w in warnings
        .iter()
        .map(String::as_str)
        .chain(refused.iter().copied())
    {
        println!("  warning: {w}");
    }
    i32::from(!(running && warnings.is_empty() && refused.is_empty()))
}

/// Debug: scan the frontmost app's window after a delay (or a given pid's window) and
/// print what vimos sees.
fn dump(args: &[String]) -> i32 {
    let pid: Option<i32> = match args {
        [flag, pid] if flag == "--pid" => pid.parse().ok(),
        [delay] => {
            std::thread::sleep(Duration::from_secs(delay.parse().unwrap_or(0)));
            None
        }
        _ => None,
    };
    let Some(mtm) = objc2::MainThreadMarker::new() else {
        return 1;
    };
    let platform = match vimos_macos::platform::MacPlatform::new(mtm, 13.0) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("vimos: {e}");
            return 1;
        }
    };
    let target = || match pid {
        Some(p) => platform.window_of_pid(p),
        None => platform.focused_window(),
    };
    if std::env::var_os("VIMOS_SEARCH").is_some()
        && let Ok(w) = target()
    {
        let areas = platform.scroll_areas(&w).unwrap_or_default();
        for a in &areas {
            let t = Instant::now();
            let items = platform.search_items(a).unwrap_or_default();
            println!(
                "area {:?}: {} search items in {} ms",
                a.frame,
                items.len(),
                t.elapsed().as_millis()
            );
        }
        return 0;
    }
    if std::env::var_os("VIMOS_TREE").is_some() && target().is_ok() {
        for line in platform.tree(2000) {
            println!("{line}");
        }
        return 0;
    }
    if std::env::var_os("VIMOS_PROFILE").is_some() && target().is_ok() {
        println!("profile: {}", platform.profile());
    }
    let start = Instant::now();
    let result = target().and_then(|w| {
        let els = platform.actionable_elements(&w)?;
        let areas = platform.scroll_areas(&w)?;
        Ok((w, els, areas))
    });
    match result {
        Ok((w, els, areas)) => {
            println!(
                "{} window {:?}: {} actionable, {} scroll areas, {} ms",
                w.app_id,
                w.frame,
                els.len(),
                areas.len(),
                start.elapsed().as_millis()
            );
            for e in els.iter().take(60) {
                println!("  {}", vimos_macos::platform::describe(e));
            }
            for a in &areas {
                println!("  scroll area {:?}", a.frame);
            }
            0
        }
        Err(e) => {
            eprintln!("vimos: {e}");
            1
        }
    }
}
