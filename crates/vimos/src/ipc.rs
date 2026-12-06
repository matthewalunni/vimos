//! One command per connection over a Unix socket: the CLI writes `hint\n` and exits.
pub use crate::controller::Command;
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};

fn cache_dir() -> PathBuf {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    home.join("Library/Caches/vimos")
}

pub fn socket_path() -> PathBuf {
    cache_dir().join("vimos.sock")
}

/// Problems the running daemon reports to `vimos doctor`, one per line (absent = none).
pub fn status_path() -> PathBuf {
    cache_dir().join("status")
}

pub fn parse_command(line: &str) -> Option<Command> {
    match line.trim() {
        "hint" => Some(Command::Hint),
        "points" => Some(Command::Points { move_only: false }),
        "points --move" => Some(Command::Points { move_only: true }),
        "scroll" => Some(Command::Scroll),
        "reload" => Some(Command::Reload),
        "grid" => Some(Command::Grid),
        "visual" => Some(Command::Visual),
        "settings" => Some(Command::Settings),
        _ => None,
    }
}

pub fn send(command: &str) -> io::Result<()> {
    send_to(&socket_path(), command)
}

pub fn send_to(path: &Path, command: &str) -> io::Result<()> {
    let mut stream = UnixStream::connect(path)?;
    stream.write_all(format!("{command}\n").as_bytes())
}

pub fn listen(on_command: impl Fn(Command) + Send + 'static) -> io::Result<()> {
    listen_at(&socket_path(), on_command)
}

/// Binds `path` (replacing a stale socket file) and handles connections on a background thread.
pub fn listen_at(path: &Path, on_command: impl Fn(Command) + Send + 'static) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    if UnixStream::connect(path).is_ok() {
        return Err(io::Error::new(
            io::ErrorKind::AddrInUse,
            "another vimos daemon is already running",
        ));
    }
    let _ = std::fs::remove_file(path);
    let listener = UnixListener::bind(path)?;
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut line = String::new();
            if BufReader::new(stream).read_line(&mut line).is_ok() {
                match parse_command(&line) {
                    Some(c) => on_command(c),
                    None if line.trim().is_empty() => {}
                    None => eprintln!("vimos: unknown command {:?}", line.trim()),
                }
            }
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    #[test]
    fn parse_accepts_known_commands_with_whitespace() {
        assert_eq!(parse_command("hint\n"), Some(Command::Hint));
        assert_eq!(parse_command("  scroll "), Some(Command::Scroll));
        assert_eq!(parse_command("reload"), Some(Command::Reload));
        assert_eq!(parse_command("grid"), Some(Command::Grid));
        assert_eq!(parse_command("visual"), Some(Command::Visual));
    }

    #[test]
    fn parse_accepts_points_and_its_move_flag() {
        assert_eq!(
            parse_command("points\n"),
            Some(Command::Points { move_only: false })
        );
        assert_eq!(
            parse_command("points --move\n"),
            Some(Command::Points { move_only: true })
        );
        assert_eq!(parse_command("points --fly"), None);
    }

    #[test]
    fn parse_accepts_settings() {
        assert_eq!(parse_command("settings"), Some(Command::Settings));
    }

    #[test]
    fn parse_rejects_unknown() {
        assert_eq!(parse_command("fly"), None);
        assert_eq!(parse_command(""), None);
    }

    #[test]
    fn send_and_listen_round_trip() {
        let path = std::env::temp_dir().join(format!("vimos-test-{}.sock", std::process::id()));
        std::fs::write(&path, b"stale").unwrap();
        let (tx, rx) = mpsc::channel();
        listen_at(&path, move |c| tx.send(c).unwrap()).unwrap();
        send_to(&path, "scroll").unwrap();
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(2)).unwrap(),
            Command::Scroll
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn second_listener_refuses_while_first_is_alive() {
        let path = std::env::temp_dir().join(format!("vimos-test-dup-{}.sock", std::process::id()));
        listen_at(&path, |_| {}).unwrap();
        let err = listen_at(&path, |_| {}).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::AddrInUse);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn send_without_daemon_fails() {
        let path = std::env::temp_dir().join("vimos-test-nobody.sock");
        assert!(send_to(&path, "hint").is_err());
    }
}
