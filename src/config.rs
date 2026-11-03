//! On-disk assignments. Writes are atomic (same-directory temp file, then
//! rename) and loads either return a validated config or fall back to
//! defaults after quarantining a corrupt file.

use crate::protocol::DeviceModel;
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const CONFIG_VERSION: u32 = 1;
const MAX_SLOTS: usize = 32;
const MAX_LABEL: usize = 24;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppConfig {
    pub version: u32,
    /// Profile last used. A plugged-in device replaces this with its own model.
    #[serde(default)]
    pub active_model: DeviceModel,
    #[serde(default)]
    pub settings: Settings,
    #[serde(default)]
    pub profiles: Vec<Profile>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default = "default_true")]
    pub start_on_login: bool,
    /// Percent added or removed per dial detent.
    #[serde(default = "default_step")]
    pub volume_step_percent: u8,
    #[serde(default = "default_display_brightness")]
    pub display_brightness: u8,
    #[serde(default = "default_button_brightness")]
    pub button_brightness: u8,
    /// Seconds of idle time before the panel backlight dims.
    #[serde(default = "default_dim")]
    pub dim_after_secs: u16,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Profile {
    pub model: DeviceModel,
    #[serde(default)]
    pub slots: Vec<Slot>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SlotTarget {
    Unassigned,
    Master,
    Device { id: String, name: String },
    Application { exe: String, name: String },
}

impl Default for SlotTarget {
    fn default() -> Self {
        Self::Unassigned
    }
}

impl SlotTarget {
    pub fn key(&self) -> String {
        match self {
            Self::Unassigned => "unassigned".to_string(),
            Self::Master => "master".to_string(),
            Self::Device { id, .. } => format!("device:{id}"),
            Self::Application { exe, .. } => format!("app:{}", exe.to_ascii_lowercase()),
        }
    }

    pub fn menu_label(&self) -> String {
        match self {
            Self::Unassigned => "Unassigned".to_string(),
            Self::Master => "System master".to_string(),
            Self::Device { name, id } => {
                if name.is_empty() {
                    format!("Device {id}")
                } else {
                    name.clone()
                }
            }
            Self::Application { name, exe } => {
                if name.is_empty() || name.eq_ignore_ascii_case(exe) {
                    exe.clone()
                } else {
                    format!("{name} ({exe})")
                }
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Slot {
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub target: SlotTarget,
    #[serde(default = "default_volume")]
    pub volume: u8,
    #[serde(default)]
    pub muted: bool,
    /// `#RRGGBB`.
    #[serde(default = "default_color")]
    pub color: String,
}

#[derive(Debug)]
pub enum LoadOutcome {
    /// File was missing. Nothing was written.
    Missing(AppConfig),
    /// Parsed and normalized. `repaired` means a field was clamped or a
    /// required profile was inserted; the caller should save.
    Loaded { config: AppConfig, repaired: bool },
    /// The file could not be trusted. It was renamed beside the path and
    /// defaults were returned. The caller should save the defaults.
    Recovered {
        config: AppConfig,
        quarantined: PathBuf,
        reason: String,
    },
    /// A newer app wrote this file. Do not overwrite it.
    TooNew { found: u32 },
}

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("config version {found} is newer than this build ({supported})")]
    TooNew { found: u32, supported: u32 },
    #[error("failed to write {path}: {source}")]
    Write { path: PathBuf, source: io::Error },
    #[error(transparent)]
    Io(#[from] io::Error),
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            start_on_login: false,
            volume_step_percent: default_step(),
            display_brightness: default_display_brightness(),
            button_brightness: default_button_brightness(),
            dim_after_secs: default_dim(),
        }
    }
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            version: CONFIG_VERSION,
            active_model: DeviceModel::Mix,
            settings: Settings::default(),
            profiles: vec![
                Profile {
                    model: DeviceModel::Mix,
                    slots: default_slots(),
                },
                Profile {
                    model: DeviceModel::MixCreate,
                    slots: default_slots(),
                },
            ],
        }
    }
}

fn default_true() -> bool {
    true
}
fn default_step() -> u8 {
    2
}
fn default_display_brightness() -> u8 {
    40
}
fn default_button_brightness() -> u8 {
    8
}
fn default_dim() -> u16 {
    180
}
fn default_volume() -> u8 {
    80
}
fn default_color() -> String {
    "#d08a3a".to_string()
}

fn default_slots() -> Vec<Slot> {
    vec![
        Slot {
            label: "System".into(),
            target: SlotTarget::Master,
            volume: 80,
            muted: false,
            color: "#d08a3a".into(),
        },
        Slot {
            label: "Chat".into(),
            target: SlotTarget::Unassigned,
            volume: 70,
            muted: false,
            color: "#6ea8a0".into(),
        },
        Slot {
            label: "Game".into(),
            target: SlotTarget::Unassigned,
            volume: 80,
            muted: false,
            color: "#c46b5a".into(),
        },
        Slot {
            label: "Music".into(),
            target: SlotTarget::Unassigned,
            volume: 60,
            muted: false,
            color: "#7f8fbf".into(),
        },
    ]
}

impl AppConfig {
    pub fn profile(&self, model: DeviceModel) -> &Profile {
        self.profiles
            .iter()
            .find(|profile| profile.model == model)
            .expect("normalize keeps both profiles")
    }

    pub fn profile_mut(&mut self, model: DeviceModel) -> &mut Profile {
        if let Some(index) = self.profiles.iter().position(|p| p.model == model) {
            return &mut self.profiles[index];
        }
        self.profiles.push(Profile {
            model,
            slots: default_slots(),
        });
        self.profiles.last_mut().expect("just pushed")
    }
}

/// Clamp fields into the ranges the rest of the app assumes.
/// Returns true when a value changed.
pub fn normalize(config: &mut AppConfig) -> bool {
    let mut changed = false;
    if config.version == 0 {
        config.version = CONFIG_VERSION;
        changed = true;
    }
    let settings = &mut config.settings;
    changed |= clamp_u8(&mut settings.volume_step_percent, 1, 10);
    changed |= clamp_u8(&mut settings.display_brightness, 1, 100);
    changed |= clamp_u8(&mut settings.button_brightness, 0, 10);
    if !(30..=300).contains(&settings.dim_after_secs) {
        settings.dim_after_secs = default_dim();
        changed = true;
    }

    config.profiles.truncate(8);
    for model in [DeviceModel::Mix, DeviceModel::MixCreate] {
        if !config.profiles.iter().any(|profile| profile.model == model) {
            config.profiles.push(Profile {
                model,
                slots: default_slots(),
            });
            changed = true;
        }
    }
    // Keep the first profile of each model.
    let mut seen_mix = false;
    let mut seen_create = false;
    config.profiles.retain(|profile| match profile.model {
        DeviceModel::Mix => {
            if seen_mix {
                changed = true;
                false
            } else {
                seen_mix = true;
                true
            }
        }
        DeviceModel::MixCreate => {
            if seen_create {
                changed = true;
                false
            } else {
                seen_create = true;
                true
            }
        }
    });

    for profile in &mut config.profiles {
        if profile.slots.is_empty() {
            profile.slots = default_slots();
            changed = true;
        }
        if profile.slots.len() > MAX_SLOTS {
            profile.slots.truncate(MAX_SLOTS);
            changed = true;
        }
        for (index, slot) in profile.slots.iter_mut().enumerate() {
            let label = slot.label.trim();
            if label.is_empty() {
                slot.label = format!("Dial {}", index + 1);
                changed = true;
            } else if slot.label != label || label.chars().count() > MAX_LABEL {
                slot.label = label.chars().take(MAX_LABEL).collect();
                changed = true;
            }
            if slot.volume > 100 {
                slot.volume = 100;
                changed = true;
            }
            let color = normalize_color(&slot.color);
            if slot.color != color {
                slot.color = color;
                changed = true;
            }
            changed |= sanitize_target(&mut slot.target);
        }
    }
    changed
}

fn sanitize_target(target: &mut SlotTarget) -> bool {
    match target {
        SlotTarget::Device { id, name } => {
            let mut changed = false;
            let trimmed = id.trim().to_string();
            if *id != trimmed {
                *id = trimmed;
                changed = true;
            }
            if id.is_empty() {
                *target = SlotTarget::Unassigned;
                return true;
            }
            changed |= trim_in_place(name, 80);
            changed
        }
        SlotTarget::Application { exe, name } => {
            let trimmed = exe.trim();
            let file: String = trimmed
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or(trimmed)
                .chars()
                .filter(|ch| *ch != '\0')
                .take(80)
                .collect();
            if file.is_empty() {
                *target = SlotTarget::Unassigned;
                return true;
            }
            let mut changed = false;
            if *exe != file {
                *exe = file;
                changed = true;
            }
            changed |= trim_in_place(name, 80);
            changed
        }
        SlotTarget::Unassigned | SlotTarget::Master => false,
    }
}

fn trim_in_place(value: &mut String, max_chars: usize) -> bool {
    let next: String = value.trim().chars().take(max_chars).collect();
    if *value == next {
        false
    } else {
        *value = next;
        true
    }
}

pub fn normalize_color(input: &str) -> String {
    let hex = input.trim().trim_start_matches('#');
    let expanded = if hex.len() == 3 {
        hex.chars().flat_map(|ch| [ch, ch]).collect::<String>()
    } else {
        hex.to_string()
    };
    if expanded.len() == 6 && expanded.chars().all(|ch| ch.is_ascii_hexdigit()) {
        format!("#{}", expanded.to_ascii_lowercase())
    } else {
        default_color()
    }
}

pub fn parse_color(input: &str) -> [u8; 3] {
    let hex = normalize_color(input);
    let value = u32::from_str_radix(&hex[1..], 16).unwrap_or(0xd08a3a);
    [
        ((value >> 16) & 0xff) as u8,
        ((value >> 8) & 0xff) as u8,
        (value & 0xff) as u8,
    ]
}

fn clamp_u8(value: &mut u8, min: u8, max: u8) -> bool {
    let next = (*value).clamp(min, max);
    let changed = next != *value;
    *value = next;
    changed
}

pub fn config_dir() -> PathBuf {
    if let Some(override_dir) = std::env::var_os("BEACN_LITE_CONFIG_DIR") {
        return PathBuf::from(override_dir);
    }
    #[cfg(windows)]
    {
        if let Some(appdata) = std::env::var_os("APPDATA") {
            return PathBuf::from(appdata).join("BeacnLite");
        }
    }
    if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME") {
        if !xdg.is_empty() {
            return PathBuf::from(xdg).join("beacn-lite");
        }
    }
    if let Some(home) = std::env::var_os("HOME") {
        return PathBuf::from(home).join(".config").join("beacn-lite");
    }
    PathBuf::from("beacn-lite")
}

pub fn default_config_path() -> PathBuf {
    config_dir().join("config.json")
}

pub fn load(path: &Path) -> Result<LoadOutcome, ConfigError> {
    if !path.exists() {
        let replacing = replacing_path(path);
        if replacing.exists() {
            fs::rename(&replacing, path)?;
        } else {
            return Ok(LoadOutcome::Missing(AppConfig::default()));
        }
    }
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) => {
            return Ok(quarantine(path, err.to_string())?);
        }
    };
    let mut parsed: AppConfig = match serde_json::from_str(&text) {
        Ok(config) => config,
        Err(err) => return Ok(quarantine(path, err.to_string())?),
    };
    if parsed.version > CONFIG_VERSION {
        return Ok(LoadOutcome::TooNew {
            found: parsed.version,
        });
    }
    let repaired = normalize(&mut parsed);
    Ok(LoadOutcome::Loaded {
        config: parsed,
        repaired,
    })
}

pub fn save(path: &Path, config: &AppConfig) -> Result<(), ConfigError> {
    if config.version > CONFIG_VERSION {
        return Err(ConfigError::TooNew {
            found: config.version,
            supported: CONFIG_VERSION,
        });
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|source| ConfigError::Write {
            path: parent.to_path_buf(),
            source,
        })?;
    }
    let tmp = temp_path(path);
    {
        let mut file = File::create(&tmp).map_err(|source| ConfigError::Write {
            path: tmp.clone(),
            source,
        })?;
        let body = serde_json::to_vec_pretty(config).map_err(|err| ConfigError::Write {
            path: tmp.clone(),
            source: io::Error::new(io::ErrorKind::InvalidData, err),
        })?;
        file.write_all(&body).map_err(|source| ConfigError::Write {
            path: tmp.clone(),
            source,
        })?;
        file.write_all(b"\n").map_err(|source| ConfigError::Write {
            path: tmp.clone(),
            source,
        })?;
        file.sync_all().map_err(|source| ConfigError::Write {
            path: tmp.clone(),
            source,
        })?;
    }
    replace_file(&tmp, path).map_err(|source| ConfigError::Write {
        path: path.to_path_buf(),
        source,
    })?;
    let _ = fs::remove_file(replacing_path(path));
    Ok(())
}

fn replace_file(tmp: &Path, dest: &Path) -> io::Result<()> {
    let backup = replacing_path(dest);
    let _ = fs::remove_file(&backup);
    if dest.exists() {
        fs::rename(dest, &backup)?;
    }
    match fs::rename(tmp, dest) {
        Ok(()) => Ok(()),
        Err(err) => {
            if backup.exists() && !dest.exists() {
                let _ = fs::rename(&backup, dest);
            }
            Err(err)
        }
    }
}

fn quarantine(path: &Path, reason: String) -> Result<LoadOutcome, ConfigError> {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let mut quarantined = path.to_path_buf();
    quarantined.set_file_name(format!("config.json.corrupt-{stamp}"));
    // Don't destroy the only copy if the rename fails.
    fs::rename(path, &quarantined)?;
    Ok(LoadOutcome::Recovered {
        config: AppConfig::default(),
        quarantined,
        reason,
    })
}

fn temp_path(path: &Path) -> PathBuf {
    let mut tmp = path.to_path_buf();
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("config.json");
    tmp.set_file_name(format!("{name}.tmp-{}", std::process::id()));
    tmp
}

fn replacing_path(path: &Path) -> PathBuf {
    let mut backup = path.to_path_buf();
    backup.set_extension("json.replacing");
    backup
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch_dir() -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "beacn-lite-config-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn round_trip_and_no_temp_left_behind() {
        let dir = scratch_dir();
        let path = dir.join("config.json");
        let mut config = AppConfig::default();
        config.profile_mut(DeviceModel::Mix).slots[1].label = "Discord".into();
        config.profile_mut(DeviceModel::Mix).slots[1].target = SlotTarget::Application {
            exe: "Discord.exe".into(),
            name: "Discord".into(),
        };
        config.settings.volume_step_percent = 4;
        save(&path, &config).unwrap();
        assert!(path.exists());
        assert!(!temp_path(&path).exists());
        assert!(!replacing_path(&path).exists());

        match load(&path).unwrap() {
            LoadOutcome::Loaded {
                config: loaded,
                repaired,
            } => {
                assert!(!repaired);
                assert_eq!(loaded.settings.volume_step_percent, 4);
                assert_eq!(
                    loaded.profile(DeviceModel::Mix).slots[1].target,
                    SlotTarget::Application {
                        exe: "Discord.exe".into(),
                        name: "Discord".into(),
                    }
                );
            }
            other => panic!("unexpected {other:?}"),
        }
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn corrupt_file_is_quarantined_and_defaults_returned() {
        let dir = scratch_dir();
        let path = dir.join("config.json");
        fs::write(&path, b"{ this is not json").unwrap();
        match load(&path).unwrap() {
            LoadOutcome::Recovered {
                config,
                quarantined,
                reason,
            } => {
                assert!(!path.exists(), "corrupt file should be moved aside");
                assert!(quarantined.exists());
                assert!(reason.contains("json") || reason.contains("key") || !reason.is_empty());
                assert_eq!(config, AppConfig::default());
                save(&path, &config).unwrap();
                assert!(path.exists());
            }
            other => panic!("unexpected {other:?}"),
        }
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn missing_file_does_not_write() {
        let dir = scratch_dir();
        let path = dir.join("config.json");
        match load(&path).unwrap() {
            LoadOutcome::Missing(config) => {
                assert_eq!(config.profiles.len(), 2);
                assert!(!path.exists());
            }
            other => panic!("unexpected {other:?}"),
        }
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn out_of_range_fields_are_clamped_not_discarded() {
        let dir = scratch_dir();
        let path = dir.join("config.json");
        let raw = r##"{
            "version": 1,
            "settings": {
                "start_on_login": true,
                "volume_step_percent": 99,
                "display_brightness": 0,
                "button_brightness": 40,
                "dim_after_secs": 1
            },
            "profiles": [{
                "model": "mix",
                "slots": [{
                    "label": "  Way too long a label for the little screen  ",
                    "target": { "kind": "application", "exe": "C:/Games/game.exe", "name": "Game" },
                    "volume": 140,
                    "muted": true,
                    "color": "#ABC"
                }]
            }]
        }"##;
        fs::write(&path, raw).unwrap();
        match load(&path).unwrap() {
            LoadOutcome::Loaded { config, repaired } => {
                assert!(repaired);
                assert_eq!(config.settings.volume_step_percent, 10);
                assert_eq!(config.settings.display_brightness, 1);
                assert_eq!(config.settings.button_brightness, 10);
                assert_eq!(config.settings.dim_after_secs, 180);
                assert!(config.settings.start_on_login);
                let slot = &config.profile(DeviceModel::Mix).slots[0];
                assert!(slot.label.chars().count() <= MAX_LABEL);
                assert_eq!(slot.volume, 100);
                assert!(slot.muted);
                assert_eq!(slot.color, "#aabbcc");
                assert_eq!(
                    slot.target,
                    SlotTarget::Application {
                        exe: "game.exe".into(),
                        name: "Game".into(),
                    }
                );
                assert!(config.profile(DeviceModel::MixCreate).slots.len() >= 4);
            }
            other => panic!("unexpected {other:?}"),
        }
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn newer_version_is_not_replaced() {
        let dir = scratch_dir();
        let path = dir.join("config.json");
        fs::write(&path, r#"{"version": 9, "settings": {}, "profiles": []}"#).unwrap();
        match load(&path).unwrap() {
            LoadOutcome::TooNew { found } => assert_eq!(found, 9),
            other => panic!("unexpected {other:?}"),
        }
        let original = fs::read_to_string(&path).unwrap();
        let err = save(
            &path,
            &AppConfig {
                version: 9,
                ..AppConfig::default()
            },
        )
        .unwrap_err();
        assert!(matches!(err, ConfigError::TooNew { found: 9, .. }));
        assert_eq!(fs::read_to_string(&path).unwrap(), original);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn interrupted_replace_recovers_previous_file() {
        let dir = scratch_dir();
        let path = dir.join("config.json");
        let mut config = AppConfig::default();
        config.settings.volume_step_percent = 3;
        save(&path, &config).unwrap();
        fs::rename(&path, replacing_path(&path)).unwrap();
        assert!(!path.exists());
        match load(&path).unwrap() {
            LoadOutcome::Loaded { config, .. } => {
                assert_eq!(config.settings.volume_step_percent, 3);
            }
            other => panic!("unexpected {other:?}"),
        }
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn color_parser_accepts_short_and_rejects_junk() {
        assert_eq!(normalize_color("#ABC"), "#aabbcc");
        assert_eq!(normalize_color("d08a3a"), "#d08a3a");
        assert_eq!(normalize_color("nope"), "#d08a3a");
        assert_eq!(parse_color("#102030"), [0x10, 0x20, 0x30]);
    }
}
