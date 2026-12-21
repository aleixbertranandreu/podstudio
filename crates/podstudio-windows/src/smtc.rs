//! Windows GlobalSystemMediaTransportControls (SMTC) auto-pause/resume on ear removal.

#[cfg(windows)]
pub fn pause_active_media() -> bool {
    use windows::Media::Control::{
        GlobalSystemMediaTransportControlsSessionManager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus,
    };

    let Ok(op) = GlobalSystemMediaTransportControlsSessionManager::RequestAsync() else {
        return false;
    };
    let Ok(mgr) = op.get() else {
        return false;
    };
    let Ok(session) = mgr.GetCurrentSession() else {
        return false;
    };
    if let Ok(info) = session.GetPlaybackInfo() {
        if info.PlaybackStatus().ok()
            == Some(GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing)
        {
            if let Ok(p) = session.TryPauseAsync() {
                return p.get().unwrap_or(false);
            }
        }
    }
    false
}

#[cfg(windows)]
pub fn resume_active_media() -> bool {
    use windows::Media::Control::GlobalSystemMediaTransportControlsSessionManager;
    let Ok(op) = GlobalSystemMediaTransportControlsSessionManager::RequestAsync() else {
        return false;
    };
    let Ok(mgr) = op.get() else {
        return false;
    };
    let Ok(session) = mgr.GetCurrentSession() else {
        return false;
    };
    session
        .TryPlayAsync()
        .ok()
        .and_then(|op| op.get().ok())
        .unwrap_or(false)
}

#[cfg(not(windows))]
pub fn pause_active_media() -> bool {
    false
}

#[cfg(not(windows))]
pub fn resume_active_media() -> bool {
    false
}
