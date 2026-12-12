//! What this app last wrote to each keyboard and the keyboard can't report: the keymap, the macros
//! and the advanced keys. Kept on this computer. No GPUI.
//!
//! Each keyboard has one profile file, `<config dir>/open-bridge75-he/keyboards/<serial>.toml`,
//! that `bridge75 profile apply` can also read. Each feature saves only its own section, so the
//! other sections stay as they are.

use std::io;
use std::path::{Path, PathBuf};

use bridge75_core::profile::Profile;

/// The file of a keyboard without a usable serial number.
const UNKNOWN_KEYBOARD: &str = "unknown";

/// Names the file of the keyboard with `serial`. Only letters, digits, `-` and `_` are kept,
/// so the serial number can't point outside the directory.
pub fn keyboard_id(serial: Option<&str>) -> String {
    let id: String = serial
        .unwrap_or_default()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        .collect();
    if id.is_empty() {
        UNKNOWN_KEYBOARD.to_owned()
    } else {
        id
    }
}

#[derive(Clone, Debug)]
pub struct KeyboardStore {
    /// `None` if the system has no config directory; nothing is kept then.
    dir: Option<PathBuf>,
}

impl KeyboardStore {
    pub fn new() -> Self {
        KeyboardStore {
            dir: dirs::config_dir().map(|dir| dir.join("open-bridge75-he").join("keyboards")),
        }
    }

    /// A store in `dir`, for tests.
    #[cfg(test)]
    pub fn at(dir: impl Into<PathBuf>) -> Self {
        KeyboardStore {
            dir: Some(dir.into()),
        }
    }

    /// A store that keeps nothing, for tests.
    #[cfg(test)]
    pub fn none() -> Self {
        KeyboardStore { dir: None }
    }

    fn path(&self, keyboard: &str) -> Option<PathBuf> {
        Some(self.dir.as_ref()?.join(format!("{keyboard}.toml")))
    }

    fn read(path: &Path) -> io::Result<Option<Profile>> {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        Profile::from_toml(&text)
            .map(Some)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))
    }

    /// The profile kept for `keyboard`, or `None` if this app never wrote to it.
    pub fn load(&self, keyboard: &str) -> io::Result<Option<Profile>> {
        let Some(path) = self.path(keyboard) else {
            return Ok(None);
        };
        Self::read(&path).map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", path.display())))
    }

    /// Changes the profile kept for `keyboard` with `edit`, which sets the section of what was
    /// just written. A file that can't be read is left as it is.
    pub fn update(&self, keyboard: &str, edit: impl FnOnce(&mut Profile)) -> io::Result<()> {
        let path = self
            .path(keyboard)
            .ok_or_else(|| io::Error::other("no config directory"))?;
        let mut profile = Self::read(&path)?.unwrap_or_default();
        edit(&mut profile);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        // Written beside the file and moved over it, so an interrupted save leaves the
        // previous file intact.
        let partial = path.with_extension("toml.partial");
        std::fs::write(&partial, profile.to_toml())?;
        std::fs::rename(&partial, &path)
    }
}

#[cfg(test)]
mod tests {
    use bridge75_core::keymap::KeyAction;
    use bridge75_core::matrix::KeyPos;
    use bridge75_core::profile::KeymapProfile;

    use super::*;

    /// A fresh directory under the system temp directory, removed when dropped.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("bridge75-app-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            TempDir(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn keymap() -> KeymapProfile {
        let mut keymap = KeymapProfile::default();
        let caps: KeyPos = "caps".parse().unwrap();
        keymap
            .base
            .insert(caps, "lctrl".parse::<KeyAction>().unwrap());
        keymap
    }

    fn save_keymap(store: &KeyboardStore) -> io::Result<()> {
        store.update("kb", |profile| profile.keymap = Some(keymap()))
    }

    #[test]
    fn serial_numbers_become_safe_file_names() {
        assert_eq!(keyboard_id(Some("75AL-HE_0042")), "75AL-HE_0042");
        assert_eq!(keyboard_id(Some("../../etc")), "etc");
        assert_eq!(keyboard_id(Some(" ")), UNKNOWN_KEYBOARD);
        assert_eq!(keyboard_id(None), UNKNOWN_KEYBOARD);
    }

    #[test]
    fn macros_and_the_keymap_are_saved_side_by_side() {
        use bridge75_core::macros::{Macro, MacroAction, MacroEvent, MacroTarget};
        use bridge75_core::profile::MacroSlot;

        let dir = TempDir::new("store-macros");
        let store = KeyboardStore::at(&dir.0);
        // No macro written yet is told apart from none at all.
        store.update("kb", |p| p.macros = Some(Vec::new())).unwrap();
        assert_eq!(store.load("kb").unwrap().unwrap().macros, Some(Vec::new()));

        let a = MacroTarget::Key("a".parse().unwrap());
        let macros = vec![MacroSlot {
            slot: 2,
            r#macro: Macro {
                events: vec![MacroEvent {
                    action: MacroAction::Press(a),
                    delay: 20,
                }],
                count: 1,
                ..Macro::default()
            },
        }];
        store
            .update("kb", |p| p.macros = Some(macros.clone()))
            .unwrap();
        save_keymap(&store).unwrap();
        let profile = store.load("kb").unwrap().unwrap();
        assert_eq!(profile.macros, Some(macros));
        assert_eq!(profile.keymap, Some(keymap()));
    }

    #[test]
    fn a_saved_keymap_is_loaded_again() {
        let dir = TempDir::new("store-round-trip");
        let store = KeyboardStore::at(&dir.0);
        assert_eq!(store.load("kb").unwrap(), None);
        save_keymap(&store).unwrap();
        let profile = store.load("kb").unwrap().unwrap();
        assert_eq!(profile.keymap, Some(keymap()));
        assert_eq!(store.load("other").unwrap(), None);
    }

    #[test]
    fn saving_keeps_the_other_sections_of_the_profile() {
        let dir = TempDir::new("store-other-sections");
        std::fs::create_dir_all(&dir.0).unwrap();
        std::fs::write(dir.0.join("kb.toml"), "debounce = 3\n").unwrap();
        let store = KeyboardStore::at(&dir.0);
        save_keymap(&store).unwrap();
        let text = std::fs::read_to_string(dir.0.join("kb.toml")).unwrap();
        let profile = Profile::from_toml(&text).unwrap();
        assert_eq!(profile.debounce.map(|d| d.value()), Some(3));
        assert_eq!(profile.keymap, Some(keymap()));
        assert!(!dir.0.join("kb.toml.partial").exists());
    }

    #[test]
    fn a_broken_file_is_reported_and_not_overwritten() {
        let dir = TempDir::new("store-broken");
        std::fs::create_dir_all(&dir.0).unwrap();
        std::fs::write(dir.0.join("kb.toml"), "keymap = 1\n").unwrap();
        let store = KeyboardStore::at(&dir.0);
        let error = store.load("kb").unwrap_err();
        assert!(error.to_string().contains("kb.toml"), "{error}");
        assert!(save_keymap(&store).is_err());
        let text = std::fs::read_to_string(dir.0.join("kb.toml")).unwrap();
        assert_eq!(text, "keymap = 1\n");
    }

    #[test]
    fn without_a_config_directory_nothing_is_kept() {
        let store = KeyboardStore::none();
        assert_eq!(store.load("kb").unwrap(), None);
        assert!(save_keymap(&store).is_err());
    }
}
