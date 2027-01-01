#![allow(non_snake_case)]
//! `PodStudioAPO.dll`: Spatial Audio and the equalizer inside Windows' audio engine.
//!
//! Windows loads it in `audiodg.exe`, only for the headphones' output, and hands it every bit of
//! sound they play. What to do with it is in `podstudio_dsp`, shared with Linux. Where the head
//! points and the settings come from the app, in a small file that's only read here: see
//! `crates/podstudio-windows/src/sound.rs`.
//!
//! `APOProcess` runs against the clock: it neither allocates nor waits for anything.

pub const PODSTUDIO_APO_CLSID_STR: &str = "{8F4B9A21-7C3E-4D1F-A82E-51C0D94A2001}";
/// Beside this library.
pub const SHARED_FILE: &str = "sound.bin";

#[cfg(windows)]
mod win_apo {
    use super::{PODSTUDIO_APO_CLSID_STR, SHARED_FILE};
    use podstudio_dsp::{shared_gains, shared_is_plain, SoundProcessor, SHARED_BYTES, WORDS};
    use std::cell::UnsafeCell;
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
    use std::sync::OnceLock;
    use windows::core::{implement, IUnknown, Interface, GUID, HRESULT, HSTRING, PCWSTR};
    use windows::Win32::Foundation::{
        CloseHandle, BOOL, CLASS_E_CLASSNOTAVAILABLE, CLASS_E_NOAGGREGATION, E_INVALIDARG,
        E_FAIL, E_NOINTERFACE, E_OUTOFMEMORY, E_POINTER, HANDLE, HMODULE, S_FALSE, S_OK,
    };
    use windows::Win32::Media::Audio::Apo::{
        IAudioMediaType, IAudioProcessingObject, IAudioProcessingObjectConfiguration,
        IAudioProcessingObjectConfiguration_Impl, IAudioProcessingObjectRT,
        IAudioProcessingObjectRT_Impl, IAudioProcessingObject_Impl, IAudioSystemEffects,
        IAudioSystemEffects2, IAudioSystemEffects2_Impl, IAudioSystemEffects_Impl,
        APO_CONNECTION_DESCRIPTOR, APO_CONNECTION_PROPERTY, APO_FLAG,
        APO_FLAG_BITSPERSAMPLE_MUST_MATCH, APO_FLAG_FRAMESPERSECOND_MUST_MATCH, APO_FLAG_INPLACE,
        APO_FLAG_SAMPLESPERFRAME_MUST_MATCH, APO_REG_PROPERTIES, BUFFER_SILENT,
        BUFFER_VALID,
    };
    use windows::Win32::Media::Audio::{WAVEFORMATEX, WAVEFORMATEXTENSIBLE};
    use windows::Win32::Media::Multimedia::WAVE_FORMAT_IEEE_FLOAT;
    use windows::Win32::System::Com::{
        CoTaskMemAlloc, IClassFactory, IClassFactory_Impl,
    };
    use windows::Win32::System::LibraryLoader::GetModuleFileNameW;
    use windows::Win32::System::Memory::{
        CreateFileMappingW, MapViewOfFile, UnmapViewOfFile, VirtualLock, FILE_MAP_READ,
        MEMORY_MAPPED_VIEW_ADDRESS, PAGE_READONLY,
    };
    use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
    use windows::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegSetValueExW, HKEY, HKEY_LOCAL_MACHINE,
        KEY_WRITE, REG_DWORD, REG_OPTION_NON_VOLATILE, REG_SZ, REG_VALUE_TYPE,
    };

    const CLSID_PODSTUDIO_APO: GUID = GUID::from_u128(0x8f4b9a21_7c3e_4d1f_a82e_51c0d94a2001);
    const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;
    const KSDATAFORMAT_SUBTYPE_IEEE_FLOAT: GUID =
        GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);
    const APOERR_FORMAT_NOT_SUPPORTED: HRESULT = HRESULT(0x887D0003_u32 as i32);
    const FLAGS: APO_FLAG = APO_FLAG(
        APO_FLAG_INPLACE.0
            | APO_FLAG_FRAMESPERSECOND_MUST_MATCH.0
            | APO_FLAG_BITSPERSAMPLE_MUST_MATCH.0
            | APO_FLAG_SAMPLESPERFRAME_MUST_MATCH.0,
    );
    const NAME: &str = "PodStudio Spatial Audio and equalizer";
    const COPYRIGHT: &str = "PodStudio (MIT)";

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

    /// Where this library is.
    fn library_path() -> Option<String> {
        let mut path = [0u16; 1024];
        let module = HMODULE(MODULE_HANDLE.load(Ordering::Relaxed) as *mut c_void);
        let len = unsafe { GetModuleFileNameW(module, &mut path) } as usize;
        (len > 0 && len < path.len()).then(|| String::from_utf16_lossy(&path[..len]))
    }

    /// What the app says. Read-only memory: writing here would end Windows' sound.
    struct SharedMap {
        handle: HANDLE,
        ptr: *const [AtomicU32; WORDS],
    }

    unsafe impl Send for SharedMap {}
    unsafe impl Sync for SharedMap {}

    impl SharedMap {
        /// None if it isn't there: then the sound stays as it comes.
        fn open() -> Option<Self> {
            use std::os::windows::io::AsRawHandle;
            let library = std::path::PathBuf::from(library_path()?);
            let file = std::fs::File::open(library.with_file_name(SHARED_FILE)).ok()?;
            unsafe {
                // It keeps the file open.
                let handle = CreateFileMappingW(
                    HANDLE(file.as_raw_handle()),
                    None,
                    PAGE_READONLY,
                    0,
                    SHARED_BYTES as u32,
                    None,
                )
                .ok()?;
                let view = MapViewOfFile(handle, FILE_MAP_READ, 0, 0, SHARED_BYTES);
                if view.Value.is_null() {
                    let _ = CloseHandle(handle);
                    return None;
                }
                // So that reading it never waits for the disk.
                let _ = VirtualLock(view.Value, SHARED_BYTES);
                Some(Self { handle, ptr: view.Value.cast_const().cast() })
            }
        }

        fn is_spatial(map: &Option<Self>) -> bool {
            map.as_ref().is_some_and(|m| !shared_is_plain(m.words()))
        }

        fn gains(map: &Option<Self>) -> [f32; 5] {
            map.as_ref().map(|m| shared_gains(m.words())).unwrap_or_default()
        }

        fn words(&self) -> &[AtomicU32; WORDS] {
            unsafe { &*self.ptr }
        }
    }

    impl Drop for SharedMap {
        fn drop(&mut self) {
            unsafe {
                let _ = UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS {
                    Value: self.ptr.cast_mut().cast(),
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

    impl DspInner {
        fn restart(&mut self) {
            if self.shared.is_none() {
                self.shared = SharedMap::open();
            }
            self.processor = SoundProcessor::new(
                self.sample_rate,
                SharedMap::is_spatial(&self.shared),
                SharedMap::gains(&self.shared),
            );
        }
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
            let mut inner = DspInner {
                sample_rate: 48_000,
                processor: SoundProcessor::new(48_000, false, [0.0; 5]),
                shared: None,
            };
            inner.restart();
            Self { locked: AtomicBool::new(false), inner: UnsafeCell::new(inner) }
        }

        /// Stereo, in the numbers Windows mixes with.
        unsafe fn is_supported(format: Option<&IAudioMediaType>) -> bool {
            let Some(format) = format.map(|f| f.GetAudioFormat()).filter(|f| !f.is_null()) else {
                return false;
            };
            let fmt: WAVEFORMATEX = format.read_unaligned();
            let is_float = match fmt.wFormatTag {
                WAVE_FORMAT_EXTENSIBLE if fmt.cbSize >= 22 => {
                    let subtype =
                        format.cast::<WAVEFORMATEXTENSIBLE>().read_unaligned().SubFormat;
                    subtype == KSDATAFORMAT_SUBTYPE_IEEE_FLOAT
                }
                tag => tag == WAVE_FORMAT_IEEE_FLOAT as u16,
            };
            is_float
                && fmt.nChannels == 2
                && fmt.wBitsPerSample == 32
                && matches!(fmt.nSamplesPerSec, 44_100 | 48_000)
        }

        unsafe fn answer(format: Option<&IAudioMediaType>) -> windows::core::Result<IAudioMediaType> {
            let wanted = format.ok_or(E_POINTER)?;
            if Self::is_supported(Some(wanted)) {
                Ok(wanted.clone())
            } else {
                Err(APOERR_FORMAT_NOT_SUPPORTED.into())
            }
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
                unsafe { (*self.inner.get()).restart() };
            }
            Ok(())
        }

        fn GetLatency(&self) -> windows::core::Result<i64> {
            // Each ear hears the sound as it comes: nothing waits for the next one.
            Ok(0)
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
                p.Flags = FLAGS;
                for (i, c) in NAME.encode_utf16().take(p.szFriendlyName.len() - 1).enumerate() {
                    p.szFriendlyName[i] = c;
                }
                for (i, c) in COPYRIGHT.encode_utf16().take(p.szCopyrightInfo.len() - 1).enumerate()
                {
                    p.szCopyrightInfo[i] = c;
                }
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
            Ok(())
        }

        fn IsInputFormatSupported(
            &self,
            _poppositeformat: Option<&IAudioMediaType>,
            prequestedinputformat: Option<&IAudioMediaType>,
        ) -> windows::core::Result<IAudioMediaType> {
            unsafe { PodStudioApo::answer(prequestedinputformat) }
        }

        fn IsOutputFormatSupported(
            &self,
            _poppositeformat: Option<&IAudioMediaType>,
            prequestedoutputformat: Option<&IAudioMediaType>,
        ) -> windows::core::Result<IAudioMediaType> {
            unsafe { PodStudioApo::answer(prequestedoutputformat) }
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
                let format = (*desc_ptr).pFormat.as_ref();
                if !PodStudioApo::is_supported(format) {
                    return Err(APOERR_FORMAT_NOT_SUPPORTED.into());
                }
                let rate = format.map(|f| (*f.GetAudioFormat()).nSamplesPerSec);
                let inner = &mut *self.inner.get();
                inner.sample_rate = rate.unwrap_or(48_000);
                inner.restart();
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

    fn set_value(path: &str, name: &str, kind: REG_VALUE_TYPE, bytes: &[u8]) -> bool {
        unsafe {
            let mut key = HKEY::default();
            let opened = RegCreateKeyExW(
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
            if opened.is_err() {
                return false;
            }
            let ok = RegSetValueExW(key, &HSTRING::from(name), 0, kind, Some(bytes)).is_ok();
            let _ = RegCloseKey(key);
            ok
        }
    }

    /// An empty name is the key's own value.
    fn set_text(path: &str, name: &str, text: &str) -> bool {
        let bytes: Vec<u8> =
            text.encode_utf16().chain([0]).flat_map(|c| c.to_le_bytes()).collect();
        set_value(path, name, REG_SZ, &bytes)
    }

    fn set_number(path: &str, name: &str, number: u32) -> bool {
        set_value(path, name, REG_DWORD, &number.to_le_bytes())
    }

    fn class_key() -> String {
        format!(r"SOFTWARE\Classes\CLSID\{PODSTUDIO_APO_CLSID_STR}")
    }

    /// Where the audio engine looks for the components it may load.
    fn engine_key() -> String {
        format!(
            r"SOFTWARE\Classes\AudioEngine\AudioProcessingObjects\{PODSTUDIO_APO_CLSID_STR}"
        )
    }

    #[no_mangle]
    pub unsafe extern "system" fn DllRegisterServer() -> HRESULT {
        let Some(dll_path) = library_path() else {
            return E_FAIL;
        };
        let class = class_key();
        let server = format!(r"{class}\InprocServer32");
        let engine = engine_key();
        let interface = format!("{{{:?}}}", IAudioProcessingObject::IID);
        let ok = set_text(&class, "", NAME)
            && set_text(&server, "", &dll_path)
            && set_text(&server, "ThreadingModel", "Both")
            && set_text(&engine, "FriendlyName", NAME)
            && set_text(&engine, "Copyright", COPYRIGHT)
            && set_text(&engine, "APOInterface0", &interface)
            && [
                ("MajorVersion", 3),
                ("MinorVersion", 3),
                ("Flags", FLAGS.0 as u32),
                ("MinInputConnections", 1),
                ("MaxInputConnections", 1),
                ("MinOutputConnections", 1),
                ("MaxOutputConnections", 1),
                ("MaxInstances", u32::MAX),
                ("NumAPOInterfaces", 1),
            ]
            .iter()
            .all(|(name, number)| set_number(&engine, name, *number));
        if ok { S_OK } else { E_FAIL }
    }

    #[no_mangle]
    pub unsafe extern "system" fn DllUnregisterServer() -> HRESULT {
        let _ = RegDeleteTreeW(HKEY_LOCAL_MACHINE, &HSTRING::from(class_key()));
        let _ = RegDeleteTreeW(HKEY_LOCAL_MACHINE, &HSTRING::from(engine_key()));
        S_OK
    }
}
