//! Saved keys for the screenshot overlay and image editor.
//!
//! The WebView owns the actions, their defaults and conflict rules. Native code
//! only stores the user's changes, because WebViews do not share reliable
//! localStorage across windows.
use std::{collections::BTreeMap, path::Path};
use tauri::{AppHandle, Manager};

/// Action to key. `None` records that the user cleared the key.
pub type CaptureKeys = BTreeMap<String, Option<String>>;

const MAX_ACTIONS: usize = 64;

fn valid_action(action: &str) -> bool {
    (1..=32).contains(&action.len()) && action.bytes().all(|byte| byte.is_ascii_alphabetic())
}

/// One printable character, Enter or F1-F24, with an optional Shift.
fn valid_key(key: &str) -> bool {
    let key = key.strip_prefix("Shift+").unwrap_or(key);
    if key == "Enter" {
        return true;
    }
    let mut characters = key.chars();
    if let (Some(character), None) = (characters.next(), characters.next()) {
        return character != '+' && !character.is_whitespace() && !character.is_control();
    }
    key.strip_prefix('F')
        .filter(|number| !number.starts_with(['0', '+']))
        .and_then(|number| number.parse::<u8>().ok())
        .is_some_and(|number| (1..=24).contains(&number))
}

fn valid_entry(action: &str, key: Option<&str>) -> bool {
    valid_action(action) && key.is_none_or(valid_key)
}

fn load_from(path: &Path) -> CaptureKeys {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) => {
            if error.kind() != std::io::ErrorKind::NotFound {
                log::warn!("Could not read capture keys: {error}");
            }
            return CaptureKeys::new();
        }
    };
    match serde_json::from_slice::<CaptureKeys>(&bytes) {
        Ok(mut keys) => {
            keys.retain(|action, key| valid_entry(action, key.as_deref()));
            keys
        }
        Err(error) => {
            log::warn!("Could not load capture keys: {error}");
            CaptureKeys::new()
        }
    }
}

fn save_to(path: &Path, keys: &CaptureKeys) -> Result<(), String> {
    if keys.len() > MAX_ACTIONS
        || !keys.iter().all(|(action, key)| valid_entry(action, key.as_deref()))
    {
        return Err("This key is not supported as a shortcut.".into());
    }
    crate::state::save_preference_at(path, keys).map_err(|error| {
        log::warn!("Could not save capture keys: {error}");
        "Could not save the shortcuts.".into()
    })
}

fn path(app: &AppHandle) -> Result<std::path::PathBuf, String> {
    app.path()
        .app_config_dir()
        .map(|dir| dir.join("capture-keys.json"))
        .map_err(|_| "Could not save the shortcuts.".into())
}

pub fn load(app: &AppHandle) -> CaptureKeys {
    path(app).map(|path| load_from(&path)).unwrap_or_default()
}

pub fn save(app: &AppHandle, keys: &CaptureKeys) -> Result<(), String> {
    save_to(&path(app)?, keys)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(entries: &[(&str, Option<&str>)]) -> CaptureKeys {
        entries
            .iter()
            .map(|(action, key)| (action.to_string(), key.map(str::to_string)))
            .collect()
    }

    #[test]
    fn changes_and_cleared_keys_survive_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("capture-keys.json");
        assert!(load_from(&path).is_empty());
        let saved = keys(&[("copyOnly", Some("C")), ("crop", Some("Shift+F12")), ("pen", None)]);
        save_to(&path, &saved).unwrap();
        assert_eq!(load_from(&path), saved);
    }

    #[test]
    fn unsupported_keys_are_rejected_without_replacing_the_saved_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("capture-keys.json");
        let saved = keys(&[("pen", Some("é"))]);
        save_to(&path, &saved).unwrap();
        for key in ["", " ", "+", "\n", "Shift+", "Control+Z", "Escape", "F0", "F01", "F25", "ab"] {
            assert!(save_to(&path, &keys(&[("pen", Some(key))])).is_err(), "{key:?}");
        }
        assert!(save_to(&path, &keys(&[("../pen", Some("P"))])).is_err());
        assert_eq!(load_from(&path), saved);
    }

    #[test]
    fn a_damaged_file_keeps_valid_entries_or_the_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("capture-keys.json");
        std::fs::write(&path, r#"{"pen":"Control+Z","copyOnly":"C"}"#).unwrap();
        assert_eq!(load_from(&path), keys(&[("copyOnly", Some("C"))]));
        std::fs::write(&path, "{").unwrap();
        assert!(load_from(&path).is_empty());
    }
}
