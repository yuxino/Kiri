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

/// Name a key as `captureKeyFromEvent` does: Enter, F1-F24 or one character,
/// with an optional Shift. Letters are uppercase, and Shift is dropped where it
/// already selects the character. Any other name could never match a key press.
fn normalize_key(key: &str) -> Option<String> {
    let (shift, name) = match key.strip_prefix("Shift+") {
        Some(name) => ("Shift+", name),
        None => ("", key),
    };
    let mut characters = name.chars();
    if let (Some(character), None) = (characters.next(), characters.next()) {
        if character == '+' || character.is_whitespace() || character.is_control() {
            return None;
        }
        if character.to_lowercase().eq(character.to_uppercase()) {
            return Some(name.into());
        }
        // Letters such as "ß" have no single uppercase character.
        let mut upper = character.to_uppercase();
        return Some(match (upper.next(), upper.next()) {
            (Some(upper), None) => format!("{shift}{upper}"),
            _ => key.into(),
        });
    }
    let function_key = name
        .strip_prefix('F')
        .filter(|number| !number.starts_with(['0', '+']))
        .and_then(|number| number.parse::<u8>().ok())
        .is_some_and(|number| (1..=24).contains(&number));
    (name == "Enter" || function_key).then(|| key.into())
}

fn valid_entry(action: &str, key: Option<&str>) -> bool {
    valid_action(action) && key.is_none_or(|key| normalize_key(key).as_deref() == Some(key))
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
        // The file can be edited by hand, so accept "c" for "C" here.
        Ok(keys) => keys
            .into_iter()
            .filter(|(action, _)| valid_action(action))
            .filter_map(|(action, key)| match key {
                Some(key) => normalize_key(&key).map(|key| (action, Some(key))),
                None => Some((action, None)),
            })
            .collect(),
        Err(error) => {
            log::warn!("Could not load capture keys: {error}");
            CaptureKeys::new()
        }
    }
}

fn save_to(path: &Path, keys: &CaptureKeys) -> Result<(), String> {
    if keys.len() > MAX_ACTIONS
        || !keys
            .iter()
            .all(|(action, key)| valid_entry(action, key.as_deref()))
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
        let saved = keys(&[
            ("copyOnly", Some("C")),
            ("crop", Some("Shift+F12")),
            ("pen", None),
        ]);
        save_to(&path, &saved).unwrap();
        assert_eq!(load_from(&path), saved);
    }

    #[test]
    fn unsupported_keys_are_rejected_without_replacing_the_saved_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("capture-keys.json");
        let saved = keys(&[("pen", Some("É"))]);
        save_to(&path, &saved).unwrap();
        for key in [
            "",
            " ",
            "+",
            "\n",
            "Shift+",
            "Control+Z",
            "Escape",
            "F0",
            "F01",
            "F25",
            "ab",
            "p",
            "Shift+p",
            "Shift+1",
            "Shift+é",
        ] {
            assert!(
                save_to(&path, &keys(&[("pen", Some(key))])).is_err(),
                "{key:?}"
            );
        }
        assert!(save_to(&path, &keys(&[("../pen", Some("P"))])).is_err());
        assert_eq!(load_from(&path), saved);
    }

    #[test]
    fn hand_edited_keys_load_with_the_names_a_key_press_produces() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("capture-keys.json");
        std::fs::write(
            &path,
            r#"{"pen":"q","line":"Shift+é","arrow":"Shift+1","text":"ß","crop":"Shift+F2","finish":"Shift+Enter","copyOnly":null}"#,
        )
        .unwrap();
        let loaded = load_from(&path);
        assert_eq!(
            loaded,
            keys(&[
                ("pen", Some("Q")),
                ("line", Some("Shift+É")),
                ("arrow", Some("1")),
                ("text", Some("ß")),
                ("crop", Some("Shift+F2")),
                ("finish", Some("Shift+Enter")),
                ("copyOnly", None),
            ])
        );
        save_to(&path, &loaded).unwrap();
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
