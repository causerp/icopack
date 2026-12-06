//! Best-effort local JSON configuration.
//!
//! Portable AppImage and macOS `.app` builds look for `icopack.json` next to
//! the bundle. Other builds use the current working directory. If that
//! directory is not writable, saves are ignored and built-in defaults remain
//! in effect.

use std::fs;
use std::path::{Path, PathBuf};

use egui_kit::theme::ThemeChoice;
use icopack_cli::cli::ConvertOptions;
use icopack_cli::profiles::{MacProfile, WinProfile};
use serde::{Deserialize, Serialize};

use crate::i18n::Language;

/// Config file name in the current working directory.
pub const CONFIG_FILE: &str = "icopack.json";

/// GUI preferences persisted as JSON.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Schema version for future migrations.
    pub version: u32,
    /// Theme choice: `system`, `fusion-dark`, `fusion-light`, or a registry id.
    pub theme: Option<String>,
    /// Last concrete theme family used by the System mode.
    pub theme_family: Option<String>,
    /// Language code, e.g. `en-US` or `pt-BR`.
    pub language: Option<String>,
    /// Last directory used by a file or folder picker. This is only a
    /// starting location for dialogs; it never fills the source/output fields.
    pub last_picker_dir: Option<String>,
    /// Last outer window position in logical points.
    pub window_position: Option<[f32; 2]>,
    /// Windows size profile config value.
    pub win_profile: Option<String>,
    /// macOS size profile config value.
    pub mac_profile: Option<String>,
    /// `zopfli`, `fast`, or `off`.
    pub optimizer: Option<String>,
    /// Custom size list (overrides the profile when present).
    pub sizes: Option<Vec<u32>>,
    /// Single PNG side length.
    pub png_size: Option<u32>,
}

fn default_version() -> u32 {
    return 1;
}

impl Default for Config {
    fn default() -> Self {
        return Self {
            version: default_version(),
            theme: Some("system".to_owned()),
            theme_family: Some("fusion-light".to_owned()),
            language: None,
            last_picker_dir: None,
            window_position: None,
            win_profile: None,
            mac_profile: None,
            optimizer: None,
            sizes: None,
            png_size: None,
        };
    }
}

impl Config {
    /// Path used for the local config.
    pub fn path() -> PathBuf {
        if let Some(directory) = portable_directory() {
            return directory.join(CONFIG_FILE);
        }
        return std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(CONFIG_FILE);
    }

    /// Load the local config, or defaults when missing/unreadable/invalid.
    pub fn load() -> Self {
        return Self::load_from(&Self::path());
    }

    /// Load from an explicit path.
    pub fn load_from(path: &Path) -> Self {
        let Ok(text) = fs::read_to_string(path) else {
            return Self::default();
        };
        return serde_json::from_str(&text).unwrap_or_default();
    }

    /// Best-effort save. Returns false when the directory is not writable.
    pub fn save(&self) -> bool {
        return self.save_to(&Self::path());
    }

    /// Best-effort save to an explicit path.
    pub fn save_to(&self, path: &Path) -> bool {
        let Ok(value) = serde_json::to_value(self) else {
            return false;
        };
        let Ok(text) = serde_json::to_string_pretty(&value) else {
            return false;
        };
        return fs::write(path, text + "\n").is_ok();
    }

    /// Apply saved defaults to shared options.
    pub fn apply_to_options(&self, options: &mut ConvertOptions) {
        if let Some(profile) = self
            .win_profile
            .as_deref()
            .and_then(WinProfile::from_config)
        {
            options.win_profile = Some(profile);
        }
        if let Some(profile) = self
            .mac_profile
            .as_deref()
            .and_then(MacProfile::from_config)
        {
            options.mac_profile = Some(profile);
        }
        match self.optimizer.as_deref() {
            Some("fast") => {
                options.zopfli = false;
                options.fast = true;
                options.no_optimize = false;
            }
            Some("off") => {
                options.zopfli = false;
                options.fast = false;
                options.no_optimize = true;
            }
            Some("zopfli") => {
                options.zopfli = true;
                options.fast = false;
                options.no_optimize = false;
            }
            _ => {}
        }
        if let Some(sizes) = &self.sizes {
            options.sizes = Some(sizes.clone());
        }
        if let Some(size) = self.png_size {
            options.size = Some(size);
        }
    }

    /// Capture shared options back into the config.
    pub fn capture_options(&mut self, options: &ConvertOptions) {
        self.win_profile = Some(
            options
                .win_profile
                .unwrap_or_default()
                .config_value()
                .to_owned(),
        );
        self.mac_profile = Some(
            options
                .mac_profile
                .unwrap_or_default()
                .config_value()
                .to_owned(),
        );
        self.optimizer = Some(
            if options.fast {
                "fast"
            } else if options.no_optimize {
                "off"
            } else {
                "zopfli"
            }
            .to_owned(),
        );
        self.sizes = options.sizes.clone();
        self.png_size = options.size;
    }

    /// Theme choice from config, defaulting to OS default.
    pub fn theme_choice(&self) -> ThemeChoice {
        return self
            .theme
            .as_deref()
            .map(ThemeChoice::from_config)
            .unwrap_or_default();
    }

    /// Language from config, if valid.
    pub fn language(&self) -> Option<Language> {
        return self.language.as_deref().and_then(Language::from_config);
    }
}

/// Directory next to the AppImage or macOS `.app` bundle, when applicable.
fn portable_directory() -> Option<PathBuf> {
    if let Some(appimage) = std::env::var_os("APPIMAGE") {
        let appimage = PathBuf::from(appimage);
        if let Some(parent) = appimage.parent() {
            return Some(parent.to_path_buf());
        }
    }

    #[cfg(target_os = "macos")]
    if let Ok(executable) = std::env::current_exe()
        && let Some(parent) = mac_bundle_parent(&executable)
    {
        return Some(parent);
    }

    return None;
}

/// For a path inside `Foo.app/Contents/MacOS/...`, return the directory
/// containing `Foo.app`.
#[cfg(any(target_os = "macos", test))]
fn mac_bundle_parent(executable: &Path) -> Option<PathBuf> {
    let bundle = executable.ancestors().find(|path| {
        path.extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("app"))
    })?;
    return bundle.parent().map(Path::to_path_buf);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mac_bundle_parent_finds_app_sibling() {
        let path = Path::new("/Applications/icopack.app/Contents/MacOS/icopack-gui");
        assert_eq!(
            mac_bundle_parent(path),
            Some(PathBuf::from("/Applications"))
        );
        assert_eq!(mac_bundle_parent(Path::new("/tmp/icopack-gui")), None);
    }

    #[test]
    fn config_json_roundtrips_options() {
        let options = ConvertOptions {
            win_profile: Some(WinProfile::Modern),
            mac_profile: Some(MacProfile::Extended),
            fast: true,
            sizes: Some(vec![16, 32, 48]),
            size: Some(512),
            ..Default::default()
        };
        let mut config = Config::default();
        config.capture_options(&options);
        config.theme = Some("github-dark".to_owned());
        config.theme_family = Some("github-dark".to_owned());
        config.language = Some("pt-BR".to_owned());
        config.last_picker_dir = Some("assets".to_owned());
        config.window_position = Some([120.0, 80.0]);

        let text = serde_json::to_string(&config).unwrap();
        let decoded: Config = serde_json::from_str(&text).unwrap();
        assert_eq!(decoded.win_profile.as_deref(), Some("modern"));
        assert_eq!(decoded.mac_profile.as_deref(), Some("extended"));
        assert_eq!(decoded.optimizer.as_deref(), Some("fast"));
        assert_eq!(decoded.sizes, Some(vec![16, 32, 48]));
        assert_eq!(decoded.png_size, Some(512));
        assert_eq!(decoded.theme_choice(), ThemeChoice::theme("github-dark"));
        assert_eq!(decoded.theme_family.as_deref(), Some("github-dark"));
        assert_eq!(decoded.language(), Some(Language::PtBr));
        assert_eq!(decoded.last_picker_dir.as_deref(), Some("assets"));
        assert_eq!(decoded.window_position, Some([120.0, 80.0]));
    }

    #[test]
    fn config_file_is_best_effort_and_loads_back() {
        let dir = std::env::temp_dir().join(format!("icopack-config-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join(CONFIG_FILE);

        let config = Config {
            theme: Some("nord".to_owned()),
            theme_family: Some("nord".to_owned()),
            language: Some("pt-BR".to_owned()),
            last_picker_dir: Some("assets".to_owned()),
            ..Default::default()
        };
        assert!(config.save_to(&path));
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.find("\"language\"").unwrap() < text.find("\"version\"").unwrap());

        let loaded = Config::load_from(&path);
        assert_eq!(loaded.theme.as_deref(), Some("nord"));
        assert_eq!(loaded.theme_family.as_deref(), Some("nord"));
        assert_eq!(loaded.language.as_deref(), Some("pt-BR"));
        assert_eq!(loaded.last_picker_dir.as_deref(), Some("assets"));

        fs::write(&path, "not json").unwrap();
        let fallback = Config::load_from(&path);
        assert_eq!(fallback.version, 1);
        assert_eq!(fallback.theme.as_deref(), Some("system"));
        assert_eq!(Config::load_from(&dir.join("missing.json")).version, 1);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn config_defaults_apply_to_options() {
        let config = Config {
            win_profile: Some("minimal".to_owned()),
            mac_profile: Some("menu".to_owned()),
            optimizer: Some("fast".to_owned()),
            sizes: Some(vec![16, 32]),
            png_size: Some(512),
            ..Default::default()
        };
        let mut options = ConvertOptions::default();
        config.apply_to_options(&mut options);
        assert_eq!(options.win_profile, Some(WinProfile::Minimal));
        assert_eq!(options.mac_profile, Some(MacProfile::Menu));
        assert!(options.fast);
        assert_eq!(options.sizes, Some(vec![16, 32]));
        assert_eq!(options.size, Some(512));
    }

    #[test]
    fn default_theme_is_os_default() {
        assert_eq!(Config::default().theme.as_deref(), Some("system"));
        assert_eq!(Config::default().theme_choice(), ThemeChoice::System);
    }

    #[test]
    fn missing_fields_use_defaults() {
        let config: Config = serde_json::from_str("{}").unwrap();
        assert_eq!(config.version, 1);
        assert_eq!(config.theme.as_deref(), Some("system"));
        assert_eq!(config.theme_family.as_deref(), Some("fusion-light"));
    }
}
