//! Resolve a usable Linux session bus before the single-instance plugin starts.
//!
//! Some desktops export `DBUS_SESSION_BUS_ADDRESS=autolaunch:`. The
//! single-instance plugin only accepts a Unix socket address and panics on that
//! transport, so a second `kiri --capture` / `--ocr` launch crashes instead of
//! forwarding to the running app.

use std::path::{Path, PathBuf};

/// Rewrite `DBUS_SESSION_BUS_ADDRESS` when it is missing, unusable, or the
/// `autolaunch:` transport that `zbus` rejects.
pub fn normalize_session_bus() {
    let current = std::env::var("DBUS_SESSION_BUS_ADDRESS").ok();
    if current.as_deref().is_some_and(unix_address_usable) {
        return;
    }
    if let Some(resolved) = resolve_session_bus_address(
        current.as_deref(),
        std::env::var("DISPLAY").ok().as_deref(),
        machine_id().as_deref(),
        home_dir().as_deref(),
        runtime_dir().as_deref(),
        |path| Path::new(path).exists(),
        read_to_string,
        autolaunch_address,
    ) {
        log::info!(
            "[linux-session] using session bus {}",
            redact_bus_address(&resolved)
        );
        set_bus_address(Some(&resolved));
        return;
    }
    if current
        .as_deref()
        .is_some_and(|address| address.starts_with("autolaunch:"))
    {
        // Leaving `autolaunch:` in place makes the single-instance plugin panic
        // during startup. Clearing it lets the process open; a later launch may
        // still start a second instance if no bus can be found.
        log::warn!("[linux-session] cleared unsupported autolaunch D-Bus address");
        set_bus_address(None);
    }
}

fn resolve_session_bus_address(
    current: Option<&str>,
    display: Option<&str>,
    machine_id: Option<&str>,
    home: Option<&Path>,
    runtime_dir: Option<&Path>,
    exists: impl Fn(&str) -> bool,
    read_file: impl Fn(&Path) -> Option<String>,
    autolaunch: impl Fn() -> Option<String>,
) -> Option<String> {
    if current.is_some_and(unix_address_usable_with(&exists)) {
        return current.map(str::to_owned);
    }
    if let (Some(home), Some(machine_id), Some(display)) = (home, machine_id, display) {
        if let Some(number) = display_number(display) {
            let path = home
                .join(".dbus/session-bus")
                .join(format!("{machine_id}-{number}"));
            if let Some(address) = read_file(&path).as_deref().and_then(session_file_address) {
                if unix_address_usable_with(&exists)(&address) {
                    return Some(address);
                }
            }
        }
    }
    if let Some(runtime_dir) = runtime_dir {
        let bus = runtime_dir.join("bus");
        if exists(bus.to_string_lossy().as_ref()) {
            return Some(format!("unix:path={}", bus.display()));
        }
    }
    autolaunch().filter(|address| unix_address_usable_with(&exists)(address))
}

fn unix_address_usable(address: &str) -> bool {
    unix_address_usable_with(&|path| Path::new(path).exists())(address)
}

fn unix_address_usable_with<'a>(exists: &'a impl Fn(&str) -> bool) -> impl Fn(&str) -> bool + 'a {
    move |address| {
        if address.contains(['\0', ';']) {
            return false;
        }
        // Abstract sockets have no entry in the filesystem.
        let abstract_socket = address.strip_prefix("unix:").is_some_and(|fields| {
            fields.split(',').any(|field| {
                field.strip_prefix("abstract=").is_some_and(|name| !name.is_empty())
            })
        });
        abstract_socket || unix_socket_path(address).is_some_and(|path| exists(&path))
    }
}

fn unix_socket_path(address: &str) -> Option<String> {
    for part in address.split(';') {
        let Some(rest) = part.strip_prefix("unix:") else {
            continue;
        };
        for field in rest.split(',') {
            if let Some(path) = field.strip_prefix("path=") {
                if !path.is_empty() {
                    return Some(path.to_owned());
                }
            }
        }
    }
    None
}

fn session_file_address(contents: &str) -> Option<String> {
    for line in contents.lines() {
        let Some(value) = line.strip_prefix("DBUS_SESSION_BUS_ADDRESS=") else {
            continue;
        };
        let value = value.trim().trim_matches('\'').trim_matches('"');
        if !value.is_empty() {
            return Some(value.to_owned());
        }
    }
    None
}

fn display_number(display: &str) -> Option<String> {
    let after_colon = display.rsplit(':').next()?;
    let number = after_colon.split('.').next()?;
    (!number.is_empty() && number.chars().all(|ch| ch.is_ascii_digit())).then(|| number.to_owned())
}

fn machine_id() -> Option<String> {
    read_trimmed("/etc/machine-id").or_else(|| read_trimmed("/var/lib/dbus/machine-id"))
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from)
}

fn runtime_dir() -> Option<PathBuf> {
    std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from)
}

fn read_to_string(path: &Path) -> Option<String> {
    std::fs::read_to_string(path).ok()
}

fn read_trimmed(path: &str) -> Option<String> {
    let value = std::fs::read_to_string(path).ok()?;
    let value = value.trim();
    (!value.is_empty()).then(|| value.to_owned())
}

fn autolaunch_address() -> Option<String> {
    let machine_id = machine_id()?;
    let output = std::process::Command::new("dbus-launch")
        .args([
            "--autolaunch",
            &machine_id,
            "--binary-syntax",
            "--close-stderr",
        ])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    parse_autolaunch_output(&output.stdout)
}

// --binary-syntax writes a C string followed by binary pid_t and long
// values. Only the first field is an address suitable for the environment.
fn parse_autolaunch_output(bytes: &[u8]) -> Option<String> {
    let end = bytes.iter().position(|byte| *byte == 0)?;
    let address = std::str::from_utf8(&bytes[..end]).ok()?.trim();
    (!address.is_empty()).then(|| address.to_owned())
}

fn set_bus_address(address: Option<&str>) {
    // Called once on the main thread before Tauri starts worker threads.
    unsafe {
        match address {
            Some(address) => std::env::set_var("DBUS_SESSION_BUS_ADDRESS", address),
            None => std::env::remove_var("DBUS_SESSION_BUS_ADDRESS"),
        }
    }
}

fn redact_bus_address(address: &str) -> String {
    unix_socket_path(address)
        .map(|path| format!("unix:path={path}"))
        .unwrap_or_else(|| "unix".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::path::PathBuf;

    fn exists_map(paths: &'static [&'static str]) -> impl Fn(&str) -> bool {
        move |path| paths.contains(&path)
    }

    #[test]
    fn binary_autolaunch_output_excludes_pid_and_xid() {
        let address = "unix:path=/tmp/bus,guid=abc";
        let bytes = [address.as_bytes(), b"\0\xff\x01\0\0\x12\0\0\0"].concat();
        assert_eq!(parse_autolaunch_output(&bytes).as_deref(), Some(address));
        assert!(parse_autolaunch_output(b"unix:path=/truncated").is_none());
        assert!(parse_autolaunch_output(b"\0junk").is_none());
        assert!(parse_autolaunch_output(b"unix:path=/\xff\0").is_none());
    }

    #[test]
    fn an_abstract_session_bus_does_not_need_a_file() {
        let usable = unix_address_usable_with(&|_| false);
        assert!(usable("unix:abstract=/tmp/dbus-live,guid=abc"));
        assert!(!usable("unix:abstract="));
        assert!(!usable("unix:abstract=/tmp/dbus-live\0pid"));
    }

    #[test]
    fn keeps_a_live_unix_socket_address() {
        let resolved = resolve_session_bus_address(
            Some("unix:path=/tmp/dbus-live,guid=abc"),
            Some(":1"),
            Some("machine"),
            Some(Path::new("/home/qa")),
            Some(Path::new("/run/user/1000")),
            exists_map(&["/tmp/dbus-live"]),
            |_| None,
            || None,
        );
        assert_eq!(
            resolved.as_deref(),
            Some("unix:path=/tmp/dbus-live,guid=abc")
        );
    }

    #[test]
    fn replaces_autolaunch_with_the_display_session_file() {
        let files = HashMap::from([(
            PathBuf::from("/home/qa/.dbus/session-bus/machine-1"),
            "DBUS_SESSION_BUS_ADDRESS='unix:path=/tmp/dbus-desktop,guid=abc'\n".to_owned(),
        )]);
        let resolved = resolve_session_bus_address(
            Some("autolaunch:"),
            Some(":1.0"),
            Some("machine"),
            Some(Path::new("/home/qa")),
            Some(Path::new("/run/user/1000")),
            exists_map(&["/tmp/dbus-desktop"]),
            |path| files.get(path).cloned(),
            || None,
        );
        assert_eq!(
            resolved.as_deref(),
            Some("unix:path=/tmp/dbus-desktop,guid=abc")
        );
    }

    #[test]
    fn falls_back_to_the_runtime_bus_socket() {
        let resolved = resolve_session_bus_address(
            Some("autolaunch:"),
            None,
            None,
            None,
            Some(Path::new("/run/user/1000")),
            exists_map(&["/run/user/1000/bus"]),
            |_| None,
            || None,
        );
        assert_eq!(resolved.as_deref(), Some("unix:path=/run/user/1000/bus"));
    }

    #[test]
    fn parses_display_numbers_and_session_file_lines() {
        assert_eq!(display_number(":1").as_deref(), Some("1"));
        assert_eq!(display_number(":1.0").as_deref(), Some("1"));
        assert_eq!(display_number("localhost:10.0").as_deref(), Some("10"));
        assert_eq!(
            session_file_address(
                "# comment\nDBUS_SESSION_BUS_ADDRESS='unix:path=/tmp/dbus-x,guid=1'\n"
            )
            .as_deref(),
            Some("unix:path=/tmp/dbus-x,guid=1")
        );
        assert_eq!(
            unix_socket_path("unix:path=/tmp/dbus-x,guid=1").as_deref(),
            Some("/tmp/dbus-x")
        );
    }
}
