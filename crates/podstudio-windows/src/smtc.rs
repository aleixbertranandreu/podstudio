//! Windows GlobalSystemMediaTransportControls (SMTC) auto-pause/resume.
//!
//! Tracks exact `SourceAppUserModelId`s paused by PodStudio so only media
//! paused by us is resumed when an earbud goes back in or a mic recording ends.

#[cfg(windows)]
pub fn get_playing_sessions() -> Vec<String> {
    use windows::Media::Control::{
        GlobalSystemMediaTransportControlsSessionManager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus,
    };

    let Ok(op) = GlobalSystemMediaTransportControlsSessionManager::RequestAsync() else {
        return Vec::new();
    };
    let Ok(mgr) = op.get() else {
        return Vec::new();
    };
    let Ok(sessions) = mgr.GetSessions() else {
        return Vec::new();
    };
    let mut playing = Vec::new();
    for session in sessions {
        if let Ok(info) = session.GetPlaybackInfo() {
            if info.PlaybackStatus().ok()
                == Some(GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing)
            {
                if let Ok(id) = session.SourceAppUserModelId() {
                    let s = id.to_string();
                    if !s.is_empty() && !playing.contains(&s) {
                        playing.push(s);
                    }
                }
            }
        }
    }
    playing
}

#[cfg(not(windows))]
pub fn get_playing_sessions() -> Vec<String> {
    Vec::new()
}

/// Pauses every currently playing SMTC session and returns their app IDs.
#[cfg(windows)]
pub fn pause_playing_sessions() -> Vec<String> {
    use windows::Media::Control::{
        GlobalSystemMediaTransportControlsSessionManager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus,
    };

    let Ok(op) = GlobalSystemMediaTransportControlsSessionManager::RequestAsync() else {
        return Vec::new();
    };
    let Ok(mgr) = op.get() else {
        return Vec::new();
    };
    let Ok(sessions) = mgr.GetSessions() else {
        return Vec::new();
    };
    let mut paused = Vec::new();
    for session in sessions {
        let is_playing = session
            .GetPlaybackInfo()
            .ok()
            .and_then(|i| i.PlaybackStatus().ok())
            == Some(GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing);
        if !is_playing {
            continue;
        }
        let Ok(id) = session.SourceAppUserModelId() else {
            continue;
        };
        if session
            .TryPauseAsync()
            .ok()
            .and_then(|p| p.get().ok())
            .unwrap_or(false)
        {
            paused.push(id.to_string());
        }
    }
    paused
}

#[cfg(not(windows))]
pub fn pause_playing_sessions() -> Vec<String> {
    Vec::new()
}

/// Resumes only the sessions previously paused by PodStudio.
#[cfg(windows)]
pub fn resume_sessions(ids: &[String]) -> bool {
    use windows::Media::Control::GlobalSystemMediaTransportControlsSessionManager;

    if ids.is_empty() {
        return false;
    }
    let Ok(op) = GlobalSystemMediaTransportControlsSessionManager::RequestAsync() else {
        return false;
    };
    let Ok(mgr) = op.get() else {
        return false;
    };
    let Ok(sessions) = mgr.GetSessions() else {
        return false;
    };
    let mut any = false;
    for session in sessions {
        let Ok(id) = session.SourceAppUserModelId() else {
            continue;
        };
        if ids.iter().any(|wanted| wanted == &id.to_string())
            && session
                .TryPlayAsync()
                .ok()
                .and_then(|op| op.get().ok())
                .unwrap_or(false)
        {
            any = true;
        }
    }
    any
}

#[cfg(not(windows))]
pub fn resume_sessions(_ids: &[String]) -> bool {
    false
}
