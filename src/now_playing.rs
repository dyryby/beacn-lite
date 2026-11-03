//! Track line from the Windows media session (SMTC).
//!
//! This uses the system "now playing" info for whichever app is playing.
//! It does not log into Spotify and does not need an API key. Other systems
//! report that nothing is playing.

/// A real track title, if `line` has one. Empty and "Nothing playing" are the
/// idle caption: the bar still draws, with a dim note and that placeholder.
pub fn media_line(line: &str) -> Option<&str> {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("nothing playing") {
        None
    } else {
        Some(trimmed)
    }
}

/// Join artist and title the way the hardware screen shows them.
/// The separator is ASCII, and characters the pixel font cannot draw are gone.
pub fn format_track(artist: &str, title: &str) -> String {
    let artist = crate::display::panel_text(artist);
    let title = crate::display::panel_text(title);
    match (artist.is_empty(), title.is_empty()) {
        (true, true) => "Nothing playing".to_string(),
        (true, false) => title,
        (false, true) => artist,
        (false, false) => format!("{artist} - {title}"),
    }
}

/// One media session, already read off the system. `current` is the session
/// Windows treats as the one the user is controlling.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaSnap {
    pub playing: bool,
    pub current: bool,
    pub artist: String,
    pub title: String,
}

/// The line to draw. The current playing session wins. Otherwise the first
/// session that is actually playing. Paused and empty sessions stay hidden.
pub fn pick_playing_line(sessions: &[MediaSnap]) -> Option<String> {
    let chosen = sessions
        .iter()
        .find(|session| session.current && session.playing)
        .or_else(|| sessions.iter().find(|session| session.playing))?;
    let line = format_track(&chosen.artist, &chosen.title);
    media_line(&line).map(str::to_string)
}

/// Poll Windows media info. `Ok("Nothing playing")` is the idle caption.
/// `Err` means the poll failed; the caller should keep the line it already has.
pub fn playing_line() -> Result<String, String> {
    #[cfg(windows)]
    {
        playing_line_windows()
    }
    #[cfg(not(windows))]
    {
        Ok("Nothing playing".to_string())
    }
}

#[cfg(windows)]
fn playing_line_windows() -> Result<String, String> {
    use windows::Media::Control::{
        GlobalSystemMediaTransportControlsSession,
        GlobalSystemMediaTransportControlsSessionManager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus,
    };

    let manager = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
        .map_err(|err| err.to_string())?
        .get()
        .map_err(|err| err.to_string())?;

    let mut snaps = Vec::new();
    if let Ok(session) = manager.GetCurrentSession() {
        snaps.push(snap_session(&session, true));
    }
    if let Ok(sessions) = manager.GetSessions() {
        let count = sessions.Size().unwrap_or(0);
        for index in 0..count {
            if let Ok(session) = sessions.GetAt(index) {
                snaps.push(snap_session(&session, false));
            }
        }
    }

    fn snap_session(
        session: &GlobalSystemMediaTransportControlsSession,
        current: bool,
    ) -> MediaSnap {
        let playing = session
            .GetPlaybackInfo()
            .ok()
            .and_then(|info| info.PlaybackStatus().ok())
            == Some(GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing);
        let (artist, title) = session
            .TryGetMediaPropertiesAsync()
            .ok()
            .and_then(|op| op.get().ok())
            .map(|props| {
                let title = props
                    .Title()
                    .map(|value| value.to_string())
                    .unwrap_or_default();
                let artist = props
                    .Artist()
                    .map(|value| value.to_string())
                    .unwrap_or_default();
                (artist, title)
            })
            .unwrap_or_default();
        MediaSnap {
            playing,
            current,
            artist,
            title,
        }
    }

    Ok(pick_playing_line(&snaps).unwrap_or_else(|| "Nothing playing".to_string()))
}

#[cfg(test)]
mod tests {
    use super::{format_track, media_line, pick_playing_line, MediaSnap};

    #[test]
    fn any_playing_session_is_shown_and_paused_is_hidden() {
        let paused = MediaSnap {
            playing: false,
            current: true,
            artist: "Adele".into(),
            title: "Hello".into(),
        };
        let other = MediaSnap {
            playing: true,
            current: false,
            artist: "Daft Punk".into(),
            title: "Veridis Quo".into(),
        };
        assert_eq!(pick_playing_line(&[paused.clone()]), None);
        assert_eq!(
            pick_playing_line(&[paused.clone(), other.clone()]).as_deref(),
            Some("Daft Punk - Veridis Quo")
        );
        let mut current = other.clone();
        current.current = true;
        current.title = "Instant Crush".into();
        assert_eq!(
            pick_playing_line(&[current, other]).as_deref(),
            Some("Daft Punk - Instant Crush")
        );
        let silent = MediaSnap {
            playing: true,
            current: true,
            artist: "  ".into(),
            title: String::new(),
        };
        assert_eq!(pick_playing_line(&[silent]), None);
    }

    #[test]
    fn idle_line_does_not_draw_a_strip() {
        assert_eq!(media_line(""), None);
        assert_eq!(media_line("  Nothing playing  "), None);
        assert_eq!(media_line("Adele — Hello"), Some("Adele — Hello"));
    }

    #[test]
    fn track_line_skips_blank_halves() {
        assert_eq!(format_track("Adele", "Hello"), "Adele - Hello");
        assert_eq!(format_track("", "Hello"), "Hello");
        assert_eq!(format_track("Adele", "  "), "Adele");
        assert_eq!(format_track(" ", ""), "Nothing playing");
        assert_eq!(
            format_track("THE GOOD HUSBANDS", "COLLIDED\u{2122}\u{2026}"),
            "THE GOOD HUSBANDS - COLLIDED..."
        );
        assert_eq!(
            format_track("Caf\u{e9}", "It\u{2019}s \u{201c}On\u{201d}"),
            "Cafe - It's \"On\""
        );
    }
}
