//! On-disk assignments. Writes are atomic (same-directory temp file, then
//! rename) and loads either return a validated config or fall back to
//! defaults after quarantining a corrupt file.

use crate::protocol::DeviceModel;
use serde::de::Deserializer;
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
    /// Older files stored a knob-light level here. The Mix has no knob LEDs,
    /// so the value is kept only so those files still load.
    #[serde(default = "default_button_brightness")]
    pub button_brightness: u8,
    /// Seconds of idle time before the panel dims. `0` means never.
    #[serde(default = "default_dim")]
    pub dim_after_secs: u16,
    /// Seconds of idle time before this app blanks the screen. `0` means never.
    /// The mixer has no sleep timer of its own.
    #[serde(default)]
    pub screen_off_after_secs: u16,
    /// Last folder used by the icon file dialog. Empty means Pictures.
    #[serde(default)]
    pub last_icon_dir: String,
    /// How the hardware screen is drawn. Missing on old files means Now Playing.
    /// A saved `classic` value is the same layout.
    #[serde(default)]
    pub screen_layout: ScreenLayout,
    /// Copied background used by Big Picture mode.
    #[serde(default)]
    pub big_picture_path: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ScreenLayout {
    /// Dial columns, plus the Windows media line when a song is actually playing.
    /// Old files stored this as `classic`; that alias loads as Now Playing.
    #[default]
    #[serde(alias = "classic")]
    NowPlaying,
    BigPicture,
    Banner,
}

impl ScreenLayout {
    pub fn label(self) -> &'static str {
        match self {
            Self::NowPlaying => "Now Playing",
            Self::BigPicture => "Big Picture",
            Self::Banner => "Banner",
        }
    }

    /// Pixel size shown beside the layout picker.
    pub fn recommended_size(self) -> String {
        match self {
            Self::NowPlaying => format!(
                "Recommended {}×{}. 32×32 pixel art also works",
                crate::display::NP_SQUARE,
                crate::display::NP_SQUARE
            ),
            Self::BigPicture => "Recommended 800×480".to_string(),
            Self::Banner => format!(
                "Recommended {}×{}",
                crate::display::BANNER_WIDTH,
                crate::display::BANNER_HEIGHT
            ),
        }
    }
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Slot {
    #[serde(default)]
    pub label: String,
    /// Every app or device this dial moves together.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub targets: Vec<SlotTarget>,
    #[serde(default = "default_volume")]
    pub volume: u8,
    #[serde(default)]
    pub muted: bool,
    /// `#RRGGBB`.
    #[serde(default = "default_color")]
    pub color: String,
    /// `none`, or `file:<path>` for an image the user picked.
    #[serde(default = "default_icon")]
    pub icon: String,
    /// Optional tall image for Banner mode. Empty uses the dial icon.
    #[serde(default)]
    pub banner: String,
}

impl Slot {
    pub fn assigned(&self) -> bool {
        !self.targets.is_empty()
    }
}

impl<'de> Deserialize<'de> for Slot {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Raw {
            #[serde(default)]
            label: String,
            #[serde(default)]
            targets: Vec<SlotTarget>,
            /// Pre-group configs stored one target under this name.
            #[serde(default)]
            target: Option<SlotTarget>,
            #[serde(default = "default_volume")]
            volume: u8,
            #[serde(default)]
            muted: bool,
            #[serde(default = "default_color")]
            color: String,
            #[serde(default)]
            icon: String,
            #[serde(default)]
            banner: String,
        }
        let raw = Raw::deserialize(deserializer)?;
        let mut targets: Vec<SlotTarget> = raw
            .targets
            .into_iter()
            .filter(|target| !matches!(target, SlotTarget::Unassigned))
            .collect();
        if targets.is_empty() {
            if let Some(target) = raw.target {
                if !matches!(target, SlotTarget::Unassigned) {
                    targets.push(target);
                }
            }
        }
        Ok(Slot {
            label: raw.label,
            targets,
            volume: raw.volume,
            muted: raw.muted,
            color: raw.color,
            icon: raw.icon,
            banner: raw.banner,
        })
    }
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
            screen_off_after_secs: 0,
            last_icon_dir: String::new(),
            screen_layout: ScreenLayout::NowPlaying,
            big_picture_path: String::new(),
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

/// `0` is "never". Anything else has to be a real timeout, not a huge accident.
fn valid_idle_timeout(secs: u16) -> bool {
    secs == 0 || (1..=7200).contains(&secs)
}
fn default_volume() -> u8 {
    80
}
fn default_color() -> String {
    "#d08a3a".to_string()
}
fn default_icon() -> String {
    crate::icons::NONE.to_string()
}

fn default_slots() -> Vec<Slot> {
    vec![
        Slot {
            label: "System".into(),
            targets: vec![SlotTarget::Master],
            volume: 80,
            muted: false,
            color: "#d08a3a".into(),
            icon: default_icon(),
            banner: String::new(),
        },
        Slot {
            label: "Game".into(),
            targets: Vec::new(),
            volume: 80,
            muted: false,
            color: "#c46b5a".into(),
            icon: default_icon(),
            banner: String::new(),
        },
        Slot {
            label: "Discord".into(),
            targets: vec![SlotTarget::Application {
                exe: "discord.exe".into(),
                name: "Discord".into(),
            }],
            volume: 70,
            muted: false,
            color: "#7b84ff".into(),
            icon: default_icon(),
            banner: String::new(),
        },
        Slot {
            label: "Spotify".into(),
            targets: vec![SlotTarget::Application {
                exe: "spotify.exe".into(),
                name: "Spotify".into(),
            }],
            volume: 60,
            muted: false,
            color: "#3dba6e".into(),
            icon: default_icon(),
            banner: String::new(),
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
    if !valid_idle_timeout(settings.dim_after_secs) {
        settings.dim_after_secs = default_dim();
        changed = true;
    }
    if !valid_idle_timeout(settings.screen_off_after_secs) {
        settings.screen_off_after_secs = 0;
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
            changed |= sanitize_targets(slot);
        }
    }
    changed
}

fn sanitize_targets(slot: &mut Slot) -> bool {
    let mut changed = false;
    let mut cleaned = Vec::new();
    for mut target in std::mem::take(&mut slot.targets) {
        changed |= sanitize_target(&mut target);
        if matches!(target, SlotTarget::Unassigned) {
            changed = true;
            continue;
        }
        if cleaned
            .iter()
            .any(|existing: &SlotTarget| existing.key() == target.key())
        {
            changed = true;
            continue;
        }
        cleaned.push(target);
    }
    if cleaned.len() > 8 {
        cleaned.truncate(8);
        changed = true;
    }
    if slot.targets != cleaned {
        slot.targets = cleaned;
    }
    let icon = crate::icons::normalize_icon_name(&slot.icon);
    if slot.icon != icon {
        slot.icon = icon;
        changed = true;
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
        config.profile_mut(DeviceModel::Mix).slots[1].targets = vec![SlotTarget::Application {
            exe: "Discord.exe".into(),
            name: "Discord".into(),
        }];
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
                    loaded.profile(DeviceModel::Mix).slots[1].targets,
                    vec![SlotTarget::Application {
                        exe: "Discord.exe".into(),
                        name: "Discord".into(),
                    }]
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
                "dim_after_secs": 8000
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
                    slot.targets,
                    vec![SlotTarget::Application {
                        exe: "game.exe".into(),
                        name: "Game".into(),
                    }]
                );
                assert!(config.profile(DeviceModel::MixCreate).slots.len() >= 4);
            }
            other => panic!("unexpected {other:?}"),
        }
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn old_single_target_config_migrates_without_resetting_levels() {
        let dir = scratch_dir();
        let path = dir.join("config.json");
        let raw = r##"{
            "version": 1,
            "active_model": "mix",
            "settings": {
                "start_on_login": false,
                "volume_step_percent": 2,
                "display_brightness": 40,
                "button_brightness": 8,
                "dim_after_secs": 180
            },
            "profiles": [{
                "model": "mix",
                "slots": [
                    {"label": "MASTER", "target": {"kind": "master"}, "volume": 100, "muted": false, "color": "#d08a3a"},
                    {"label": "GAME", "target": {"kind": "unassigned"}, "volume": 100, "muted": false, "color": "#c46b5a"},
                    {"label": "DISCORD", "target": {"kind": "application", "exe": "discord.exe", "name": "Discord"}, "volume": 100, "muted": false, "color": "#7b84ff"},
                    {"label": "SPOTIFY", "target": {"kind": "application", "exe": "spotify.exe", "name": "Spotify"}, "volume": 100, "muted": true, "color": "#3dba6e"}
                ]
            }]
        }"##;
        fs::write(&path, raw).unwrap();
        let config = match load(&path).unwrap() {
            LoadOutcome::Loaded { config, repaired } => {
                assert!(
                    repaired,
                    "filling the targets list should save back"
                );
                config
            }
            other => panic!("unexpected {other:?}"),
        };
        let slots = &config.profile(DeviceModel::Mix).slots;
        assert_eq!(slots[0].volume, 100);
        assert_eq!(slots[0].targets, vec![SlotTarget::Master]);
        assert!(slots[1].targets.is_empty());
        assert_eq!(slots[1].volume, 100);
        assert_eq!(slots[2].icon, "none");
        assert_eq!(slots[3].icon, "none");
        assert!(slots[3].muted);
        assert_eq!(slots[2].targets[0].key(), "app:discord.exe");
        save(&path, &config).unwrap();
        let saved: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        let discord = &saved["profiles"][0]["slots"][2];
        assert!(
            discord.get("target").is_none(),
            "legacy field is not rewritten"
        );
        assert_eq!(discord["targets"][0]["exe"], "discord.exe");
        assert_eq!(discord["volume"], 100);
        assert_eq!(discord["icon"], "none");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn missing_screen_layout_is_now_playing_and_keeps_levels() {
        let dir = scratch_dir();
        let path = dir.join("config.json");
        fs::write(
            &path,
            r##"{
                "version": 1,
                "settings": {"volume_step_percent": 3, "display_brightness": 55, "button_brightness": 4, "dim_after_secs": 60, "screen_off_after_secs": 0},
                "profiles": [{
                    "model": "mix",
                    "slots": [{"label": "MASTER", "target": {"kind": "master"}, "volume": 42, "muted": false, "color": "#112233"}]
                }]
            }"##,
        )
        .unwrap();
        match load(&path).unwrap() {
            LoadOutcome::Loaded { config, .. } => {
                assert_eq!(config.settings.screen_layout, ScreenLayout::NowPlaying);
                assert!(config.settings.big_picture_path.is_empty());
                let slot = &config.profile(DeviceModel::Mix).slots[0];
                assert_eq!(slot.volume, 42);
                assert!(slot.banner.is_empty());
                assert_eq!(config.settings.display_brightness, 55);
                assert_eq!(config.settings.dim_after_secs, 60);
            }
            other => panic!("unexpected {other:?}"),
        }
        let mut config = AppConfig::default();
        config.settings.screen_layout = ScreenLayout::BigPicture;
        config.settings.big_picture_path = "C:/art/wide.jpg".into();
        config.profile_mut(DeviceModel::Mix).slots[0].banner = "C:/art/col.jpg".into();
        save(&path, &config).unwrap();
        match load(&path).unwrap() {
            LoadOutcome::Loaded { config: loaded, .. } => {
                assert_eq!(loaded.settings.screen_layout, ScreenLayout::BigPicture);
                assert_eq!(loaded.settings.big_picture_path, "C:/art/wide.jpg");
                assert_eq!(
                    loaded.profile(DeviceModel::Mix).slots[0].banner,
                    "C:/art/col.jpg"
                );
            }
            other => panic!("unexpected {other:?}"),
        }
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn classic_layout_loads_as_now_playing_without_resetting_settings() {
        let dir = scratch_dir();
        let path = dir.join("config.json");
        fs::write(
            &path,
            r##"{
                "version": 1,
                "active_model": "mix",
                "settings": {
                    "start_on_login": true,
                    "volume_step_percent": 3,
                    "display_brightness": 55,
                    "button_brightness": 4,
                    "dim_after_secs": 60,
                    "screen_off_after_secs": 300,
                    "last_icon_dir": "C:/Users/me/Pictures",
                    "screen_layout": "classic",
                    "big_picture_path": "C:/art/wide.jpg"
                },
                "profiles": [{
                    "model": "mix",
                    "slots": [{
                        "label": "MASTER",
                        "target": {"kind": "master"},
                        "volume": 42,
                        "muted": true,
                        "color": "#112233",
                        "icon": "discord",
                        "banner": "C:/art/col.jpg"
                    }]
                }]
            }"##,
        )
        .unwrap();
        let config = match load(&path).unwrap() {
            LoadOutcome::Loaded { config, .. } => config,
            other => panic!("classic layout should load, got {other:?}"),
        };
        assert_eq!(config.settings.screen_layout, ScreenLayout::NowPlaying);
        assert!(config.settings.start_on_login);
        assert_eq!(config.settings.volume_step_percent, 3);
        assert_eq!(config.settings.display_brightness, 55);
        assert_eq!(config.settings.button_brightness, 4);
        assert_eq!(config.settings.dim_after_secs, 60);
        assert_eq!(config.settings.screen_off_after_secs, 300);
        assert_eq!(config.settings.last_icon_dir, "C:/Users/me/Pictures");
        assert_eq!(config.settings.big_picture_path, "C:/art/wide.jpg");
        let slot = &config.profile(DeviceModel::Mix).slots[0];
        assert_eq!(slot.volume, 42);
        assert!(slot.muted);
        assert_eq!(slot.color, "#112233");
        assert_eq!(slot.icon, "none");
        assert_eq!(slot.banner, "C:/art/col.jpg");
        assert_eq!(slot.label, "MASTER");
        save(&path, &config).unwrap();
        let saved: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(saved["settings"]["screen_layout"], "now_playing");
        assert_eq!(saved["settings"]["display_brightness"], 55);
        assert_eq!(saved["profiles"][0]["slots"][0]["volume"], 42);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn builtin_icon_names_load_as_none_and_keep_the_rest() {
        let dir = scratch_dir();
        let path = dir.join("config.json");
        fs::write(
            &path,
            r##"{
                "version": 1,
                "active_model": "mix_create",
                "settings": {
                    "start_on_login": true,
                    "volume_step_percent": 4,
                    "display_brightness": 33,
                    "button_brightness": 9,
                    "dim_after_secs": 30,
                    "screen_off_after_secs": 600,
                    "screen_layout": "banner"
                },
                "profiles": [{
                    "model": "mix_create",
                    "slots": [
                        {"label": "Chat", "volume": 15, "muted": true, "color": "#112233", "icon": "discord", "banner": "C:/art/a.jpg", "targets": [{"kind": "application", "exe": "discord.exe", "name": "Discord"}]},
                        {"label": "Music", "volume": 61, "muted": false, "color": "#3dba6e", "icon": "spotify"},
                        {"label": "Face", "volume": 7, "muted": false, "color": "#aa3344", "icon": "red_portrait"},
                        {"label": "Mine", "volume": 88, "muted": false, "color": "#445566", "icon": "file:C:/icons/mine.png"}
                    ]
                }]
            }"##,
        )
        .unwrap();
        let config = match load(&path).unwrap() {
            LoadOutcome::Loaded { config, repaired } => {
                assert!(repaired);
                config
            }
            other => panic!("built-in icon names should load, got {other:?}"),
        };
        assert!(config.settings.start_on_login);
        assert_eq!(config.settings.volume_step_percent, 4);
        assert_eq!(config.settings.display_brightness, 33);
        assert_eq!(config.settings.dim_after_secs, 30);
        assert_eq!(config.settings.screen_off_after_secs, 600);
        assert_eq!(config.settings.screen_layout, ScreenLayout::Banner);
        assert_eq!(config.active_model, DeviceModel::MixCreate);
        let slots = &config.profile(DeviceModel::MixCreate).slots;
        assert_eq!(slots[0].icon, "none");
        assert_eq!(slots[0].volume, 15);
        assert!(slots[0].muted);
        assert_eq!(slots[0].color, "#112233");
        assert_eq!(slots[0].banner, "C:/art/a.jpg");
        assert_eq!(slots[0].label, "Chat");
        assert_eq!(slots[0].targets[0].key(), "app:discord.exe");
        assert_eq!(slots[1].icon, "none");
        assert_eq!(slots[1].volume, 61);
        assert_eq!(slots[2].icon, "none");
        assert_eq!(slots[2].volume, 7);
        assert_eq!(slots[3].icon, "file:C:/icons/mine.png");
        assert_eq!(slots[3].volume, 88);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn never_dim_and_never_off_are_valid() {
        let mut config = AppConfig::default();
        config.settings.dim_after_secs = 0;
        config.settings.screen_off_after_secs = 0;
        assert!(!normalize(&mut config));
        assert_eq!(config.settings.dim_after_secs, 0);
        assert_eq!(config.settings.screen_off_after_secs, 0);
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
