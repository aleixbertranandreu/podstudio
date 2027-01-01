//! Complete Windows Core Audio (WASAPI) backend:
//! - Endpoint-specific volume, mute & default-device status matched to the active Bluetooth MAC
//! - Default render & capture switching via COM `IPolicyConfig` (This device <-> AirPods mic)
//! - Active microphone session detection via `IAudioSessionManager2` (`pause_on_mic`)
//! - Native 3-second WASAPI microphone test (live RMS capture + immediate playback)

use podstudio_core::{AudioStatus, MicTestProgress};

/// Returns true if a Windows PnP instance/device ID or friendly name belongs to `mac` (`AA:BB:CC:DD:EE:FF`).
pub fn matches_mac_in_string(haystack: &str, mac: &str) -> bool {
    let mac_hex: String = mac
        .chars()
        .filter(|c| c.is_ascii_hexdigit())
        .collect::<String>()
        .to_ascii_lowercase();
    if mac_hex.len() != 12 {
        return false;
    }
    haystack.to_ascii_lowercase().contains(&mac_hex)
}

/// Made by Windows' Bluetooth drivers.
#[cfg_attr(not(windows), allow(dead_code))]
fn is_bluetooth(path: &str) -> bool {
    let path = path.to_ascii_lowercase();
    path.contains("bthenum") || path.contains("bthhfenum")
}

#[cfg_attr(not(windows), allow(dead_code))]
fn is_for_calls(path: &str) -> bool {
    path.to_ascii_lowercase().contains("bthhfenum")
}

/// `{2}.\\?\bthhfenum#bthhfpaudio#8&1&0&97#{…}\…` is the device `bthhfenum\bthhfpaudio\8&1&0&97`.
#[cfg_attr(not(windows), allow(dead_code))]
fn instance_id(path: &str) -> Option<String> {
    let (_, path) = path.split_once(r"\\?\")?;
    let parts: Vec<&str> = path.splitn(4, '#').collect();
    (parts.len() == 4).then(|| parts[..3].join(r"\"))
}

#[cfg(windows)]
mod win {
    use super::*;
    use std::ffi::c_void;
    use windows::core::{GUID, HRESULT, PCWSTR};
    use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
    use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
    use windows::Win32::Media::Audio::{
        eCapture, eCommunications, eConsole, eMultimedia, eRender, AudioSessionStateActive,
        EDataFlow, ERole, IAudioCaptureClient, IDeviceTopology, IAudioClient, IAudioRenderClient,
        IAudioSessionManager2, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator,
        AUDCLNT_SHAREMODE_SHARED, DEVICE_STATE, DEVICE_STATE_ACTIVE, DEVICE_STATE_UNPLUGGED,
        WAVEFORMATEX,
    };
    use windows::Win32::Media::KernelStreaming::{
        IKsControl, KSIDENTIFIER, KSIDENTIFIER_0, KSIDENTIFIER_0_0, KSPROPERTY_TYPE_GET,
    };
    use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_ALL, COINIT_MULTITHREADED,
        STGM_READ,
    };
    use windows::Win32::UI::Shell::PropertiesSystem::PROPERTYKEY;

    /// Undocumented but stable Windows Vista/7/10/11 COM `CPolicyConfigClient` / `IPolicyConfig`.
    const CLSID_POLICY_CONFIG: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);
    const IID_POLICY_CONFIG: GUID = GUID::from_u128(0xf8679f50_850a_41cf_9c72_430f290290c8);

    #[repr(C)]
    struct IPolicyConfigVtbl {
        // IUnknown (0..3)
        query_interface: *const c_void,
        add_ref: *const c_void,
        release: unsafe extern "system" fn(*mut c_void) -> u32,
        // IPolicyConfig (3..13)
        _reserved: [*const c_void; 10],
        // Slot 13: SetDefaultEndpoint(PCWSTR wszDeviceId, ERole role)
        set_default_endpoint: unsafe extern "system" fn(*mut c_void, PCWSTR, ERole) -> HRESULT,
    }

    #[repr(C)]
    struct IPolicyConfigRaw {
        vtbl: *const IPolicyConfigVtbl,
    }

    unsafe fn init_com() {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }

    unsafe fn enumerator() -> Option<IMMDeviceEnumerator> {
        init_com();
        CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()
    }

    unsafe fn device_id(dev: &IMMDevice) -> String {
        dev.GetId()
            .ok()
            .map(|pw| {
                let s = pw.to_string().unwrap_or_default();
                CoTaskMemFree(Some(pw.0.cast()));
                s
            })
            .unwrap_or_default()
    }

    unsafe fn device_prop_str(dev: &IMMDevice, key: &PROPERTYKEY) -> String {
        let Ok(store) = dev.OpenPropertyStore(STGM_READ) else {
            return String::new();
        };
        let Ok(prop) = store.GetValue(key) else {
            return String::new();
        };
        if let Ok(pw) = PropVariantToStringAlloc(&prop) {
            let s = pw.to_string().unwrap_or_default();
            CoTaskMemFree(Some(pw.0.cast()));
            return s;
        }
        String::new()
    }

    /// The device an endpoint plays through or records from, as the path of its driver:
    /// `{2}.\\?\bthenum#{0000110b-…}_vid&…#7&…&aabbccddeeff_c00000000#{…}\…`.
    unsafe fn driver_id(dev: &IMMDevice) -> String {
        dev.Activate::<IDeviceTopology>(CLSCTX_ALL, None)
            .and_then(|topology| topology.GetConnector(0))
            .and_then(|connector| connector.GetDeviceIdConnectedTo())
            .map(|pw| {
                let s = pw.to_string().unwrap_or_default();
                CoTaskMemFree(Some(pw.0.cast()));
                s
            })
            .unwrap_or_default()
    }

    /// Whether the device at this path, or the one it hangs from, has this address. The one for
    /// calls doesn't have it itself.
    unsafe fn hangs_from(path: &str, mac: &str) -> bool {
        use windows::Win32::Devices::DeviceAndDriverInstallation::{
            CM_Get_Device_IDW, CM_Get_Parent, CM_Locate_DevNodeW, CM_LOCATE_DEVNODE_NORMAL,
            CR_SUCCESS,
        };
        let Some(instance) = instance_id(path) else { return false };
        let wide: Vec<u16> = instance.encode_utf16().chain([0]).collect();
        let mut node = 0u32;
        if CM_Locate_DevNodeW(&mut node, PCWSTR(wide.as_ptr()), CM_LOCATE_DEVNODE_NORMAL)
            != CR_SUCCESS
        {
            return false;
        }
        for _ in 0..3 {
            let mut buf = [0u16; 400];
            if CM_Get_Device_IDW(node, &mut buf, 0) == CR_SUCCESS {
                let len = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
                if matches_mac_in_string(&String::from_utf16_lossy(&buf[..len]), mac) {
                    return true;
                }
            }
            let mut parent = 0u32;
            if CM_Get_Parent(&mut parent, node, 0) != CR_SUCCESS {
                break;
            }
            node = parent;
        }
        false
    }

    unsafe fn device_matches_headphones(dev: &IMMDevice, mac: &str, name: &str) -> bool {
        let path = driver_id(dev);
        if matches_mac_in_string(&path, mac) || hangs_from(&path, mac) {
            return true;
        }
        // By name only if they're Bluetooth, or there's no telling.
        !name.is_empty()
            && (path.is_empty() || is_bluetooth(&path))
            && device_prop_str(dev, &PKEY_Device_FriendlyName)
                .to_lowercase()
                .contains(&name.to_lowercase())
    }

    /// The output for these headphones, even while they aren't connected.
    pub fn output_of(mac: &str, name: &str) -> String {
        unsafe {
            let Some(en) = enumerator() else { return String::new() };
            let there = DEVICE_STATE(DEVICE_STATE_ACTIVE.0 | DEVICE_STATE_UNPLUGGED.0);
            let all: Vec<_> = enumerate_devices(&en, eRender, there)
                .into_iter()
                .filter(|dev| device_matches_headphones(dev, mac, name))
                .collect();
            let stereo = all.iter().find(|dev| !is_for_calls(&driver_id(dev)));
            stereo.or(all.first()).map(|dev| device_id(dev)).unwrap_or_default()
        }
    }

    /// Asks their audio drivers to connect or disconnect. False if there's nobody to ask.
    unsafe fn ask_drivers(mac: &str, name: &str, connect: bool) -> bool {
        /// `KSPROPSETID_BtAudio`
        const BLUETOOTH_AUDIO: GUID = GUID::from_u128(0x7fa06c40_b8f6_4c7e_8556_e8c33a12e54d);
        const ONESHOT_RECONNECT: u32 = 0;
        const ONESHOT_DISCONNECT: u32 = 1;

        let Some(en) = enumerator() else { return false };
        let there = DEVICE_STATE(DEVICE_STATE_ACTIVE.0 | DEVICE_STATE_UNPLUGGED.0);
        let mut asked = false;
        for flow in [eRender, eCapture] {
            for dev in enumerate_devices(&en, flow, there) {
                if !device_matches_headphones(&dev, mac, name) {
                    continue;
                }
                let wide: Vec<u16> = driver_id(&dev).encode_utf16().chain([0]).collect();
                let control = en
                    .GetDevice(PCWSTR(wide.as_ptr()))
                    .and_then(|driver| driver.Activate::<IKsControl>(CLSCTX_ALL, None));
                let Ok(control) = control else { continue };
                let property = KSIDENTIFIER {
                    Anonymous: KSIDENTIFIER_0 {
                        Anonymous: KSIDENTIFIER_0_0 {
                            Set: BLUETOOTH_AUDIO,
                            Id: if connect { ONESHOT_RECONNECT } else { ONESHOT_DISCONNECT },
                            Flags: KSPROPERTY_TYPE_GET,
                        },
                    },
                };
                let mut bytes = 0u32;
                asked |= control
                    .KsProperty(
                        &property,
                        std::mem::size_of::<KSIDENTIFIER>() as u32,
                        std::ptr::null_mut(),
                        0,
                        &mut bytes,
                    )
                    .is_ok();
            }
        }
        asked
    }

    pub fn ask_to_connect(mac: &str, name: &str) -> bool {
        unsafe { ask_drivers(mac, name, true) }
    }

    pub fn ask_to_disconnect(mac: &str, name: &str) -> bool {
        unsafe { ask_drivers(mac, name, false) }
    }

    unsafe fn read_endpoint_volume(dev: &IMMDevice) -> (u8, bool) {
        let Ok(vol) = dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) else {
            return (0, false);
        };
        let pct = vol
            .GetMasterVolumeLevelScalar()
            .map(|s| (s * 100.0).round().clamp(0.0, 100.0) as u8)
            .unwrap_or(0);
        let muted = vol.GetMute().map(|m| m.as_bool()).unwrap_or(false);
        (pct, muted)
    }

    unsafe fn enumerate_devices(
        en: &IMMDeviceEnumerator,
        flow: EDataFlow,
        state: DEVICE_STATE,
    ) -> Vec<IMMDevice> {
        let Ok(coll) = en.EnumAudioEndpoints(flow, state) else {
            return Vec::new();
        };
        let count = coll.GetCount().unwrap_or(0);
        (0..count).filter_map(|i| coll.Item(i).ok()).collect()
    }

    pub fn get_audio_status(mac: &str, dev_name: &str) -> AudioStatus {
        let mut st = AudioStatus::default();
        unsafe {
            let Some(en) = enumerator() else {
                return st;
            };

            let def_render = en
                .GetDefaultAudioEndpoint(eRender, eConsole)
                .ok()
                .map(|d| device_id(&d))
                .unwrap_or_default();
            let def_capture = en
                .GetDefaultAudioEndpoint(eCapture, eConsole)
                .ok()
                .map(|d| device_id(&d))
                .unwrap_or_default();
            st.default_source = def_capture.clone();

            // Render endpoints: find the AirPods A2DP/HFP output
            let renders = enumerate_devices(&en, eRender, DEVICE_STATE_ACTIVE);
            let mut matched_render: Option<IMMDevice> = None;
            for dev in &renders {
                if !mac.is_empty() && device_matches_headphones(dev, mac, dev_name) {
                    // Older versions of Windows show two: the stereo one is for listening.
                    let is_hf = is_for_calls(&driver_id(dev));
                    if matched_render.is_none() || !is_hf {
                        matched_render = Some(dev.clone());
                        st.active_profile = if is_hf {
                            "headset-head-unit".into()
                        } else {
                            // Windows doesn't say which codec it uses.
                            "a2dp".into()
                        };
                    }
                }
            }

            if let Some(ref dev) = matched_render {
                let id = device_id(dev);
                st.sink_name = id.clone();
                st.is_default_sink = !id.is_empty() && id == def_render;
                let (pct, muted) = read_endpoint_volume(dev);
                st.volume_pct = pct;
                st.muted = muted;
            } else if let Ok(def_dev) = en.GetDefaultAudioEndpoint(eRender, eConsole) {
                let (pct, muted) = read_endpoint_volume(&def_dev);
                st.volume_pct = pct;
                st.muted = muted;
                st.is_default_sink = true;
            }

            // Capture endpoints: find AirPods mic and the computer's built-in/other mic
            let captures = enumerate_devices(&en, eCapture, DEVICE_STATE_ACTIVE);
            let mut matched_capture: Option<IMMDevice> = None;
            for dev in &captures {
                let id = device_id(dev);
                if !mac.is_empty() && device_matches_headphones(dev, mac, dev_name) {
                    matched_capture = Some(dev.clone());
                    st.source_name = id.clone();
                    st.is_default_source = !id.is_empty() && id == def_capture;
                    st.mic_on_headphones = st.is_default_source;
                    let (pct, muted) = read_endpoint_volume(dev);
                    st.mic_volume_pct = pct;
                    st.mic_muted = muted;
                } else if st.laptop_source_name.is_empty() && !is_bluetooth(&driver_id(dev)) {
                    st.laptop_source_name = id;
                }
            }

            // If we didn't select AirPods mic, report the default capture device's volume/mute
            if matched_capture.is_none() || !st.is_default_source {
                if let Ok(def_cap) = en.GetDefaultAudioEndpoint(eCapture, eConsole) {
                    let (pct, muted) = read_endpoint_volume(&def_cap);
                    st.mic_volume_pct = pct;
                    st.mic_muted = muted;
                }
            }
        }
        st
    }

    pub fn set_endpoint_volume(endpoint_id: &str, flow: EDataFlow, pct: u8) -> bool {
        let scalar = (pct.min(100) as f32) / 100.0;
        unsafe {
            let Some(en) = enumerator() else {
                return false;
            };
            let dev = if endpoint_id.is_empty() {
                en.GetDefaultAudioEndpoint(flow, eConsole).ok()
            } else {
                let wide: Vec<u16> = endpoint_id.encode_utf16().chain(std::iter::once(0)).collect();
                en.GetDevice(PCWSTR(wide.as_ptr())).ok()
            };
            let Some(dev) = dev else {
                return false;
            };
            if let Ok(vol) = dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) {
                return vol.SetMasterVolumeLevelScalar(scalar, std::ptr::null()).is_ok();
            }
            false
        }
    }

    pub fn toggle_endpoint_mute(endpoint_id: &str, flow: EDataFlow) -> bool {
        unsafe {
            let Some(en) = enumerator() else {
                return false;
            };
            let dev = if endpoint_id.is_empty() {
                en.GetDefaultAudioEndpoint(flow, eConsole).ok()
            } else {
                let wide: Vec<u16> = endpoint_id.encode_utf16().chain(std::iter::once(0)).collect();
                en.GetDevice(PCWSTR(wide.as_ptr())).ok()
            };
            let Some(dev) = dev else {
                return false;
            };
            if let Ok(vol) = dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) {
                if let Ok(cur) = vol.GetMute() {
                    return vol.SetMute(!cur.as_bool(), std::ptr::null()).is_ok();
                }
            }
            false
        }
    }

    /// Sets the system default audio endpoint for Console, Multimedia, and Communications roles.
    pub fn set_default_endpoint(endpoint_id: &str) -> bool {
        if endpoint_id.is_empty() {
            return false;
        }
        unsafe {
            init_com();
            let mut raw: *mut c_void = std::ptr::null_mut();
            let hr = windows::Win32::System::Com::CoCreateInstance(
                &CLSID_POLICY_CONFIG,
                None,
                CLSCTX_ALL,
            );
            // Use raw COM CoCreateInstance via windows-sys style pointer query:
            // Since `windows::Win32::System::Com::CoCreateInstance` requires `Interface`,
            // call `CoCreateInstance` with `IUnknown` then `QueryInterface` for `IID_POLICY_CONFIG`.
            let Ok(unk): Result<windows::core::IUnknown, _> = hr else {
                return false;
            };
            use windows::core::Interface;
            if unk.query(&IID_POLICY_CONFIG, &mut raw).is_err() || raw.is_null() {
                return false;
            }
            let policy = &*(raw as *const IPolicyConfigRaw);
            let wide: Vec<u16> = endpoint_id.encode_utf16().chain(std::iter::once(0)).collect();
            let mut ok = true;
            for role in [eConsole, eMultimedia, eCommunications] {
                let res = ((*policy.vtbl).set_default_endpoint)(raw, PCWSTR(wide.as_ptr()), role);
                if res.is_err() {
                    ok = false;
                }
            }
            ((*policy.vtbl).release)(raw);
            ok
        }
    }

    /// Whether any app is playing on this output or recording from this microphone.
    pub fn is_in_use(endpoint_id: &str) -> bool {
        if endpoint_id.is_empty() {
            return false;
        }
        unsafe {
            let Some(en) = enumerator() else {
                return false;
            };
            let wide: Vec<u16> = endpoint_id.encode_utf16().chain(std::iter::once(0)).collect();
            let Ok(dev) = en.GetDevice(PCWSTR(wide.as_ptr())) else {
                return false;
            };
            let Ok(mgr) = dev.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else {
                return false;
            };
            let Ok(sessions) = mgr.GetSessionEnumerator() else {
                return false;
            };
            let count = sessions.GetCount().unwrap_or(0);
            for i in 0..count {
                if let Ok(sess) = sessions.GetSession(i) {
                    if sess.GetState().ok() == Some(AudioSessionStateActive) {
                        return true;
                    }
                }
            }
            false
        }
    }

    /// Native 3-second WASAPI microphone test: captures from the default capture endpoint with
    /// ~20 fps live RMS callbacks, then plays back the captured audio through the default output.
    pub fn run_mic_test<F>(source_id: &str, on_progress: F) -> Result<(), String>
    where
        F: Fn(MicTestProgress) + Send + 'static,
    {
        unsafe {
            let en = enumerator().ok_or("WASAPI unavailable")?;
            let cap_dev = if source_id.is_empty() {
                en.GetDefaultAudioEndpoint(eCapture, eConsole)
            } else {
                let wide: Vec<u16> = source_id.encode_utf16().chain(std::iter::once(0)).collect();
                en.GetDevice(PCWSTR(wide.as_ptr()))
                    .or_else(|_| en.GetDefaultAudioEndpoint(eCapture, eConsole))
            }
            .map_err(|e| format!("No microphone: {e}"))?;

            let cap_client: IAudioClient = cap_dev
                .Activate(CLSCTX_ALL, None)
                .map_err(|e| format!("Activate capture client: {e}"))?;
            let mix_ptr = cap_client
                .GetMixFormat()
                .map_err(|e| format!("GetMixFormat: {e}"))?;
            let mix = *mix_ptr;
            let sample_rate = mix.nSamplesPerSec.max(8_000);
            let channels = mix.nChannels.max(1) as usize;
            let bits = mix.wBitsPerSample;

            // 1 second buffer duration (100ns units)
            cap_client
                .Initialize(AUDCLNT_SHAREMODE_SHARED, 0, 10_000_000, 0, mix_ptr, None)
                .map_err(|e| format!("Initialize capture: {e}"))?;
            let capture: IAudioCaptureClient = cap_client
                .GetService()
                .map_err(|e| format!("IAudioCaptureClient: {e}"))?;
            cap_client
                .Start()
                .map_err(|e| format!("Start capture: {e}"))?;

            let target_frames = (sample_rate as usize) * 3;
            let mut recorded_mono = Vec::<f32>::with_capacity(target_frames);
            let start = std::time::Instant::now();

            while recorded_mono.len() < target_frames && start.elapsed().as_secs_f32() < 3.6 {
                std::thread::sleep(std::time::Duration::from_millis(35));
                let mut packet_frames = capture.GetNextPacketSize().unwrap_or(0);
                let mut sq_sum = 0.0f64;
                let mut chunk_samples = 0usize;

                while packet_frames > 0 {
                    let mut data_ptr = std::ptr::null_mut::<u8>();
                    let mut num_frames = 0u32;
                    let mut flags = 0u32;
                    if capture
                        .GetBuffer(&mut data_ptr, &mut num_frames, &mut flags, None, None)
                        .is_err()
                    {
                        break;
                    }
                    let nf = num_frames as usize;
                    if (flags & 2) != 0 || data_ptr.is_null() {
                        // AUDCLNT_BUFFERFLAGS_SILENT
                        recorded_mono.resize(recorded_mono.len() + nf, 0.0);
                    } else if bits == 32 {
                        let floats = std::slice::from_raw_parts(
                            data_ptr.cast::<f32>(),
                            nf * channels,
                        );
                        for f in 0..nf {
                            let s = floats[f * channels];
                            recorded_mono.push(s);
                            sq_sum += f64::from(s) * f64::from(s);
                            chunk_samples += 1;
                        }
                    } else if bits == 16 {
                        let ints = std::slice::from_raw_parts(
                            data_ptr.cast::<i16>(),
                            nf * channels,
                        );
                        for f in 0..nf {
                            let s = f32::from(ints[f * channels]) / 32768.0;
                            recorded_mono.push(s);
                            sq_sum += f64::from(s) * f64::from(s);
                            chunk_samples += 1;
                        }
                    }
                    let _ = capture.ReleaseBuffer(num_frames);
                    packet_frames = capture.GetNextPacketSize().unwrap_or(0);
                }

                let rms = if chunk_samples > 0 {
                    (sq_sum / chunk_samples as f64).sqrt() as f32
                } else {
                    0.0
                };
                on_progress(MicTestProgress {
                    phase: "recording".into(),
                    level: (rms * 4.2).clamp(0.0, 1.0),
                    progress: (recorded_mono.len() as f32 / target_frames as f32).clamp(0.0, 1.0),
                });
            }

            let _ = cap_client.Stop();
            CoTaskMemFree(Some(mix_ptr.cast()));

            if recorded_mono.is_empty() {
                return Err("Nothing recorded".into());
            }

            on_progress(MicTestProgress {
                phase: "playing".into(),
                level: 0.0,
                progress: 1.0,
            });

            // Playback on default render endpoint
            let ren_dev = en
                .GetDefaultAudioEndpoint(eRender, eConsole)
                .map_err(|e| format!("No output device: {e}"))?;
            let ren_client: IAudioClient = ren_dev
                .Activate(CLSCTX_ALL, None)
                .map_err(|e| format!("Activate render client: {e}"))?;
            let ren_mix_ptr = ren_client
                .GetMixFormat()
                .map_err(|e| format!("Render GetMixFormat: {e}"))?;
            let ren_mix: WAVEFORMATEX = *ren_mix_ptr;
            let ren_rate = ren_mix.nSamplesPerSec.max(8_000);
            let ren_ch = ren_mix.nChannels.max(1) as usize;
            let ren_bits = ren_mix.wBitsPerSample;

            ren_client
                .Initialize(AUDCLNT_SHAREMODE_SHARED, 0, 10_000_000, 0, ren_mix_ptr, None)
                .map_err(|e| format!("Initialize render: {e}"))?;
            let buf_frames = ren_client.GetBufferSize().unwrap_or(4800) as usize;
            let render: IAudioRenderClient = ren_client
                .GetService()
                .map_err(|e| format!("IAudioRenderClient: {e}"))?;
            ren_client.Start().map_err(|e| format!("Start render: {e}"))?;

            // Simple linear resampling if capture rate != render rate
            let out_len = ((recorded_mono.len() as u64) * u64::from(ren_rate)
                / u64::from(sample_rate)) as usize;
            let mut pos = 0usize;
            // An output that stops taking sound would keep us here forever.
            let limit = std::time::Instant::now() + std::time::Duration::from_secs(8);
            while pos < out_len && std::time::Instant::now() < limit {
                let padding = ren_client.GetCurrentPadding().unwrap_or(0) as usize;
                let avail = buf_frames.saturating_sub(padding);
                if avail == 0 {
                    std::thread::sleep(std::time::Duration::from_millis(15));
                    continue;
                }
                let to_write = avail.min(out_len - pos);
                let Ok(ptr) = render.GetBuffer(to_write as u32) else {
                    break;
                };
                if ren_bits == 32 {
                    let out = std::slice::from_raw_parts_mut(ptr.cast::<f32>(), to_write * ren_ch);
                    for i in 0..to_write {
                        let src_f = (pos + i) as f64 * f64::from(sample_rate) / f64::from(ren_rate);
                        let idx = (src_f as usize).min(recorded_mono.len() - 1);
                        let s = recorded_mono[idx];
                        for ch in 0..ren_ch {
                            out[i * ren_ch + ch] = s;
                        }
                    }
                } else if ren_bits == 16 {
                    let out = std::slice::from_raw_parts_mut(ptr.cast::<i16>(), to_write * ren_ch);
                    for i in 0..to_write {
                        let src_f = (pos + i) as f64 * f64::from(sample_rate) / f64::from(ren_rate);
                        let idx = (src_f as usize).min(recorded_mono.len() - 1);
                        let s = (recorded_mono[idx].clamp(-1.0, 1.0) * 32767.0) as i16;
                        for ch in 0..ren_ch {
                            out[i * ren_ch + ch] = s;
                        }
                    }
                }
                let _ = render.ReleaseBuffer(to_write as u32, 0);
                pos += to_write;
            }
            // Wait for buffered playback to drain
            std::thread::sleep(std::time::Duration::from_millis(300));
            let _ = ren_client.Stop();
            CoTaskMemFree(Some(ren_mix_ptr.cast()));

            on_progress(MicTestProgress {
                phase: "done".into(),
                level: 0.0,
                progress: 1.0,
            });
            Ok(())
        }
    }

    pub fn set_master_volume(endpoint_id: &str, pct: u8) -> bool {
        set_endpoint_volume(endpoint_id, eRender, pct)
    }

    pub fn toggle_master_mute(endpoint_id: &str) -> bool {
        toggle_endpoint_mute(endpoint_id, eRender)
    }

    pub fn set_mic_volume(endpoint_id: &str, pct: u8) -> bool {
        set_endpoint_volume(endpoint_id, eCapture, pct)
    }

    pub fn toggle_mic_mute(endpoint_id: &str) -> bool {
        toggle_endpoint_mute(endpoint_id, eCapture)
    }
}

pub fn get_audio_status(mac: &str, dev_name: &str) -> AudioStatus {
    #[cfg(windows)]
    {
        win::get_audio_status(mac, dev_name)
    }
    #[cfg(not(windows))]
    {
        let _ = (mac, dev_name);
        AudioStatus::default()
    }
}

pub fn set_master_volume(endpoint_id: &str, pct: u8) -> bool {
    #[cfg(windows)]
    {
        win::set_master_volume(endpoint_id, pct)
    }
    #[cfg(not(windows))]
    {
        let _ = (endpoint_id, pct);
        false
    }
}

pub fn toggle_master_mute(endpoint_id: &str) -> bool {
    #[cfg(windows)]
    {
        win::toggle_master_mute(endpoint_id)
    }
    #[cfg(not(windows))]
    {
        let _ = endpoint_id;
        false
    }
}

pub fn set_mic_volume(endpoint_id: &str, pct: u8) -> bool {
    #[cfg(windows)]
    {
        win::set_mic_volume(endpoint_id, pct)
    }
    #[cfg(not(windows))]
    {
        let _ = (endpoint_id, pct);
        false
    }
}

pub fn toggle_mic_mute(endpoint_id: &str) -> bool {
    #[cfg(windows)]
    {
        win::toggle_mic_mute(endpoint_id)
    }
    #[cfg(not(windows))]
    {
        let _ = endpoint_id;
        false
    }
}

pub fn set_default_endpoint(endpoint_id: &str) -> bool {
    #[cfg(windows)]
    {
        win::set_default_endpoint(endpoint_id)
    }
    #[cfg(not(windows))]
    {
        let _ = endpoint_id;
        false
    }
}

pub fn is_in_use(endpoint_id: &str) -> bool {
    #[cfg(windows)]
    {
        win::is_in_use(endpoint_id)
    }
    #[cfg(not(windows))]
    {
        let _ = endpoint_id;
        false
    }
}

pub fn run_mic_test<F>(source_id: &str, on_progress: F) -> Result<(), String>
where
    F: Fn(MicTestProgress) + Send + 'static,
{
    #[cfg(windows)]
    {
        win::run_mic_test(source_id, on_progress)
    }
    #[cfg(not(windows))]
    {
        let _ = (source_id, on_progress);
        Err("only available on Windows".into())
    }
}

/// The output for these headphones, even while they aren't connected.
pub fn output_of(mac: &str, name: &str) -> String {
    #[cfg(windows)]
    {
        win::output_of(mac, name)
    }
    #[cfg(not(windows))]
    {
        let _ = (mac, name);
        String::new()
    }
}

#[cfg(windows)]
pub use win::{ask_to_connect, ask_to_disconnect};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_driver_paths() {
        let calls = r"{2}.\\?\bthhfenum#bthhfpaudio#8&39e29755&0&97#{6994ad04-93ef-11d0-a3cc-00a0c9223196}\wave";
        assert_eq!(instance_id(calls).unwrap(), r"bthhfenum\bthhfpaudio\8&39e29755&0&97");
        assert!(is_bluetooth(calls) && is_for_calls(calls));
        let stereo = r"{2}.\\?\bthenum#{0000110b-0000-1000-8000-00805f9b34fb}_vid&0001004c_pid&2027#7&1&0&aabbccddeeff_c00000000#{6994ad04-93ef-11d0-a3cc-00a0c9223196}\sourcesinkwave";
        assert!(is_bluetooth(stereo) && !is_for_calls(stereo));
        assert!(matches_mac_in_string(stereo, "AA:BB:CC:DD:EE:FF"));
        assert!(!is_bluetooth(r"{2}.\\?\hdaudio#func_01#4&1#{6994ad04}\wave"));
        assert_eq!(instance_id(""), None);
    }

    #[test]
    fn matches_mac_in_pnp_instance_id() {
        assert!(matches_mac_in_string(
            r"BTHENUM\{0000110B-0000-1000-8000-00805F9B34FB}_VID&0001004C_PID&2027\7&2B4C&0&AABBCCDDEEFF_C00000000",
            "AA:BB:CC:DD:EE:FF"
        ));
        assert!(!matches_mac_in_string("HDAUDIO\\FUNC_01", "AA:BB:CC:DD:EE:FF"));
    }
}
