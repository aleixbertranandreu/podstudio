//! The microphone test: it records, and plays it back.

use super::*;

impl LinuxPodStudioService {
    /// Run a 3-second microphone test: pauses MPRIS media, records with live RMS events,
    /// plays back through the current output, and resumes exact previously playing players.
    pub async fn run_mic_test(&self) -> Result<(), Failure> {
        if self.mic_test_running.swap(true, Ordering::AcqRel) {
            return Ok(());
        }
        let result = self.mic_test().await;
        self.mic_test_running.store(false, Ordering::Release);
        if result.is_err() {
            let _ = self.events.send(PodStudioEvent::MicTest(MicTestProgress {
                phase: "error".into(),
                level: 0.0,
                progress: 0.0,
            }));
        }
        result
    }

    pub(super) async fn mic_test(&self) -> Result<(), Failure> {
        let playing = mpris::get_playing_players().await;
        if !playing.is_empty() {
            mpris::pause_players(&playing).await;
        }

        let tmp_wav = config::make_runtime_dir()
            .map_err(|_| Failure::MicFailed)?
            .join("mic_test.wav");
        let events = self.events.clone();
        let _busy = self.audio_lock.lock().await;
        let source = {
            let s = self.shared.lock().unwrap();
            s.audio.default_source.clone()
        };

        let rec_res = tokio::task::spawn_blocking(move || -> Result<std::path::PathBuf, String> {
            use std::io::Read;
            use std::process::{Command, Stdio};

            let mut child = Command::new("pw-record")
                .args(["--target", if source.is_empty() { "auto" } else { &source }])
                .args(["--rate", "16000", "--channels", "1", "--format", "s16", "-"])
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|e| format!("pw-record unavailable: {e}"))?;

            let mut stdout = child.stdout.take().ok_or("No stdout")?;
            let total_bytes = 16000 * 2 * 3; // 3 seconds 16kHz mono s16le
            let mut pcm = Vec::with_capacity(total_bytes);
            let mut chunk = [0u8; 1600]; // 50ms chunks (20fps meter)

            while pcm.len() < total_bytes {
                match stdout.read(&mut chunk) {
                    Ok(0) => break,
                    Ok(n) => {
                        pcm.extend_from_slice(&chunk[..n]);
                        let mut sq_sum = 0.0f64;
                        let samples = n / 2;
                        for i in 0..samples {
                            let s = i16::from_le_bytes([chunk[i * 2], chunk[i * 2 + 1]]) as f64;
                            sq_sum += s * s;
                        }
                        let rms = if samples > 0 {
                            (sq_sum / samples as f64).sqrt() / 32768.0
                        } else {
                            0.0
                        };
                        let level = (rms as f32 * 4.2).clamp(0.0, 1.0);
                        let progress = (pcm.len() as f32 / total_bytes as f32).clamp(0.0, 1.0);
                        let _ = events.send(PodStudioEvent::MicTest(MicTestProgress {
                            phase: "recording".into(),
                            level,
                            progress,
                        }));
                    }
                    Err(_) => break,
                }
            }
            let _ = child.kill();
            let _ = child.wait();

            // Write minimal valid 16kHz mono WAV header
            let data_len = pcm.len() as u32;
            let mut wav = Vec::with_capacity(44 + pcm.len());
            wav.extend_from_slice(b"RIFF");
            wav.extend_from_slice(&(36 + data_len).to_le_bytes());
            wav.extend_from_slice(b"WAVEfmt ");
            wav.extend_from_slice(&16u32.to_le_bytes());
            wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
            wav.extend_from_slice(&1u16.to_le_bytes()); // mono
            wav.extend_from_slice(&16000u32.to_le_bytes());
            wav.extend_from_slice(&32000u32.to_le_bytes());
            wav.extend_from_slice(&2u16.to_le_bytes());
            wav.extend_from_slice(&16u16.to_le_bytes());
            wav.extend_from_slice(b"data");
            wav.extend_from_slice(&data_len.to_le_bytes());
            wav.extend_from_slice(&pcm);
            fs::write(&tmp_wav, &wav).map_err(|e| e.to_string())?;

            let _ = events.send(PodStudioEvent::MicTest(MicTestProgress {
                phase: "playing".into(),
                level: 0.0,
                progress: 1.0,
            }));

            if pcm.is_empty() {
                return Err("nothing recorded".into());
            }

            let _ = Command::new("pw-play")
                .arg(&tmp_wav)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();

            let _ = fs::remove_file(&tmp_wav);
            let _ = events.send(PodStudioEvent::MicTest(MicTestProgress {
                phase: "done".into(),
                level: 0.0,
                progress: 1.0,
            }));
            Ok(tmp_wav)
        })
        .await;

        if !playing.is_empty() {
            mpris::resume_players(&playing).await;
        }

        match rec_res {
            Ok(Ok(_)) => Ok(()),
            _ => Err(Failure::MicFailed),
        }
    }
}
