//! What `PodStudioAPO.dll` needs to know: where the head points, and what Spatial Audio and the
//! equalizer are set to.
//!
//! The component runs inside Windows' audio engine, as another user and in another session,
//! where nothing named by this app can be seen. A small file both of them map is how they meet.
//! The component only reads it. Its contents are described in `podstudio_dsp`.

use podstudio_core::motion::{Speed, Turn};
use podstudio_core::{EqConfig, SpatialConfig};
#[cfg(windows)]
use podstudio_dsp::SHARED_BYTES;
use podstudio_dsp::{shared_write_controls, shared_write_pose, WORDS};
use std::sync::atomic::AtomicU32;
#[cfg(windows)]
use std::sync::atomic::Ordering;
use std::sync::Mutex;

/// Beside the component, which `podstudio setup` puts where only administrators can write. This
/// file is the exception: see `make`. The same name as in `drivers/windows-apo`.
pub const SHARED_FILE: &str = "sound.bin";

const MAX_DB: f32 = 12.0;

/// The clock of the audio engine.
#[cfg(windows)]
pub fn monotonic_ns() -> u64 {
    use std::sync::OnceLock;
    use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};

    static FREQ: OnceLock<u64> = OnceLock::new();
    let freq = *FREQ.get_or_init(|| {
        let mut f = 0i64;
        unsafe {
            let _ = QueryPerformanceFrequency(&mut f);
        }
        (f.max(1)) as u64
    });
    let mut counter = 0i64;
    unsafe {
        let _ = QueryPerformanceCounter(&mut counter);
    }
    let c = counter.max(0) as u128;
    ((c * 1_000_000_000u128) / u128::from(freq)) as u64
}

#[cfg(not(windows))]
pub fn monotonic_ns() -> u64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0)
}

/// Makes the file, as administrator. Whoever is using the computer can write in it, and the audio
/// engine reads it. It starts leaving the sound as it comes.
#[cfg(windows)]
pub fn make(path: &std::path::Path) -> Result<(), String> {
    use crate::security::Permissions;
    use std::io::Write;
    use std::os::windows::io::FromRawHandle;
    use windows::core::HSTRING;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, CREATE_NEW, FILE_ATTRIBUTE_NORMAL, FILE_GENERIC_WRITE, FILE_SHARE_NONE,
    };
    if path.exists() {
        return Ok(());
    }
    let who = Permissions::new("D:P(A;;FA;;;SY)(A;;FA;;;BA)(A;;FRFW;;;IU)(A;;FR;;;LS)(A;;FR;;;BU)")
        .ok_or("SDDL")?;
    let made = unsafe {
        CreateFileW(
            &HSTRING::from(path),
            FILE_GENERIC_WRITE.0,
            FILE_SHARE_NONE,
            Some(who.as_ptr()),
            CREATE_NEW,
            FILE_ATTRIBUTE_NORMAL,
            HANDLE::default(),
        )
    };
    let handle = made.map_err(|err| format!("{}: {err}", path.display()))?;
    let mut file = unsafe { std::fs::File::from_raw_handle(handle.0) };
    let words: [AtomicU32; WORDS] = std::array::from_fn(|_| AtomicU32::new(0));
    shared_write_controls(&words, false, [0.0; 5]);
    let bytes: Vec<u8> = words.iter().flat_map(|word| word.load(Ordering::Relaxed).to_le_bytes()).collect();
    file.write_all(&bytes).map_err(|err| err.to_string())
}

#[cfg(windows)]
struct SharedMemory {
    mapping: windows::Win32::Foundation::HANDLE,
    ptr: *mut [AtomicU32; WORDS],
}

#[cfg(windows)]
unsafe impl Send for SharedMemory {}
#[cfg(windows)]
unsafe impl Sync for SharedMemory {}

#[cfg(windows)]
impl SharedMemory {
    /// None if the component isn't there.
    fn open(path: &std::path::Path) -> Option<Self> {
        use std::os::windows::io::AsRawHandle;
        use windows::Win32::Foundation::{CloseHandle, HANDLE};
        use windows::Win32::System::Memory::{
            CreateFileMappingW, MapViewOfFile, FILE_MAP_ALL_ACCESS, PAGE_READWRITE,
        };

        let file = std::fs::OpenOptions::new().read(true).write(true).open(path).ok()?;
        unsafe {
            // It keeps the file open.
            let mapping = CreateFileMappingW(
                HANDLE(file.as_raw_handle()),
                None,
                PAGE_READWRITE,
                0,
                SHARED_BYTES as u32,
                None,
            )
            .ok()?;
            let view = MapViewOfFile(mapping, FILE_MAP_ALL_ACCESS, 0, 0, SHARED_BYTES);
            if view.Value.is_null() {
                let _ = CloseHandle(mapping);
                return None;
            }
            Some(Self { mapping, ptr: view.Value.cast() })
        }
    }

    fn words(&self) -> &[AtomicU32; WORDS] {
        unsafe { &*self.ptr }
    }
}

#[cfg(windows)]
impl Drop for SharedMemory {
    fn drop(&mut self) {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Memory::{UnmapViewOfFile, MEMORY_MAPPED_VIEW_ADDRESS};
        unsafe {
            let _ = UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS { Value: self.ptr.cast() });
            let _ = CloseHandle(self.mapping);
        }
    }
}

#[cfg(not(windows))]
struct SharedMemory {
    words: Box<[AtomicU32; WORDS]>,
}

#[cfg(not(windows))]
impl SharedMemory {
    fn open(_path: &std::path::Path) -> Option<Self> {
        Some(Self { words: Box::new(std::array::from_fn(|_| AtomicU32::new(0))) })
    }

    fn words(&self) -> &[AtomicU32; WORDS] {
        &self.words
    }
}

/// What the audio component reads.
#[derive(Default)]
pub struct Head(Mutex<Shared>);

#[derive(Default)]
struct Shared {
    memory: Option<SharedMemory>,
    /// Goes up with each position of the head.
    count: u32,
}

impl Head {
    /// Opens the file when the component appears, and lets go of it when it's removed, which
    /// couldn't delete it otherwise. True if it has just opened it.
    pub fn follow(&self, installed: bool) -> bool {
        #[cfg(windows)]
        let path = crate::setup::safe_folder().map(|folder| folder.join(SHARED_FILE));
        #[cfg(not(windows))]
        let path = Ok::<_, String>(std::path::PathBuf::new());
        path.is_ok_and(|path| self.follow_at(installed, &path))
    }

    fn follow_at(&self, installed: bool, path: &std::path::Path) -> bool {
        let mut shared = self.0.lock().unwrap();
        if shared.memory.is_some() == installed {
            return false;
        }
        shared.memory = installed.then(|| SharedMemory::open(path)).flatten();
        shared.memory.is_some()
    }

    /// Leaves the sound as it comes.
    pub fn leave(&self) {
        if let Some(memory) = &self.0.lock().unwrap().memory {
            shared_write_controls(memory.words(), false, [0.0; 5]);
        }
    }

    pub fn write(&self, turn: Turn, speed: Speed) {
        let mut shared = self.0.lock().unwrap();
        shared.count = shared.count.wrapping_add(2).max(2);
        if let Some(memory) = &shared.memory {
            shared_write_pose(memory.words(), shared.count, turn, speed, monotonic_ns());
        }
    }

    pub fn apply(&self, eq: &EqConfig, spatial: SpatialConfig) -> bool {
        let shared = self.0.lock().unwrap();
        let Some(memory) = &shared.memory else {
            return false;
        };
        let gains = if eq.enabled {
            eq.bands_db
                .map(|db| if db.is_finite() { db.clamp(-MAX_DB, MAX_DB) } else { 0.0 })
        } else {
            [0.0; 5]
        };
        shared_write_controls(memory.words(), spatial.enabled, gains);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use podstudio_dsp::{shared_gains, shared_is_plain, shared_read_pose};

    /// The other end is in another program, which can't use this one's code.
    #[test]
    fn the_component_reads_the_same_file() {
        let component = include_str!("../../../drivers/windows-apo/src/lib.rs");
        assert!(component.contains(&format!("SHARED_FILE: &str = \"{SHARED_FILE}\"")));
        assert!(component.contains(crate::components::PODSTUDIO_APO_CLSID));
    }

    #[test]
    fn says_what_to_do_with_the_sound() {
        let path = std::env::temp_dir().join(format!("podstudio-{}.bin", std::process::id()));
        #[cfg(windows)]
        make(&path).unwrap();
        let head = Head::default();
        assert!(!head.apply(&EqConfig::default(), SpatialConfig::default()));
        assert!(head.follow_at(true, &path));
        assert!(!head.follow_at(true, &path));
        #[cfg(windows)]
        assert!(shared_is_plain(head.0.lock().unwrap().memory.as_ref().unwrap().words()));
        let eq = EqConfig {
            enabled: true,
            bands_db: [20.0, -3.0, 0.0, 1.5, f32::NAN],
            ..Default::default()
        };
        assert!(head.apply(&eq, SpatialConfig { enabled: true, follow: true }));
        let heard = |check: fn(&[AtomicU32; WORDS])| {
            check(head.0.lock().unwrap().memory.as_ref().unwrap().words())
        };
        heard(|words| {
            assert!(!shared_is_plain(words));
            assert_eq!(shared_gains(words), [12.0, -3.0, 0.0, 1.5, 0.0]);
        });

        head.write([0.8, 0.0, 0.6, 0.0], [0.1, -0.2, 0.3]);
        heard(|words| {
            let (turn, speed, _) = shared_read_pose(words).unwrap();
            assert_eq!((turn, speed), ([0.8, 0.0, 0.6, 0.0], [0.1, -0.2, 0.3]));
        });
        head.leave();
        heard(|words| {
            assert!(shared_is_plain(words));
            assert_eq!(shared_gains(words), [0.0; 5]);
        });
        head.follow_at(false, &path);
        #[cfg(windows)]
        std::fs::remove_file(&path).unwrap();
    }
}
