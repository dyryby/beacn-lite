//! Audio targets. Windows uses WASAPI. Other platforms keep the same trait
//! so the mixer logic can run, but they do not change system volume.

use crate::config::SlotTarget;
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveSession {
    pub target: SlotTarget,
    /// Stable id for this playback session. Used to notice new sessions.
    pub instance_id: String,
    pub volume: u8,
    pub muted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApplyCall {
    pub target: SlotTarget,
    pub volume: u8,
    pub muted: bool,
}

pub trait AudioBackend: Send {
    fn list_sessions(&mut self) -> Result<Vec<LiveSession>, AudioError>;
    fn apply(&mut self, target: &SlotTarget, volume: u8, muted: bool) -> Result<(), AudioError>;
}

#[derive(Debug, thiserror::Error)]
pub enum AudioError {
    #[error("{0}")]
    Message(String),
}

impl AudioError {
    pub fn new(message: impl Into<String>) -> Self {
        Self::Message(message.into())
    }
}

impl fmt::Display for LiveSession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} {}%{}",
            self.target.menu_label(),
            self.volume,
            if self.muted { " muted" } else { "" }
        )
    }
}

/// Backend used by tests and by `--demo`.
#[derive(Debug, Default)]
pub struct MockAudio {
    pub sessions: Vec<LiveSession>,
    pub calls: Vec<ApplyCall>,
    fail_next: bool,
}

impl MockAudio {
    pub fn demo() -> Self {
        Self {
            sessions: vec![
                LiveSession {
                    target: SlotTarget::Master,
                    instance_id: "master".into(),
                    volume: 80,
                    muted: false,
                },
                LiveSession {
                    target: SlotTarget::Device {
                        id: "speakers".into(),
                        name: "Speakers".into(),
                    },
                    instance_id: "dev:speakers".into(),
                    volume: 70,
                    muted: false,
                },
                LiveSession {
                    target: SlotTarget::Device {
                        id: "headphones".into(),
                        name: "Headphones".into(),
                    },
                    instance_id: "dev:headphones".into(),
                    volume: 40,
                    muted: false,
                },
                LiveSession {
                    target: SlotTarget::Application {
                        exe: "chrome.exe".into(),
                        name: "Google Chrome".into(),
                    },
                    instance_id: "app:chrome:1".into(),
                    volume: 50,
                    muted: false,
                },
                LiveSession {
                    target: SlotTarget::Application {
                        exe: "discord.exe".into(),
                        name: "Discord".into(),
                    },
                    instance_id: "app:discord:1".into(),
                    volume: 60,
                    muted: false,
                },
                LiveSession {
                    target: SlotTarget::Application {
                        exe: "spotify.exe".into(),
                        name: "Spotify".into(),
                    },
                    instance_id: "app:spotify:1".into(),
                    volume: 35,
                    muted: false,
                },
            ],
            calls: Vec::new(),
            fail_next: false,
        }
    }

    pub fn fail_next(&mut self) {
        self.fail_next = true;
    }
}

impl AudioBackend for MockAudio {
    fn list_sessions(&mut self) -> Result<Vec<LiveSession>, AudioError> {
        if self.fail_next {
            self.fail_next = false;
            return Err(AudioError::new("mock audio is offline"));
        }
        Ok(self.sessions.clone())
    }

    fn apply(&mut self, target: &SlotTarget, volume: u8, muted: bool) -> Result<(), AudioError> {
        if matches!(target, SlotTarget::Unassigned) {
            return Ok(());
        }
        if self.fail_next {
            self.fail_next = false;
            return Err(AudioError::new("mock apply failed"));
        }
        self.calls.push(ApplyCall {
            target: target.clone(),
            volume,
            muted,
        });
        for session in &mut self.sessions {
            if targets_match(&session.target, target) {
                session.volume = volume;
                session.muted = muted;
            }
        }
        Ok(())
    }
}

pub fn targets_match(live: &SlotTarget, wanted: &SlotTarget) -> bool {
    match (live, wanted) {
        (SlotTarget::Master, SlotTarget::Master) => true,
        (SlotTarget::Device { id: a, .. }, SlotTarget::Device { id: b, .. }) => {
            a.eq_ignore_ascii_case(b)
        }
        (SlotTarget::Application { exe: a, .. }, SlotTarget::Application { exe: b, .. }) => {
            exe_names_match(a, b)
        }
        _ => false,
    }
}

pub fn exe_names_match(a: &str, b: &str) -> bool {
    let a = file_name(a);
    let b = file_name(b);
    a.eq_ignore_ascii_case(b)
}

fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// Placeholder used when this build cannot change OS volume.
pub struct UnavailableAudio {
    pub reason: String,
}

impl AudioBackend for UnavailableAudio {
    fn list_sessions(&mut self) -> Result<Vec<LiveSession>, AudioError> {
        Err(AudioError::new(self.reason.clone()))
    }

    fn apply(&mut self, _target: &SlotTarget, _volume: u8, _muted: bool) -> Result<(), AudioError> {
        Err(AudioError::new(self.reason.clone()))
    }
}

#[cfg(windows)]
#[path = "audio_win.rs"]
mod audio_win;

#[cfg(windows)]
pub fn system_backend() -> Result<Box<dyn AudioBackend>, AudioError> {
    Ok(Box::new(audio_win::WasapiAudio::open()?))
}

#[cfg(not(windows))]
pub fn system_backend() -> Result<Box<dyn AudioBackend>, AudioError> {
    Err(AudioError::new(
        "Per-application and device volume uses WASAPI and ships in the Windows build. \
         Assignments can still be edited and saved here; run the Windows build to apply them.",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mock_apply_updates_matching_sessions_only() {
        let mut audio = MockAudio::demo();
        audio
            .apply(
                &SlotTarget::Application {
                    exe: "CHROME.EXE".into(),
                    name: String::new(),
                },
                12,
                true,
            )
            .unwrap();
        let chrome = audio
            .sessions
            .iter()
            .find(
                |s| matches!(&s.target, SlotTarget::Application { exe, .. } if exe == "chrome.exe"),
            )
            .unwrap();
        assert_eq!(chrome.volume, 12);
        assert!(chrome.muted);
        let discord = audio
            .sessions
            .iter()
            .find(|s| matches!(&s.target, SlotTarget::Application { exe, .. } if exe == "discord.exe"))
            .unwrap();
        assert_eq!(discord.volume, 60);
        assert_eq!(audio.calls.len(), 1);
    }

    #[test]
    fn exe_match_ignores_path_and_case() {
        assert!(exe_names_match(
            r"C:\Program Files\Discord\Discord.exe",
            "discord.EXE"
        ));
        assert!(!exe_names_match("chrome.exe", "spotify.exe"));
    }
}
