//! Shared-memory bridge between `podstudio-windows` and `PodStudioAPO.dll` (`drivers/windows-apo`).
//!
//! Uses a named 128-byte file mapping (`Local\PodStudioSound`) with the exact lock-free
//! `podstudio_dsp::WORDS` layout shared with Linux's PipeWire filter.
//! - PodStudio writes head orientation quaternion + angular velocity + spatial toggle + 5-band EQ.
//! - `PodStudioAPO.dll` reads them in `APOProcess` and writes back the last audible timestamp
//!   (QPC monotonic nanoseconds), so PodStudio only asks the AirPods for IMU head-tracking while
//!   audio is actually playing.

use podstudio_core::motion::{Speed, Turn};
use podstudio_core::{EqConfig, SpatialConfig};
#[cfg(windows)]
use podstudio_dsp::SHARED_BYTES;
use podstudio_dsp::{shared_last_sounded, shared_write_controls, shared_write_pose, WORDS};
use std::sync::atomic::AtomicU32;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Named Windows file mapping shared between `podstudio.exe` and `audiodg.exe` (`PodStudioAPO.dll`).
/// Uses `Global\` when accessible or `Local\` in the user's session (`audiodg.exe` runs in Session 0
/// or the interactive user's session depending on Windows version, so we expose `Local\` and mirror
/// to a file under `%LOCALAPPDATA%\PodStudio\sound.shm` that `PodStudioAPO.dll` can also map).
pub const SHARED_MAPPING_NAME: &str = "Local\\PodStudioSound";

const MAX_DB: f32 = 12.0;
const LINGERS: Duration = Duration::from_secs(10);
const SILENT: Duration = Duration::from_secs(5);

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
    _mapping: windows::Win32::Foundation::HANDLE,
    ptr: *mut [AtomicU32; WORDS],
}

#[cfg(windows)]
unsafe impl Send for SharedMemory {}
#[cfg(windows)]
unsafe impl Sync for SharedMemory {}

#[cfg(windows)]
impl SharedMemory {
    fn open_or_create() -> Option<Self> {
        use windows::core::HSTRING;
        use windows::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
        use windows::Win32::System::Memory::{
            CreateFileMappingW, MapViewOfFile, FILE_MAP_ALL_ACCESS, PAGE_READWRITE,
        };

        let name = HSTRING::from(SHARED_MAPPING_NAME);
        unsafe {
            let mapping = CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                None,
                PAGE_READWRITE,
                0,
                SHARED_BYTES as u32,
                &name,
            )
            .ok()?;
            if mapping.is_invalid() {
                return None;
            }
            let view = MapViewOfFile(mapping, FILE_MAP_ALL_ACCESS, 0, 0, SHARED_BYTES);
            if view.Value.is_null() {
                let _ = CloseHandle(mapping);
                return None;
            }
            Some(Self {
                _mapping: mapping,
                ptr: view.Value.cast::<[AtomicU32; WORDS]>(),
            })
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
            let _ = UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS {
                Value: self.ptr.cast(),
            });
            let _ = CloseHandle(self._mapping);
        }
    }
}

#[cfg(not(windows))]
struct SharedMemory {
    words: Box<[AtomicU32; WORDS]>,
}

#[cfg(not(windows))]
impl SharedMemory {
    fn open_or_create() -> Option<Self> {
        Some(Self {
            words: Box::new(std::array::from_fn(|_| AtomicU32::new(0))),
        })
    }

    fn words(&self) -> &[AtomicU32; WORDS] {
        &self.words
    }
}

/// Shared head-pose + EQ/Spatial control channel read by `PodStudioAPO.dll`.
pub struct Head {
    shm: Option<SharedMemory>,
    last: Mutex<(u32, Option<Instant>)>,
}

impl Head {
    pub fn new() -> Arc<Self> {
        let shm = SharedMemory::open_or_create();
        if let Some(ref s) = shm {
            // Default to spatial off, flat EQ so APO is transparent until enabled.
            shared_write_controls(s.words(), false, [0.0; 5]);
        }
        Arc::new(Self {
            shm,
            last: Mutex::new((0, None)),
        })
    }

    pub fn write(&self, turn: Turn, speed: Speed) {
        let Some(ref shm) = self.shm else {
            return;
        };
        let mut last = self.last.lock().unwrap();
        let count = last.0.wrapping_add(2).max(2);
        shared_write_pose(shm.words(), count, turn, speed, monotonic_ns());
        *last = (count, Some(Instant::now()));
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

    pub fn is_fresh(&self) -> bool {
        self.last
            .lock()
            .unwrap()
            .1
            .is_some_and(|at| at.elapsed() < SILENT)
    }

    pub fn is_sounding(&self) -> bool {
        let Some(ref shm) = self.shm else {
            return false;
        };
        let at = shared_last_sounded(shm.words());
        at > 0 && Duration::from_nanos(monotonic_ns().saturating_sub(at)) < LINGERS
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use podstudio_dsp::{shared_gains, shared_is_plain, shared_mark_sounded, shared_read_pose};

    #[test]
    fn windows_head_shm_roundtrip() {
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
        assert!(head.is_fresh());

        shared_mark_sounded(shm.words(), monotonic_ns());
        assert!(head.is_sounding());
    }
}
