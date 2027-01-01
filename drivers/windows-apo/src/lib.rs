#![allow(non_snake_case)]
//! `PodStudioAPO.dll` — Native Windows Core Audio Processing Object (SFX/MFX) in pure Rust.
//!
//! Runs `podstudio-dsp` (KEMAR HRTF head-tracked Spatial Audio + 5-band parametric EQ)
//! inside `audiodg.exe`, attached exclusively to the user's Bluetooth AirPods/Beats endpoint.
//!
//! Real-time safety:
//! - `APOProcess` performs zero heap allocations and zero blocking syscalls/locks.
//! - Head pose, spatial enable, and EQ gains are read lock-free from `Local\PodStudioSound`.
//! - Supports 32-bit IEEE float stereo streams at 44.1 kHz and 48 kHz.

/// COM CLSID: `{8F4B9A21-7C3E-4D1F-A82E-51C0D94A2001}`
pub const PODSTUDIO_APO_CLSID_STR: &str = "{8F4B9A21-7C3E-4D1F-A82E-51C0D94A2001}";
pub const SHARED_MAPPING_NAME: &str = "Local\\PodStudioSound";

#[cfg(windows)]
mod win_apo {
    use super::{PODSTUDIO_APO_CLSID_STR, SHARED_MAPPING_NAME};
    use podstudio_dsp::{shared_gains, shared_is_plain, SoundProcessor, SHARED_BYTES, WORDS};
    use std::cell::UnsafeCell;
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
    use std::sync::OnceLock;
    use windows::core::{implement, IUnknown, Interface, GUID, HRESULT, HSTRING, PCWSTR};
    use windows::Win32::Foundation::{
        CloseHandle, BOOL, CLASS_E_CLASSNOTAVAILABLE, CLASS_E_NOAGGREGATION, E_INVALIDARG,
        E_NOINTERFACE, E_OUTOFMEMORY, E_POINTER, HMODULE, INVALID_HANDLE_VALUE, S_FALSE, S_OK,
    };
    use windows::Win32::Media::Audio::Apo::{
        IAudioMediaType, IAudioProcessingObject, IAudioProcessingObjectConfiguration,
        IAudioProcessingObjectConfiguration_Impl, IAudioProcessingObjectRT,
        IAudioProcessingObjectRT_Impl, IAudioProcessingObject_Impl, IAudioSystemEffects,
        IAudioSystemEffects2, IAudioSystemEffects2_Impl, IAudioSystemEffects_Impl,
        APO_CONNECTION_DESCRIPTOR, APO_CONNECTION_PROPERTY, APO_FLAG,
        APO_FLAG_BITSPERSAMPLE_MUST_MATCH, APO_FLAG_FRAMESPERSECOND_MUST_MATCH, APO_FLAG_INPLACE,
        APO_FLAG_SAMPLESPERFRAME_MUST_MATCH, APO_REG_PROPERTIES, AUDIO_FLOW_PUSH, BUFFER_SILENT,
        BUFFER_VALID,
    };
    use windows::Win32::Media::Audio::WAVEFORMATEX;
    use windows::Win32::Media::Multimedia::WAVE_FORMAT_IEEE_FLOAT;
    use windows::Win32::System::Com::{
        CoTaskMemAlloc, IClassFactory, IClassFactory_Impl,
    };
    use windows::Win32::System::LibraryLoader::GetModuleFileNameW;
    use windows::Win32::System::Memory::{
        CreateFileMappingW, MapViewOfFile, OpenFileMappingW, UnmapViewOfFile, FILE_MAP_ALL_ACCESS,
        MEMORY_MAPPED_VIEW_ADDRESS, PAGE_READWRITE,
    };
    use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
    use windows::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegSetValueExW, HKEY, HKEY_LOCAL_MACHINE,
        KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_SZ,
    };

    const CLSID_PODSTUDIO_APO: GUID = GUID::from_u128(0x8f4b9a21_7c3e_4d1f_a82e_51c0d94a2001);
    const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;

    static DLL_INSTANCE: AtomicU32 = AtomicU32::new(0);
    static MODULE_HANDLE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    static ACTIVE_OBJECTS: AtomicU32 = AtomicU32::new(0);

    fn monotonic_ns() -> u64 {
        static FREQ: OnceLock<u64> = OnceLock::new();
        let freq = *FREQ.get_or_init(|| {
            let mut f = 0i64;
            unsafe {
                let _ = QueryPerformanceFrequency(&mut f);
            }
            (f.max(1)) as u64
        });
        let mut c = 0i64;
        unsafe {
            let _ = QueryPerformanceCounter(&mut c);
        }
        ((c.max(0) as u128 * 1_000_000_000u128) / u128::from(freq)) as u64
    }

    struct SharedMap {
        handle: windows::Win32::Foundation::HANDLE,
        ptr: *mut [AtomicU32; WORDS],
    }

    unsafe impl Send for SharedMap {}
    unsafe impl Sync for SharedMap {}

    impl SharedMap {
        fn open_or_create() -> Option<Self> {
            let name = HSTRING::from(SHARED_MAPPING_NAME);
            unsafe {
                let handle = OpenFileMappingW(FILE_MAP_ALL_ACCESS.0, false, &name)
                    .or_else(|_| {
                        CreateFileMappingW(
                            INVALID_HANDLE_VALUE,
                            None,
                            PAGE_READWRITE,
                            0,
                            SHARED_BYTES as u32,
                            &name,
                        )
                    })
                    .ok()?;
                if handle.is_invalid() {
                    return None;
                }
                let view = MapViewOfFile(handle, FILE_MAP_ALL_ACCESS, 0, 0, SHARED_BYTES);
                if view.Value.is_null() {
                    let _ = CloseHandle(handle);
                    return None;
                }
                Some(Self {
                    handle,
                    ptr: view.Value.cast::<[AtomicU32; WORDS]>(),
                })
            }
        }

        fn words(&self) -> &[AtomicU32; WORDS] {
            unsafe { &*self.ptr }
        }
    }

    impl Drop for SharedMap {
        fn drop(&mut self) {
            unsafe {
                let _ = UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS {
                    Value: self.ptr.cast(),
                });
                let _ = CloseHandle(self.handle);
            }
        }
    }

    struct DspInner {
        sample_rate: u32,
        processor: SoundProcessor,
        shared: Option<SharedMap>,
    }

    #[implement(
        IAudioProcessingObject,
        IAudioProcessingObjectRT,
        IAudioProcessingObjectConfiguration,
        IAudioSystemEffects,
        IAudioSystemEffects2
    )]
    struct PodStudioApo {
        locked: AtomicBool,
        // Accessed exclusively on control thread when unlocked, and exclusively on RT thread when locked.
        inner: UnsafeCell<DspInner>,
    }

    unsafe impl Send for PodStudioApo {}
    unsafe impl Sync for PodStudioApo {}

    impl PodStudioApo {
        fn new() -> Self {
            ACTIVE_OBJECTS.fetch_add(1, Ordering::Relaxed);
            let shared = SharedMap::open_or_create();
            let spatial_on = shared
                .as_ref()
                .is_some_and(|s| !shared_is_plain(s.words()));
            let gains = shared
                .as_ref()
                .map(|s| shared_gains(s.words()))
                .unwrap_or([0.0; 5]);
            Self {
                locked: AtomicBool::new(false),
                inner: UnsafeCell::new(DspInner {
                    sample_rate: 48_000,
                    processor: SoundProcessor::new(48_000, spatial_on, gains),
                    shared,
                }),
            }
        }

        fn is_supported_format(fmt: &WAVEFORMATEX) -> bool {
            let is_float =
                fmt.wFormatTag == WAVE_FORMAT_IEEE_FLOAT as u16 || fmt.wFormatTag == WAVE_FORMAT_EXTENSIBLE;
            let rate_ok = matches!(fmt.nSamplesPerSec, 44_100 | 48_000);
            is_float && fmt.nChannels == 2 && fmt.wBitsPerSample == 32 && rate_ok
        }
    }

    impl Drop for PodStudioApo {
        fn drop(&mut self) {
            ACTIVE_OBJECTS.fetch_sub(1, Ordering::Relaxed);
        }
    }

    impl IAudioProcessingObject_Impl for PodStudioApo_Impl {
        fn Reset(&self) -> windows::core::Result<()> {
            if !self.locked.load(Ordering::Acquire) {
                unsafe {
                    let inner = &mut *self.inner.get();
                    let spatial_on = inner
                        .shared
                        .as_ref()
                        .is_some_and(|s| !shared_is_plain(s.words()));
                    let gains = inner
                        .shared
                        .as_ref()
                        .map(|s| shared_gains(s.words()))
                        .unwrap_or([0.0; 5]);
                    inner.processor = SoundProcessor::new(inner.sample_rate, spatial_on, gains);
                }
            }
            Ok(())
        }

        fn GetLatency(&self) -> windows::core::Result<i64> {
            let sr = unsafe { (*self.inner.get()).sample_rate.max(44_100) };
            // 128 samples in 100-nanosecond HNSTIME units (~2.67 ms at 48 kHz)
            Ok((128i64 * 10_000_000) / i64::from(sr))
        }

        fn GetRegistrationProperties(&self) -> windows::core::Result<*mut APO_REG_PROPERTIES> {
            unsafe {
                let mem = CoTaskMemAlloc(std::mem::size_of::<APO_REG_PROPERTIES>())
                    .cast::<APO_REG_PROPERTIES>();
                if mem.is_null() {
                    return Err(E_OUTOFMEMORY.into());
                }
                std::ptr::write_bytes(mem, 0, 1);
                let p = &mut *mem;
                p.clsid = CLSID_PODSTUDIO_APO;
                p.Flags = APO_FLAG(
                    APO_FLAG_INPLACE.0
                        | APO_FLAG_FRAMESPERSECOND_MUST_MATCH.0
                        | APO_FLAG_BITSPERSAMPLE_MUST_MATCH.0
                        | APO_FLAG_SAMPLESPERFRAME_MUST_MATCH.0,
                );
                let name: Vec<u16> = "PodStudio Spatial Audio & EQ APO".encode_utf16().collect();
                let copy_name = name.len().min(p.szFriendlyName.len() - 1);
                p.szFriendlyName[..copy_name].copy_from_slice(&name[..copy_name]);
                let copy: Vec<u16> = "PodStudio (MIT)".encode_utf16().collect();
                let copy_len = copy.len().min(p.szCopyrightInfo.len() - 1);
                p.szCopyrightInfo[..copy_len].copy_from_slice(&copy[..copy_len]);
                p.u32MajorVersion = 3;
                p.u32MinorVersion = 3;
                p.u32MinInputConnections = 1;
                p.u32MaxInputConnections = 1;
                p.u32MinOutputConnections = 1;
                p.u32MaxOutputConnections = 1;
                p.u32MaxInstances = 0xFFFF_FFFF;
                p.u32NumAPOInterfaces = 1;
                p.iidAPOInterfaceList[0] = IAudioProcessingObject::IID;
                Ok(mem)
            }
        }

        fn Initialize(&self, _cbdatasize: u32, _pbydata: *const u8) -> windows::core::Result<()> {
            unsafe {
                let inner = &mut *self.inner.get();
                if inner.shared.is_none() {
                    inner.shared = SharedMap::open_or_create();
                }
            }
            Ok(())
        }

        fn IsInputFormatSupported(
            &self,
            _poppositeformat: Option<&IAudioMediaType>,
            prequestedinputformat: Option<&IAudioMediaType>,
        ) -> windows::core::Result<IAudioMediaType> {
            let Some(req) = prequestedinputformat else {
                return Err(E_POINTER.into());
            };
            unsafe {
                let wf = req.GetAudioFormat();
                if !wf.is_null() && PodStudioApo::is_supported_format(&*wf) {
                    return Ok(req.clone());
                }
            }
            Err(E_INVALIDARG.into())
        }

        fn IsOutputFormatSupported(
            &self,
            _poppositeformat: Option<&IAudioMediaType>,
            prequestedoutputformat: Option<&IAudioMediaType>,
        ) -> windows::core::Result<IAudioMediaType> {
            let Some(req) = prequestedoutputformat else {
                return Err(E_POINTER.into());
            };
            unsafe {
                let wf = req.GetAudioFormat();
                if !wf.is_null() && PodStudioApo::is_supported_format(&*wf) {
                    return Ok(req.clone());
                }
            }
            Err(E_INVALIDARG.into())
        }

        fn GetInputChannelCount(&self) -> windows::core::Result<u32> {
            Ok(2)
        }
    }

    impl IAudioProcessingObjectConfiguration_Impl for PodStudioApo_Impl {
        fn LockForProcess(
            &self,
            u32numinputconnections: u32,
            ppinputconnections: *const *const APO_CONNECTION_DESCRIPTOR,
            u32numoutputconnections: u32,
            _ppoutputconnections: *const *const APO_CONNECTION_DESCRIPTOR,
        ) -> windows::core::Result<()> {
            if u32numinputconnections != 1
                || u32numoutputconnections != 1
                || ppinputconnections.is_null()
            {
                return Err(E_INVALIDARG.into());
            }
            unsafe {
                let desc_ptr = *ppinputconnections;
                if desc_ptr.is_null() {
                    return Err(E_POINTER.into());
                }
                let mut sr = 48_000u32;
                if let Some(fmt) = (*desc_ptr).pFormat.as_ref() {
                    let wf = fmt.GetAudioFormat();
                    if !wf.is_null() {
                        if !PodStudioApo::is_supported_format(&*wf) {
                            return Err(E_INVALIDARG.into());
                        }
                        sr = (*wf).nSamplesPerSec;
                    }
                }
                let inner = &mut *self.inner.get();
                if inner.shared.is_none() {
                    inner.shared = SharedMap::open_or_create();
                }
                let spatial_on = inner
                    .shared
                    .as_ref()
                    .is_some_and(|s| !shared_is_plain(s.words()));
                let gains = inner
                    .shared
                    .as_ref()
                    .map(|s| shared_gains(s.words()))
                    .unwrap_or([0.0; 5]);
                inner.sample_rate = sr;
                inner.processor = SoundProcessor::new(sr, spatial_on, gains);
            }
            self.locked.store(true, Ordering::Release);
            Ok(())
        }

        fn UnlockForProcess(&self) -> windows::core::Result<()> {
            self.locked.store(false, Ordering::Release);
            Ok(())
        }
    }

    impl IAudioProcessingObjectRT_Impl for PodStudioApo_Impl {
        fn APOProcess(
            &self,
            u32numinputconnections: u32,
            ppinputconnections: *const *const APO_CONNECTION_PROPERTY,
            u32numoutputconnections: u32,
            ppoutputconnections: *mut *mut APO_CONNECTION_PROPERTY,
        ) {
            if !self.locked.load(Ordering::Acquire)
                || u32numinputconnections < 1
                || u32numoutputconnections < 1
                || ppinputconnections.is_null()
                || ppoutputconnections.is_null()
            {
                return;
            }

            unsafe {
                let in_prop = *ppinputconnections;
                let out_prop = *ppoutputconnections;
                if in_prop.is_null() || out_prop.is_null() {
                    return;
                }
                let frames = (*in_prop).u32ValidFrameCount as usize;
                (*out_prop).u32ValidFrameCount = (*in_prop).u32ValidFrameCount;

                let samples = frames * 2;
                let in_ptr = (*in_prop).pBuffer as *const f32;
                let out_ptr = (*out_prop).pBuffer as *mut f32;
                if out_ptr.is_null() {
                    return;
                }

                if (*in_prop).u32BufferFlags == BUFFER_SILENT || in_ptr.is_null() || frames == 0 {
                    std::ptr::write_bytes(out_ptr, 0, samples);
                    (*out_prop).u32BufferFlags = BUFFER_SILENT;
                    return;
                }

                let inner = &mut *self.inner.get();
                let words = inner.shared.as_ref().map(|s| s.words());
                let in_slice = std::slice::from_raw_parts(in_ptr, samples);
                let out_slice = std::slice::from_raw_parts_mut(out_ptr, samples);

                inner.processor.process_interleaved_stereo(
                    in_slice,
                    out_slice,
                    frames,
                    words,
                    monotonic_ns(),
                );
                (*out_prop).u32BufferFlags = BUFFER_VALID;
            }
        }

        fn CalcInputFrames(&self, u32outputframecount: u32) -> u32 {
            u32outputframecount
        }

        fn CalcOutputFrames(&self, u32inputframecount: u32) -> u32 {
            u32inputframecount
        }
    }

    impl IAudioSystemEffects_Impl for PodStudioApo_Impl {}

    impl IAudioSystemEffects2_Impl for PodStudioApo_Impl {
        fn GetEffectsList(
            &self,
            ppfxids: *mut *mut GUID,
            pceffects: *mut u32,
            _event: windows::Win32::Foundation::HANDLE,
        ) -> windows::core::Result<()> {
            if ppfxids.is_null() || pceffects.is_null() {
                return Err(E_POINTER.into());
            }
            unsafe {
                *ppfxids = std::ptr::null_mut();
                *pceffects = 0;
            }
            Ok(())
        }
    }

    #[implement(IClassFactory)]
    struct ApoClassFactory;

    impl IClassFactory_Impl for ApoClassFactory_Impl {
        fn CreateInstance(
            &self,
            punkouter: Option<&IUnknown>,
            riid: *const GUID,
            ppvobject: *mut *mut c_void,
        ) -> windows::core::Result<()> {
            if ppvobject.is_null() || riid.is_null() {
                return Err(E_POINTER.into());
            }
            unsafe {
                *ppvobject = std::ptr::null_mut();
            }
            if punkouter.is_some() {
                return Err(CLASS_E_NOAGGREGATION.into());
            }
            let apo: IUnknown = PodStudioApo::new().into();
            unsafe { apo.query(riid, ppvobject).ok() }
        }

        fn LockServer(&self, flock: BOOL) -> windows::core::Result<()> {
            if flock.as_bool() {
                DLL_INSTANCE.fetch_add(1, Ordering::Relaxed);
            } else {
                DLL_INSTANCE.fetch_sub(1, Ordering::Relaxed);
            }
            Ok(())
        }
    }

    #[no_mangle]
    pub unsafe extern "system" fn DllMain(
        hinst: HMODULE,
        reason: u32,
        _reserved: *mut c_void,
    ) -> BOOL {
        if reason == 1 {
            // DLL_PROCESS_ATTACH
            MODULE_HANDLE.store(hinst.0 as usize, Ordering::Relaxed);
        }
        BOOL(1)
    }

    #[no_mangle]
    pub unsafe extern "system" fn DllCanUnloadNow() -> HRESULT {
        if ACTIVE_OBJECTS.load(Ordering::Relaxed) == 0 && DLL_INSTANCE.load(Ordering::Relaxed) == 0
        {
            S_OK
        } else {
            S_FALSE
        }
    }

    #[no_mangle]
    pub unsafe extern "system" fn DllGetClassObject(
        rclsid: *const GUID,
        riid: *const GUID,
        ppv: *mut *mut c_void,
    ) -> HRESULT {
        if rclsid.is_null() || riid.is_null() || ppv.is_null() {
            return E_POINTER;
        }
        *ppv = std::ptr::null_mut();
        if *rclsid != CLSID_PODSTUDIO_APO {
            return CLASS_E_CLASSNOTAVAILABLE;
        }
        let factory: IClassFactory = ApoClassFactory.into();
        let hr = factory.query(riid, ppv);
        if hr.is_err() {
            return E_NOINTERFACE;
        }
        S_OK
    }

    fn set_reg_sz(path: &str, name: Option<&str>, val: &str) -> bool {
        unsafe {
            let mut key = HKEY::default();
            let rc = RegCreateKeyExW(
                HKEY_LOCAL_MACHINE,
                &HSTRING::from(path),
                0,
                PCWSTR::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_WRITE,
                None,
                &mut key,
                None,
            );
            if rc.is_err() {
                return false;
            }
            let wide: Vec<u16> = val.encode_utf16().chain(std::iter::once(0)).collect();
            let bytes = std::slice::from_raw_parts(wide.as_ptr().cast::<u8>(), wide.len() * 2);
            let val_name = name.map(HSTRING::from);
            let name_ptr = val_name
                .as_ref()
                .map_or(PCWSTR::null(), |s| PCWSTR(s.as_ptr()));
            let ok = RegSetValueExW(key, name_ptr, 0, REG_SZ, Some(bytes)).is_ok();
            let _ = RegCloseKey(key);
            ok
        }
    }

    #[no_mangle]
    pub unsafe extern "system" fn DllRegisterServer() -> HRESULT {
        let mut path_buf = [0u16; 1024];
        let hmod = HMODULE(MODULE_HANDLE.load(Ordering::Relaxed) as *mut c_void);
        let len = GetModuleFileNameW(hmod, &mut path_buf) as usize;
        if len == 0 {
            return E_INVALIDARG;
        }
        let dll_path = String::from_utf16_lossy(&path_buf[..len]);
        let clsid_key = format!(r"SOFTWARE\Classes\CLSID\{PODSTUDIO_APO_CLSID_STR}");
        let inproc_key = format!(r"{clsid_key}\InprocServer32");

        let ok = set_reg_sz(&clsid_key, None, "PodStudio Spatial Audio & EQ APO")
            && set_reg_sz(&inproc_key, None, &dll_path)
            && set_reg_sz(&inproc_key, Some("ThreadingModel"), "Both");

        // Also register under AudioEngine\AudioProcessingObjects for Windows APO discovery
        let apo_reg_key = format!(
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Audio\AudioProcessingObjects\{PODSTUDIO_APO_CLSID_STR}"
        );
        let _ = set_reg_sz(&apo_reg_key, Some("FriendlyName"), "PodStudio Spatial Audio & EQ APO");
        let _ = set_reg_sz(&apo_reg_key, Some("Copyright"), "PodStudio (MIT)");
        let _ = AUDIO_FLOW_PUSH; // keep import documented

        if ok { S_OK } else { E_INVALIDARG }
    }

    #[no_mangle]
    pub unsafe extern "system" fn DllUnregisterServer() -> HRESULT {
        let clsid_key = format!(r"SOFTWARE\Classes\CLSID\{PODSTUDIO_APO_CLSID_STR}");
        let apo_reg_key = format!(
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Audio\AudioProcessingObjects\{PODSTUDIO_APO_CLSID_STR}"
        );
        let _ = RegDeleteTreeW(HKEY_LOCAL_MACHINE, &HSTRING::from(clsid_key));
        let _ = RegDeleteTreeW(HKEY_LOCAL_MACHINE, &HSTRING::from(apo_reg_key));
        S_OK
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clsid_matches_podstudio_windows() {
        assert_eq!(PODSTUDIO_APO_CLSID_STR, "{8F4B9A21-7C3E-4D1F-A82E-51C0D94A2001}");
        assert_eq!(SHARED_MAPPING_NAME, "Local\\PodStudioSound");
    }
}
