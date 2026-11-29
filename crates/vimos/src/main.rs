use std::time::{Duration, Instant};
use vimos::{config_path::config_path, daemon, ipc};
use vimos_core::Config;
use vimos_platform::Platform;

const USAGE: &str = "usage: vimos daemon | hint | scroll | reload | doctor | dump [delay-seconds]";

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
        Some(cmd @ ("hint" | "scroll" | "reload")) => match ipc::send(cmd) {
            Ok(()) => 0,
            Err(_) => {
                eprintln!("vimos daemon isn't running (start it with `vimos daemon`)");
                1
            }
        },
        Some("doctor") => doctor(),
        Some("dump") => dump(args.get(1).and_then(|s| s.parse().ok()).unwrap_or(0)),
        _ => {
            eprintln!("{USAGE}");
            2
        }
    };
    std::process::exit(code);
}

fn doctor() -> i32 {
    let trusted = vimos_macos::ax::is_trusted();
    println!("accessibility permission: {}", if trusted { "granted" } else { "MISSING (System Settings → Privacy & Security → Accessibility)" });
    let sock = ipc::socket_path();
    let running = std::os::unix::net::UnixStream::connect(&sock).is_ok();
    println!("daemon: {} ({})", if running { "running" } else { "not running" }, sock.display());
    let path = config_path();
    let (_, warnings) = Config::load(&path);
    println!("config: {}{}", path.display(), if path.exists() { "" } else { " (not created, using defaults)" });
    for w in &warnings {
        println!("  warning: {w}");
    }
    i32::from(!(trusted && running && warnings.is_empty()))
}

/// Debug: scan the frontmost app's window after `delay` seconds and print what vimos sees.
fn dump(delay: u64) -> i32 {
    std::thread::sleep(Duration::from_secs(delay));
    let Some(mtm) = objc2::MainThreadMarker::new() else { return 1 };
    let platform = match vimos_macos::platform::MacPlatform::new(mtm, 13.0) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("vimos: {e}");
            return 1;
        }
    };
    let start = Instant::now();
    let result = platform.focused_window().and_then(|w| {
        let els = platform.actionable_elements(&w)?;
        let areas = platform.scroll_areas(&w)?;
        Ok((w, els, areas))
    });
    match result {
        Ok((w, els, areas)) => {
            println!("{} window {:?}: {} actionable, {} scroll areas, {} ms", w.app_id, w.frame, els.len(), areas.len(), start.elapsed().as_millis());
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
