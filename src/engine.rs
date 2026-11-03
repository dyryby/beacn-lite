//! Glue between saved assignments, dial events, and an audio backend.
//!
//! The engine is the source of truth for levels. Hardware and the window
//! both call into it. It does not know whether a dial event came from USB
//! or from the on-screen simulator.

use crate::audio::{targets_match, AudioBackend, AudioError, LiveSession};
use crate::config::{self, AppConfig, LoadOutcome, Slot, SlotTarget};
use crate::mapping::{self, MapEffect, MixerSlot, MixerState};
use crate::protocol::{DeviceModel, DialId, InputEvent, LedId, Rgba};
use crate::usb::ConnectedDevice;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Startup {
    /// First run or a quarantined file: copy live levels so we don't jump
    /// the user's current volume, then save.
    Adopt,
    /// A real config exists: push the saved levels back onto Windows.
    Push,
    Done,
}

pub struct Engine {
    pub config: AppConfig,
    path: PathBuf,
    audio: Box<dyn AudioBackend>,
    pub model: DeviceModel,
    pub page: usize,
    pub device: Option<ConnectedDevice>,
    pub audio_error: Option<String>,
    pub link_note: Option<String>,
    pub config_note: Option<String>,
    pub sessions: Vec<LiveSession>,
    /// Per-dial note about a custom icon. `true` means the text is an error.
    pub icon_notes: HashMap<usize, (bool, String)>,
    read_only: bool,
    startup: Startup,
    applied: HashSet<(String, u8, bool)>,
}

impl Engine {
    pub fn open(path: &Path, audio: Box<dyn AudioBackend>) -> Result<Self, String> {
        let (config, startup, note, read_only) = match config::load(path).map_err(|err| err.to_string())? {
            LoadOutcome::Missing(config) => (config, Startup::Adopt, None, false),
            LoadOutcome::Loaded { config, repaired } => {
                let note = repaired.then(|| {
                    "Your saved dials were kept. A few fields were updated for this version (icons, grouped apps, or a value that was out of range).".to_string()
                });
                (config, Startup::Push, note, false)
            }
            LoadOutcome::Recovered {
                config,
                quarantined,
                reason,
            } => (
                config,
                Startup::Adopt,
                Some(format!(
                    "The config file was unreadable ({reason}). It was moved to {} and replaced with defaults. Current system levels were kept.",
                    quarantined.display()
                )),
                false,
            ),
            LoadOutcome::TooNew { found } => (
                AppConfig::default(),
                Startup::Done,
                Some(format!(
                    "Config version {found} is newer than this build. Nothing will be overwritten. Update Beacn Lite, or move the file aside."
                )),
                true,
            ),
        };
        let model = config.active_model;
        let mut engine = Self {
            config,
            path: path.to_path_buf(),
            audio,
            model,
            page: 0,
            device: None,
            audio_error: None,
            link_note: None,
            config_note: note,
            sessions: Vec::new(),
            icon_notes: HashMap::new(),
            read_only,
            startup,
            applied: HashSet::new(),
        };
        if matches!(engine.startup, Startup::Push) && engine.config_note.is_some() {
            engine.persist();
        }
        Ok(engine)
    }

    pub fn config_path(&self) -> &Path {
        &self.path
    }

    pub fn read_only(&self) -> bool {
        self.read_only
    }

    pub fn slots(&self) -> &[Slot] {
        &self.config.profile(self.model).slots
    }

    pub fn page_count(&self) -> usize {
        let len = self.slots().len();
        if len == 0 {
            1
        } else {
            len.div_ceil(4)
        }
    }

    pub fn set_model(&mut self, model: DeviceModel) {
        if self.device.is_some() {
            return;
        }
        self.remember_model(model);
        self.page = 0;
        self.applied.clear();
        self.startup = if self.startup == Startup::Done {
            Startup::Push
        } else {
            self.startup
        };
    }

    pub fn attach_device(&mut self, device: ConnectedDevice) {
        let model_changed = self.model != device.model;
        self.remember_model(device.model);
        self.device = Some(device);
        if model_changed {
            self.page = 0;
            self.applied.clear();
            if self.startup == Startup::Done {
                self.startup = Startup::Push;
            }
        }
    }

    pub fn detach_device(&mut self) {
        self.device = None;
    }

    pub fn handle_inputs(&mut self, events: &[InputEvent]) {
        let mut state = self.mixer_state();
        let mut dirty = Vec::new();
        let mut page_changed = false;
        for event in events {
            for effect in mapping::apply_event(&mut state, *event) {
                match effect {
                    MapEffect::SlotChanged { slot } => dirty.push(slot),
                    MapEffect::PageChanged { page } => {
                        self.page = page;
                        page_changed = true;
                    }
                }
            }
        }
        self.write_back(&state);
        if page_changed {
            self.clamp_page();
        }
        dirty.sort_unstable();
        dirty.dedup();
        let changed = !dirty.is_empty();
        for index in dirty {
            self.push_slot(index);
        }
        if changed {
            self.persist();
        }
    }

    pub fn set_label(&mut self, index: usize, label: String) {
        let label: String = label.trim().chars().take(24).collect();
        if label.is_empty() {
            return;
        }
        if let Some(slot) = self.slot_mut(index) {
            slot.label = label;
        }
        self.persist();
    }

    pub fn set_color(&mut self, index: usize, color: String) {
        let color = config::normalize_color(&color);
        if let Some(slot) = self.slot_mut(index) {
            slot.color = color;
        }
        self.persist();
    }

    pub fn set_volume(&mut self, index: usize, volume: u8) {
        let volume = volume.min(100);
        if let Some(slot) = self.slot_mut(index) {
            slot.volume = volume;
        }
        self.push_slot(index);
        self.persist();
    }

    pub fn set_muted(&mut self, index: usize, muted: bool) {
        if let Some(slot) = self.slot_mut(index) {
            slot.muted = muted;
        }
        self.push_slot(index);
        self.persist();
    }

    /// Replace every app on this dial with one target.
    ///
    /// An empty/unassigned target clears the dial. A real target becomes the
    /// only member. If that app is playing, the dial adopts its current level.
    pub fn set_target(&mut self, index: usize, target: SlotTarget) {
        if let Some(slot) = self.slot_mut(index) {
            slot.targets.clear();
        }
        if matches!(target, SlotTarget::Unassigned) {
            self.persist();
            return;
        }
        self.add_target(index, target);
    }

    /// Add an app or device to this dial.
    ///
    /// The dial has one level. The first member adopts that app's live level
    /// when we can see it. Later members are pulled to the dial's current
    /// level so the group stays together. Apps already on the dial are not
    /// moved until you turn the knob.
    pub fn add_target(&mut self, index: usize, target: SlotTarget) {
        if matches!(target, SlotTarget::Unassigned) {
            return;
        }
        if let Ok(live) = self.audio.list_sessions() {
            self.sessions = live;
        }
        let sampled = self
            .sessions
            .iter()
            .find(|session| targets_match(&session.target, &target))
            .map(|session| (session.volume, session.muted));
        let already = self
            .slots()
            .get(index)
            .map(|slot| {
                slot.targets
                    .iter()
                    .any(|existing| existing.key() == target.key())
            })
            .unwrap_or(true);
        if already {
            return;
        }
        let empty = self
            .slots()
            .get(index)
            .map(|slot| slot.targets.is_empty())
            .unwrap_or(true);
        if empty {
            if let Some((volume, muted)) = sampled {
                if let Some(slot) = self.slot_mut(index) {
                    slot.volume = volume;
                    slot.muted = muted;
                }
            }
        }
        if let Some(slot) = self.slot_mut(index) {
            if slot.targets.len() >= 8 {
                return;
            }
            if slot.icon == crate::icons::NONE {
                if let Some(guess) = crate::icons::infer_icon(&slot.label, &[target.clone()]) {
                    slot.icon = guess.to_string();
                }
            }
            slot.targets.push(target);
        }
        self.applied.clear();
        self.push_slot(index);
        self.persist();
    }

    pub fn remove_target(&mut self, index: usize, key: &str) {
        if let Some(slot) = self.slot_mut(index) {
            slot.targets.retain(|target| target.key() != key);
        }
        self.applied.clear();
        self.persist();
    }

    pub fn set_icon(&mut self, index: usize, icon: String) {
        let icon = crate::icons::normalize_icon_name(&icon);
        if let Some(slot) = self.slot_mut(index) {
            slot.icon = icon;
        }
        self.icon_notes.remove(&index);
        self.persist();
    }

    /// Copy a user-picked image into the app's icons folder and assign it.
    /// A bad path or unreadable file is reported on the dial and does not
    /// replace an icon that already works.
    pub fn import_icon(&mut self, index: usize, raw: &str) {
        match crate::icons::import_user_icon(raw) {
            Ok(stored) => {
                if let Some(slot) = self.slot_mut(index) {
                    slot.icon = format!("{}{}", crate::icons::FILE_PREFIX, stored.display());
                }
                self.icon_notes.insert(
                    index,
                    (
                        false,
                        "Copied the image into the Beacn Lite icons folder.".into(),
                    ),
                );
                self.persist();
            }
            Err(err) => {
                self.icon_notes.insert(index, (true, err));
            }
        }
    }

    pub fn add_slot(&mut self) {
        let profile = self.config.profile_mut(self.model);
        if profile.slots.len() >= 32 {
            return;
        }
        let n = profile.slots.len() + 1;
        profile.slots.push(Slot {
            label: format!("Slot {n}"),
            targets: Vec::new(),
            volume: 50,
            muted: false,
            color: "#8a8f98".into(),
            icon: crate::icons::NONE.into(),
            banner: String::new(),
        });
        self.persist();
    }

    pub fn remove_last_slot(&mut self) {
        let profile = self.config.profile_mut(self.model);
        if profile.slots.len() <= 1 {
            return;
        }
        profile.slots.pop();
        self.clamp_page();
        self.persist();
    }

    pub fn set_page(&mut self, page: usize) {
        self.page = page;
        self.clamp_page();
    }

    pub fn set_step(&mut self, step: u8) {
        self.config.settings.volume_step_percent = step.clamp(1, 10);
        self.persist();
    }

    pub fn set_display_brightness(&mut self, value: u8) {
        self.config.settings.display_brightness = value.clamp(1, 100);
        self.persist();
    }

    pub fn set_button_brightness(&mut self, value: u8) {
        self.config.settings.button_brightness = value.min(10);
        self.persist();
    }

    pub fn set_dim_after(&mut self, secs: u16) {
        self.config.settings.dim_after_secs = Self::normalize_idle(secs);
        self.persist();
    }

    pub fn set_screen_off_after(&mut self, secs: u16) {
        self.config.settings.screen_off_after_secs = Self::normalize_idle(secs);
        self.persist();
    }

    pub fn set_last_icon_dir(&mut self, dir: &std::path::Path) {
        self.config.settings.last_icon_dir = dir.display().to_string();
        self.persist();
    }

    pub fn set_screen_layout(&mut self, layout: crate::config::ScreenLayout) {
        self.config.settings.screen_layout = layout;
        self.persist();
    }

    pub fn set_big_picture_path(&mut self, path: String) {
        self.config.settings.big_picture_path = path;
        self.persist();
    }

    pub fn set_banner(&mut self, index: usize, path: String) {
        if let Some(slot) = self.slot_mut(index) {
            slot.banner = path;
        }
        self.persist();
    }

    pub fn set_start_on_login(&mut self, enabled: bool) {
        self.config.settings.start_on_login = enabled;
        self.persist();
    }

    /// Apply saved levels, or adopt live ones on a brand new config.
    /// Returns false if the audio backend could not be queried; call again.
    pub fn startup_sync(&mut self) -> bool {
        if self.startup == Startup::Done || self.read_only {
            return true;
        }
        let sessions = match self.audio.list_sessions() {
            Ok(sessions) => sessions,
            Err(err) => {
                self.audio_error = Some(err.to_string());
                return false;
            }
        };
        self.audio_error = None;
        self.sessions = sessions;
        match self.startup {
            Startup::Adopt => {
                for index in 0..self.slots().len() {
                    let Some(target) = self.slots()[index].targets.first().cloned() else {
                        continue;
                    };
                    let sampled = self
                        .sessions
                        .iter()
                        .find(|session| targets_match(&session.target, &target))
                        .map(|session| (session.volume, session.muted));
                    if let Some((volume, muted)) = sampled {
                        if let Some(slot) = self.slot_mut(index) {
                            slot.volume = volume;
                            slot.muted = muted;
                        }
                    }
                }
                self.persist();
            }
            Startup::Push => {
                for index in 0..self.slots().len() {
                    self.push_slot(index);
                }
            }
            Startup::Done => {}
        }
        self.remember_applied();
        self.startup = Startup::Done;
        true
    }

    /// Push saved levels onto sessions we have not touched yet (a game that
    /// just started playing, for example).
    pub fn sync_sessions(&mut self) {
        if self.startup != Startup::Done {
            let _ = self.startup_sync();
            return;
        }
        let sessions = match self.audio.list_sessions() {
            Ok(sessions) => sessions,
            Err(err) => {
                self.audio_error = Some(err.to_string());
                return;
            }
        };
        self.audio_error = None;
        let mut pending_slots = Vec::new();
        for session in &sessions {
            let Some(index) = self.slot_index_for_target(&session.target) else {
                continue;
            };
            let Some(slot) = self.slots().get(index) else {
                continue;
            };
            let stamp = (session.instance_id.clone(), slot.volume, slot.muted);
            if !self.applied.contains(&stamp) && !pending_slots.contains(&index) {
                pending_slots.push(index);
            }
        }
        self.sessions = sessions;
        for index in pending_slots {
            self.push_slot(index);
        }
        self.remember_applied();
    }

    pub fn led_colors(&self) -> Vec<(LedId, Rgba)> {
        DialId::ALL
            .into_iter()
            .map(|dial| {
                let index = self.page * 4 + dial.index();
                let color = match self.slots().get(index) {
                    Some(slot) if slot.muted => Rgba::new(150, 52, 44),
                    Some(slot) if !slot.assigned() => Rgba::new(48, 52, 58),
                    Some(slot) => {
                        let [red, green, blue] = config::parse_color(&slot.color);
                        Rgba::new(red, green, blue)
                    }
                    None => Rgba::new(0, 0, 0),
                };
                (LedId::for_dial(dial), color)
            })
            .collect()
    }

    pub fn duplicate_target(&self, index: usize) -> bool {
        let Some(slot) = self.slots().get(index) else {
            return false;
        };
        if !slot.assigned() {
            return false;
        }
        let keys: Vec<String> = slot.targets.iter().map(SlotTarget::key).collect();
        self.slots().iter().enumerate().any(|(other, candidate)| {
            other != index
                && candidate
                    .targets
                    .iter()
                    .any(|target| keys.iter().any(|key| key == &target.key()))
        })
    }

    fn mixer_state(&self) -> MixerState {
        MixerState {
            slots: self
                .slots()
                .iter()
                .map(|slot| MixerSlot {
                    volume: slot.volume,
                    muted: slot.muted,
                    target: slot
                        .targets
                        .first()
                        .cloned()
                        .unwrap_or(SlotTarget::Unassigned),
                })
                .collect(),
            page: self.page,
            dials_per_page: 4,
            step_percent: self.config.settings.volume_step_percent,
        }
    }

    fn write_back(&mut self, state: &MixerState) {
        let slots = &mut self.config.profile_mut(self.model).slots;
        for (slot, source) in slots.iter_mut().zip(&state.slots) {
            slot.volume = source.volume;
            slot.muted = source.muted;
        }
        self.page = state.page;
    }

    fn push_slot(&mut self, index: usize) {
        let Some(slot) = self.slots().get(index).cloned() else {
            return;
        };
        if slot.targets.is_empty() {
            return;
        }
        let mut failed = false;
        for target in &slot.targets {
            if let Err(err) = self.audio.apply(target, slot.volume, slot.muted) {
                self.note_audio_error(err);
                failed = true;
            }
        }
        if !failed {
            self.audio_error = None;
        }
    }

    fn note_audio_error(&mut self, err: AudioError) {
        self.audio_error = Some(err.to_string());
    }

    fn remember_applied(&mut self) {
        self.applied.clear();
        for session in &self.sessions {
            if let Some(slot) = self.slot_for_target(&session.target) {
                self.applied
                    .insert((session.instance_id.clone(), slot.volume, slot.muted));
            }
        }
    }

    fn slot_for_target(&self, target: &SlotTarget) -> Option<&Slot> {
        self.slots().iter().find(|slot| {
            slot.targets
                .iter()
                .any(|candidate| targets_match(candidate, target))
        })
    }

    fn slot_index_for_target(&self, target: &SlotTarget) -> Option<usize> {
        self.slots().iter().position(|slot| {
            slot.targets
                .iter()
                .any(|candidate| targets_match(candidate, target))
        })
    }

    fn slot_mut(&mut self, index: usize) -> Option<&mut Slot> {
        self.config.profile_mut(self.model).slots.get_mut(index)
    }

    fn normalize_idle(secs: u16) -> u16 {
        if secs == 0 {
            0
        } else {
            secs.clamp(1, 7200)
        }
    }

    fn clamp_page(&mut self) {
        let last = self.page_count().saturating_sub(1);
        if self.page > last {
            self.page = last;
        }
    }

    fn remember_model(&mut self, model: DeviceModel) {
        self.model = model;
        if self.config.active_model != model {
            self.config.active_model = model;
            self.persist();
        }
    }

    fn persist(&mut self) {
        if self.read_only {
            return;
        }
        if let Err(err) = config::save(&self.path, &self.config) {
            self.config_note = Some(format!("Could not save config: {err}"));
            log::error!("config save failed: {err}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::MockAudio;
    use crate::protocol::{ButtonId, ButtonState, DialId};
    use std::fs;
    use std::sync::{Arc, Mutex};
    use std::time::{SystemTime, UNIX_EPOCH};

    struct SharedAudio(Arc<Mutex<MockAudio>>);

    impl AudioBackend for SharedAudio {
        fn list_sessions(&mut self) -> Result<Vec<LiveSession>, AudioError> {
            self.0.lock().unwrap().list_sessions()
        }
        fn apply(
            &mut self,
            target: &SlotTarget,
            volume: u8,
            muted: bool,
        ) -> Result<(), AudioError> {
            self.0.lock().unwrap().apply(target, volume, muted)
        }
    }

    fn fixture(startup_file: Option<&str>) -> (Engine, Arc<Mutex<MockAudio>>, PathBuf) {
        let dir = std::env::temp_dir().join(format!(
            "beacn-lite-engine-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.json");
        if let Some(body) = startup_file {
            fs::write(&path, body).unwrap();
        }
        let mock = Arc::new(Mutex::new(MockAudio::demo()));
        let engine = Engine::open(&path, Box::new(SharedAudio(Arc::clone(&mock)))).unwrap();
        (engine, mock, dir)
    }

    #[test]
    fn dial_pushes_application_volume_and_saves() {
        let (mut engine, mock, dir) = fixture(None);
        assert!(engine.startup_sync());
        engine.set_target(
            1,
            SlotTarget::Application {
                exe: "chrome.exe".into(),
                name: "Google Chrome".into(),
            },
        );
        // Assignment samples the live chrome level (50 in the demo backend).
        assert_eq!(engine.slots()[1].volume, 50);
        engine.handle_inputs(&[InputEvent::Dial {
            dial: DialId::Dial2,
            delta: 3,
        }]);
        assert_eq!(engine.slots()[1].volume, 56);
        let calls = mock.lock().unwrap().calls.clone();
        assert!(calls.iter().any(|call| {
            call.volume == 56
                && matches!(&call.target, SlotTarget::Application { exe, .. } if exe == "chrome.exe")
        }));
        let saved = fs::read_to_string(engine.config_path()).unwrap();
        assert!(saved.contains("chrome.exe"));
        assert!(saved.contains("56"));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn press_toggles_mute_release_does_not_and_unassigned_is_silent() {
        let (mut engine, mock, dir) = fixture(None);
        engine.startup_sync();
        let before = mock.lock().unwrap().calls.len();
        engine.handle_inputs(&[
            InputEvent::Button {
                button: ButtonId::Dial2,
                state: ButtonState::Pressed,
            },
            InputEvent::Button {
                button: ButtonId::Dial2,
                state: ButtonState::Released,
            },
        ]);
        assert!(engine.slots()[1].muted);
        assert_eq!(
            mock.lock().unwrap().calls.len(),
            before,
            "unassigned dial must not touch audio"
        );
        engine.handle_inputs(&[InputEvent::Button {
            button: ButtonId::Dial1,
            state: ButtonState::Pressed,
        }]);
        assert!(engine.slots()[0].muted);
        assert!(mock
            .lock()
            .unwrap()
            .calls
            .iter()
            .any(|call| { call.muted && matches!(call.target, SlotTarget::Master) }));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn saved_config_is_pushed_on_startup_and_new_sessions_follow() {
        let raw = r##"{
            "version": 1,
            "settings": {"volume_step_percent": 2, "display_brightness": 40, "button_brightness": 8, "dim_after_secs": 180, "start_on_login": false},
            "profiles": [
                {"model": "mix", "slots": [
                    {"label": "Chat", "target": {"kind": "application", "exe": "discord.exe", "name": "Discord"}, "volume": 15, "muted": true, "color": "#112233"}
                ]},
                {"model": "mix_create", "slots": [
                    {"label": "System", "target": {"kind": "master"}, "volume": 80, "muted": false, "color": "#d08a3a"}
                ]}
            ]
        }"##;
        let (mut engine, mock, dir) = fixture(Some(raw));
        assert!(engine.startup_sync());
        let calls = mock.lock().unwrap().calls.clone();
        assert!(calls.iter().any(|call| call.volume == 15 && call.muted));

        mock.lock().unwrap().sessions.push(LiveSession {
            target: SlotTarget::Application {
                exe: "discord.exe".into(),
                name: "Discord".into(),
            },
            instance_id: "app:discord:2".into(),
            volume: 90,
            muted: false,
        });
        mock.lock().unwrap().calls.clear();
        engine.sync_sessions();
        assert!(mock
            .lock()
            .unwrap()
            .calls
            .iter()
            .any(|call| { call.volume == 15 && call.muted }));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn fresh_config_adopts_live_master_instead_of_forcing_80() {
        let (mut engine, mock, dir) = fixture(None);
        mock.lock().unwrap().sessions[0].volume = 37;
        assert!(engine.startup_sync());
        assert_eq!(engine.slots()[0].volume, 37);
        assert!(
            mock.lock().unwrap().calls.is_empty(),
            "adopting must not write levels back"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn audio_failure_is_reported_and_does_not_panic() {
        let (mut engine, mock, dir) = fixture(None);
        mock.lock().unwrap().fail_next();
        assert!(!engine.startup_sync());
        assert!(engine.audio_error.as_deref().unwrap().contains("offline"));
        assert!(engine.startup_sync(), "the next attempt should succeed");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn one_dial_moves_and_mutes_every_grouped_app() {
        let (mut engine, mock, dir) = fixture(None);
        mock.lock().unwrap().sessions[0].volume = 40;
        assert!(engine.startup_sync());
        assert_eq!(
            engine.slots()[0].volume,
            40,
            "the dial adopts the first app"
        );
        engine.add_target(
            0,
            SlotTarget::Application {
                exe: "chrome.exe".into(),
                name: "Google Chrome".into(),
            },
        );
        assert_eq!(engine.slots()[0].targets.len(), 2);
        assert_eq!(
            engine.slots()[0].volume,
            40,
            "adding a second app must not jump the dial"
        );
        let calls = mock.lock().unwrap().calls.clone();
        assert!(calls.iter().any(|call| {
            call.volume == 40 && !call.muted && matches!(call.target, SlotTarget::Master)
        }));
        assert!(calls.iter().any(|call| {
            call.volume == 40
                && matches!(&call.target, SlotTarget::Application { exe, .. } if exe == "chrome.exe")
        }));

        mock.lock().unwrap().calls.clear();
        engine.handle_inputs(&[InputEvent::Dial {
            dial: DialId::Dial1,
            delta: 2,
        }]);
        assert_eq!(engine.slots()[0].volume, 44);
        let calls = mock.lock().unwrap().calls.clone();
        assert!(
            calls
                .iter()
                .filter(|call| call.volume == 44 && !call.muted)
                .count()
                >= 2,
            "the turn must reach every target in the group: {calls:?}"
        );

        mock.lock().unwrap().calls.clear();
        engine.handle_inputs(&[InputEvent::Button {
            button: ButtonId::Dial1,
            state: ButtonState::Pressed,
        }]);
        let calls = mock.lock().unwrap().calls.clone();
        assert!(
            calls
                .iter()
                .filter(|call| call.muted && call.volume == 44)
                .count()
                >= 2,
            "mute must cover the whole group: {calls:?}"
        );

        engine.remove_target(0, "app:chrome.exe");
        assert_eq!(engine.slots()[0].targets.len(), 1);
        assert!(matches!(engine.slots()[0].targets[0], SlotTarget::Master));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn newer_config_is_not_overwritten() {
        let (mut engine, _mock, dir) =
            fixture(Some(r#"{"version": 4, "settings": {}, "profiles": []}"#));
        engine.set_volume(0, 10);
        let body = fs::read_to_string(engine.config_path()).unwrap();
        assert!(body.contains("\"version\": 4"));
        assert!(engine.read_only());
        let _ = fs::remove_dir_all(dir);
    }
}
