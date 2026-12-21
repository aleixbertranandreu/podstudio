//! Windows Core Audio (WASAPI) master volume, mute, and microphone endpoint control.

use podstudio_core::AudioStatus;

#[cfg(windows)]
pub fn get_default_audio_status() -> AudioStatus {
    use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
    use windows::Win32::Media::Audio::{
        eConsole, eRender, IMMDeviceEnumerator, MMDeviceEnumerator,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED,
    };

    let mut st = AudioStatus {
        active_profile: "aac".into(),
        available_profiles: vec!["aac".into(), "headset-head-unit".into()],
        is_default_sink: true,
        ..Default::default()
    };

    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        if let Ok(en) = CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL) {
            if let Ok(dev) = en.GetDefaultAudioEndpoint(eRender, eConsole) {
                if let Ok(vol) = dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) {
                    if let Ok(scalar) = vol.GetMasterVolumeLevelScalar() {
                        st.volume_pct = (scalar * 100.0).round().clamp(0.0, 100.0) as u8;
                    }
                    if let Ok(muted) = vol.GetMute() {
                        st.muted = muted.as_bool();
                    }
                }
            }
        }
    }
    st
}

#[cfg(not(windows))]
pub fn get_default_audio_status() -> AudioStatus {
    AudioStatus::default()
}

#[cfg(windows)]
pub fn set_master_volume(pct: u8) -> bool {
    use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
    use windows::Win32::Media::Audio::{
        eConsole, eRender, IMMDeviceEnumerator, MMDeviceEnumerator,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED,
    };

    let scalar = (pct.min(100) as f32) / 100.0;
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        if let Ok(en) = CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL) {
            if let Ok(dev) = en.GetDefaultAudioEndpoint(eRender, eConsole) {
                if let Ok(vol) = dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) {
                    return vol.SetMasterVolumeLevelScalar(scalar, std::ptr::null()).is_ok();
                }
            }
        }
    }
    false
}

#[cfg(not(windows))]
pub fn set_master_volume(_pct: u8) -> bool {
    false
}

#[cfg(windows)]
pub fn toggle_master_mute() -> bool {
    use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
    use windows::Win32::Media::Audio::{
        eConsole, eRender, IMMDeviceEnumerator, MMDeviceEnumerator,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED,
    };

    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        if let Ok(en) = CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL) {
            if let Ok(dev) = en.GetDefaultAudioEndpoint(eRender, eConsole) {
                if let Ok(vol) = dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) {
                    if let Ok(cur) = vol.GetMute() {
                        return vol.SetMute(!cur.as_bool(), std::ptr::null()).is_ok();
                    }
                }
            }
        }
    }
    false
}

#[cfg(not(windows))]
pub fn toggle_master_mute() -> bool {
    false
}
