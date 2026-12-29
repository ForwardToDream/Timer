//! Built-in pure-Rust harmonic singing-bowl synthesizer and non-blocking player.
//!
//! Synthesizes a gentle 3-partial singing bowl (396 / 792 / 1188 Hz) directly into
//! an in-memory 16-bit PCM WAV buffer, bypassing WebView autoplay-policy locks
//! across Windows, macOS, and Linux with zero external crates or asset files.

use std::f32::consts::TAU;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

const SAMPLE_RATE: u32 = 22_050;
const DURATION_SECS: f32 = 2.8;

static CHIME_WAV: OnceLock<Vec<u8>> = OnceLock::new();
static PLAYING: AtomicBool = AtomicBool::new(false);

struct PlayingGuard;
impl Drop for PlayingGuard {
    fn drop(&mut self) {
        PLAYING.store(false, Ordering::Release);
    }
}

/// Synthesize a 16-bit mono PCM WAV buffer of a gentle harmonic singing-bowl chime.
pub fn synthesize_chime_wav() -> Vec<u8> {
    let num_samples = (SAMPLE_RATE as f32 * DURATION_SECS) as usize;
    let data_bytes = (num_samples * 2) as u32;
    let mut wav = Vec::with_capacity(44 + data_bytes as usize);

    // Standard 44-byte RIFF/WAVE PCM header (1 channel, 16-bit signed LE)
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    wav.extend_from_slice(b"WAVE");
    wav.extend_from_slice(b"fmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
    wav.extend_from_slice(&1u16.to_le_bytes()); // mono
    wav.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    wav.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes()); // byte rate
    wav.extend_from_slice(&2u16.to_le_bytes()); // block align
    wav.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_bytes.to_le_bytes());

    const PARTIALS: [(f32, f32, f32); 3] = [
        (396.0, 0.24, 2.8),
        (792.0, 0.09, 2.0),
        (1188.0, 0.035, 1.35),
    ];
    const ATTACK_SECS: f32 = 0.032;

    for i in 0..num_samples {
        let t = i as f32 / SAMPLE_RATE as f32;
        let attack = (t / ATTACK_SECS).min(1.0);
        // Smooth cosine fade-out on the last 40ms to guarantee zero click
        let tail = ((DURATION_SECS - t) / 0.04).clamp(0.0, 1.0);

        let mut sample = 0.0_f32;
        for (freq, gain, decay) in PARTIALS {
            let env = (-t * 6.5 / decay).exp();
            sample += (TAU * freq * t).sin() * gain * env;
        }
        let pcm = (sample * attack * tail).clamp(-1.0, 1.0);
        let quantized = (pcm * i16::MAX as f32).round() as i16;
        wav.extend_from_slice(&quantized.to_le_bytes());
    }

    wav
}

fn cached_chime_wav() -> &'static [u8] {
    CHIME_WAV.get_or_init(synthesize_chime_wav).as_slice()
}

/// Play the built-in singing-bowl chime asynchronously on a background thread.
pub fn play_chime() {
    if PLAYING.swap(true, Ordering::AcqRel) {
        return;
    }
    let wav = cached_chime_wav();
    let _ = std::thread::Builder::new()
        .name("restpulse-chime".into())
        .spawn(move || {
            let _guard = PlayingGuard;
            play_wav_blocking(wav);
        });
}

#[cfg(target_os = "windows")]
fn play_wav_blocking(wav: &'static [u8]) {
    use std::ffi::c_void;
    use std::ptr;

    const SND_SYNC: u32 = 0x0000;
    const SND_NODEFAULT: u32 = 0x0002;
    const SND_MEMORY: u32 = 0x0004;

    #[link(name = "winmm")]
    extern "system" {
        fn PlaySoundW(psz_sound: *const u8, hmod: *mut c_void, fdw_sound: u32) -> i32;
    }

    unsafe {
        PlaySoundW(wav.as_ptr(), ptr::null_mut(), SND_MEMORY | SND_SYNC | SND_NODEFAULT);
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn ensure_cached_wav_file(wav: &[u8]) -> Option<std::path::PathBuf> {
    let path = std::env::temp_dir().join("restpulse_chime_v1.wav");
    let valid = std::fs::metadata(&path)
        .map(|m| m.len() == wav.len() as u64)
        .unwrap_or(false);
    if !valid {
        std::fs::write(&path, wav).ok()?;
    }
    Some(path)
}

#[cfg(target_os = "macos")]
fn play_wav_blocking(wav: &'static [u8]) {
    let Some(path) = ensure_cached_wav_file(wav) else {
        return;
    };
    let _ = std::process::Command::new("/usr/bin/afplay")
        .arg(&path)
        .status();
}

#[cfg(target_os = "linux")]
fn play_wav_blocking(wav: &'static [u8]) {
    use std::process::{Command, Stdio};

    let Some(path) = ensure_cached_wav_file(wav) else {
        return;
    };

    let players: &[(&str, &[&str])] = &[
        ("pw-play", &["--media-role=Notification"]),
        ("paplay", &[]),
        ("aplay", &["-q"]),
    ];

    for &(bin, args) in players {
        if let Ok(status) = Command::new(bin)
            .args(args)
            .arg(&path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
        {
            if status.success() {
                return;
            }
        }
    }
}

#[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
fn play_wav_blocking(_wav: &'static [u8]) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wav_header_and_envelope_valid() {
        let wav = synthesize_chime_wav();
        assert!(wav.len() > 44);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(&wav[36..40], b"data");

        let samples: Vec<i16> = wav[44..]
            .chunks_exact(2)
            .map(|c| i16::from_le_bytes([c[0], c[1]]))
            .collect();
        // Starts silently at sample 0, peaks strongly, decays quietly at end
        assert_eq!(samples[0], 0);
        let peak = samples.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
        assert!(peak > 4_000 && peak < 28_000, "unexpected chime peak {peak}");
        let tail_peak = samples[samples.len() - 400..]
            .iter()
            .map(|s| s.unsigned_abs())
            .max()
            .unwrap_or(0);
        assert!(tail_peak < 400, "chime tail should fade cleanly, got {tail_peak}");
    }

    #[test]
    fn perf_budget_synthesize_under_40ms() {
        let start = std::time::Instant::now();
        let wav = synthesize_chime_wav();
        let elapsed = start.elapsed();
        assert!(wav.len() > 100_000);
        assert!(
            elapsed.as_millis() < 40,
            "chime synthesis took {}ms (budget < 40ms)",
            elapsed.as_millis()
        );
    }
}
