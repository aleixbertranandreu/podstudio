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
use std::sync::{Arc, Mutex};

/// Inside `%ProgramData%`. The same as in `drivers/windows-apo`.
pub const SHARED_FILE: &str = r"PodStudio\sound.bin";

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
    fn open() -> Option<Self> {
        use std::os::windows::io::AsRawHandle;
        use windows::Win32::Foundation::{CloseHandle, HANDLE};
        use windows::Win32::System::Memory::{
            CreateFileMappingW, MapViewOfFile, FILE_MAP_ALL_ACCESS, PAGE_READWRITE,
        };

        let path = std::path::PathBuf::from(std::env::var_os("ProgramData")?).join(SHARED_FILE);
        std::fs::create_dir_all(path.parent()?).ok()?;
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)
            .map_err(|err| eprintln!("[sound] {}: {err}", path.display()))
            .ok()?;
        unsafe {
            // It makes the file as long as needed, and keeps it open.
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
    fn open() -> Option<Self> {
        Some(Self { words: Box::new(std::array::from_fn(|_| AtomicU32::new(0))) })
    }

    fn words(&self) -> &[AtomicU32; WORDS] {
        &self.words
    }
}

/// What the audio component reads.
pub struct Head {
    shm: Option<SharedMemory>,
    count: Mutex<u32>,
}

impl Head {
    pub fn new() -> Arc<Self> {
        let head = Self { shm: SharedMemory::open(), count: Mutex::new(0) };
        head.leave();
        Arc::new(head)
    }

    /// Leaves the sound as it comes.
    pub fn leave(&self) {
        if let Some(shm) = &self.shm {
            shared_write_controls(shm.words(), false, [0.0; 5]);
        }
    }

    pub fn write(&self, turn: Turn, speed: Speed) {
        let Some(shm) = &self.shm else { return };
        let mut count = self.count.lock().unwrap();
        *count = count.wrapping_add(2).max(2);
        shared_write_pose(shm.words(), *count, turn, speed, monotonic_ns());
    }

    pub fn apply(&self, eq: &EqConfig, spatial: SpatialConfig) -> bool {
        let Some(ref shm) = self.shm else {
            return false;
        };
        let gains = if eq.enabled {
            eq.bands_db
                .map(|db| if db.is_finite() { db.clamp(-MAX_DB, MAX_DB) } else { 0.0 })
        } else {
            [0.0; 5]
        };
        shared_write_controls(shm.words(), spatial.enabled, gains);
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
        assert!(component.contains(&format!("SHARED_FILE: &str = r\"{SHARED_FILE}\"")));
        assert!(component.contains(crate::components::PODSTUDIO_APO_CLSID));
    }

    #[test]
    fn says_what_to_do_with_the_sound() {
        let head = Head::new();
        let eq = EqConfig {
            enabled: true,
            bands_db: [20.0, -3.0, 0.0, 1.5, f32::NAN],
            ..Default::default()
        };
        assert!(head.apply(&eq, SpatialConfig { enabled: true, follow: true }));
        let shm = head.shm.as_ref().unwrap();
        assert!(!shared_is_plain(shm.words()));
        assert_eq!(shared_gains(shm.words()), [12.0, -3.0, 0.0, 1.5, 0.0]);

        head.write([0.8, 0.0, 0.6, 0.0], [0.1, -0.2, 0.3]);
        let (turn, speed, _) = shared_read_pose(shm.words()).unwrap();
        assert_eq!((turn, speed), ([0.8, 0.0, 0.6, 0.0], [0.1, -0.2, 0.3]));
        head.leave();
        assert!(shared_is_plain(shm.words()));
        assert_eq!(shared_gains(shm.words()), [0.0; 5]);
    }
}
