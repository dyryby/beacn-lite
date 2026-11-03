//! Spotify track line from the Windows media session.
//!
//! This uses the system "now playing" info. It does not log into Spotify
//! and does not need an API key. Other systems report that nothing is playing.

/// Text for the hardware strip. Empty, and the words "Nothing playing",
/// mean the strip stays off so the dials look like the plain layout.
pub fn media_line(line: &str) -> Option<&str> {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("nothing playing") {
        None
    } else {
        Some(trimmed)
    }
}

/// Join artist and title the way the hardware screen shows them.
pub fn format_track(artist: &str, title: &str) -> String {
    let artist = artist.trim();
    let title = title.trim();
    match (artist.is_empty(), title.is_empty()) {
        (true, true) => "Nothing playing".to_string(),
        (true, false) => title.to_string(),
        (false, true) => artist.to_string(),
        (false, false) => format!("{artist} — {title}"),
    }
}

pub fn spotify_line() -> String {
    #[cfg(windows)]
    {
        match spotify_line_windows() {
            Ok(line) => line,
            Err(err) => {
                log::debug!("spotify media session: {err}");
                "Nothing playing".to_string()
            }
        }
    }
    #[cfg(not(windows))]
    {
        "Nothing playing".to_string()
    }
}

#[cfg(windows)]
fn spotify_line_windows() -> Result<String, String> {
    use windows::Media::Control::{
        GlobalSystemMediaTransportControlsSessionManager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus,
    };

    let manager = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
        .map_err(|err| err.to_string())?
        .get()
        .map_err(|err| err.to_string())?;
    let sessions = manager.GetSessions().map_err(|err| err.to_string())?;
    let count = sessions.Size().unwrap_or(0);
    for index in 0..count {
        let session = sessions.GetAt(index).map_err(|err| err.to_string())?;
        let id = session
            .SourceAppUserModelId()
            .map(|value| value.to_string())
            .unwrap_or_default();
        if !id.to_ascii_lowercase().contains("spotify") {
            continue;
        }
        let playing = session
            .GetPlaybackInfo()
            .ok()
            .and_then(|info| info.PlaybackStatus().ok())
            == Some(GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing);
        if !playing {
            continue;
        }
        let props = session
            .TryGetMediaPropertiesAsync()
            .map_err(|err| err.to_string())?
            .get()
            .map_err(|err| err.to_string())?;
        let title = props
            .Title()
            .map(|value| value.to_string())
            .unwrap_or_default();
        let artist = props
            .Artist()
            .map(|value| value.to_string())
            .unwrap_or_default();
        return Ok(format_track(&artist, &title));
    }
    Ok("Nothing playing".to_string())
}

#[cfg(test)]
mod tests {
    use super::{format_track, media_line};

    #[test]
    fn idle_line_does_not_draw_a_strip() {
        assert_eq!(media_line(""), None);
        assert_eq!(media_line("  Nothing playing  "), None);
        assert_eq!(media_line("Adele — Hello"), Some("Adele — Hello"));
    }

    #[test]
    fn track_line_skips_blank_halves() {
        assert_eq!(format_track("Adele", "Hello"), "Adele — Hello");
        assert_eq!(format_track("", "Hello"), "Hello");
        assert_eq!(format_track("Adele", "  "), "Adele");
        assert_eq!(format_track(" ", ""), "Nothing playing");
    }
}
