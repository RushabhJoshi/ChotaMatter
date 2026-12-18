use std::io::Cursor;
#[cfg(target_os = "linux")]
use std::io::Write;
#[cfg(target_os = "linux")]
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use rodio::{Decoder, Source};

#[allow(dead_code)]
pub const SOUND_THROTTLE_DURATION: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NotificationSound {
    Bing,
    Crackle,
    Down,
    Hello,
    Ripple,
    Upstairs,
}

impl NotificationSound {
    pub const ALL: [Self; 6] = [
        Self::Bing,
        Self::Crackle,
        Self::Down,
        Self::Hello,
        Self::Ripple,
        Self::Upstairs,
    ];

    pub fn from_str_or_default(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "" | "default" | "bing" => Self::Bing,
            "crackle" => Self::Crackle,
            "down" => Self::Down,
            "hello" => Self::Hello,
            "ripple" => Self::Ripple,
            "upstairs" => Self::Upstairs,
            _ => Self::Bing,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Bing => "Bing",
            Self::Crackle => "Crackle",
            Self::Down => "Down",
            Self::Hello => "Hello",
            Self::Ripple => "Ripple",
            Self::Upstairs => "Upstairs",
        }
    }

    pub fn mp3_bytes(self) -> &'static [u8] {
        match self {
            Self::Bing => include_bytes!("../assets/sounds/bing.mp3"),
            Self::Crackle => include_bytes!("../assets/sounds/crackle.mp3"),
            Self::Down => include_bytes!("../assets/sounds/down.mp3"),
            Self::Hello => include_bytes!("../assets/sounds/hello.mp3"),
            Self::Ripple => include_bytes!("../assets/sounds/ripple.mp3"),
            Self::Upstairs => include_bytes!("../assets/sounds/upstairs.mp3"),
        }
    }
}

#[allow(dead_code)]
#[derive(Debug, Default)]
pub struct SoundThrottle {
    last_played: Option<Instant>,
}

#[allow(dead_code)]
impl SoundThrottle {
    pub fn new() -> Self {
        Self { last_played: None }
    }

    pub fn should_play_at(&mut self, now: Instant) -> bool {
        match self.last_played {
            Some(prev) if now.saturating_duration_since(prev) < SOUND_THROTTLE_DURATION => false,
            _ => {
                self.last_played = Some(now);
                true
            }
        }
    }

    pub fn should_play(&mut self) -> bool {
        self.should_play_at(Instant::now())
    }
}

#[allow(dead_code)]
fn global_sound_throttle() -> &'static Mutex<SoundThrottle> {
    static THROTTLE: OnceLock<Mutex<SoundThrottle>> = OnceLock::new();
    THROTTLE.get_or_init(|| Mutex::new(SoundThrottle::new()))
}

pub fn preview_notification_sound(sound: NotificationSound) {
    spawn_sound_playback(sound);
}

#[allow(dead_code)]
pub fn play_notification_sound_throttled(sound: NotificationSound) {
    let allowed = global_sound_throttle()
        .lock()
        .map(|mut t| t.should_play())
        .unwrap_or(false);
    if allowed {
        spawn_sound_playback(sound);
    }
}

fn spawn_sound_playback(sound: NotificationSound) {
    std::thread::spawn(move || {
        play_sound_blocking(sound);
    });
}

#[cfg(target_os = "linux")]
fn play_sound_blocking(sound: NotificationSound) {
    let bytes = sound.mp3_bytes();
    let temp_path = std::env::temp_dir().join(format!(
        "chotamatter-sound-{}.mp3",
        sound.as_str().to_ascii_lowercase()
    ));
    let wrote_temp = if temp_path.exists() {
        true
    } else {
        std::fs::write(&temp_path, bytes).is_ok()
    };

    if wrote_temp {
        for player in ["pw-play", "paplay"] {
            if let Ok(status) = Command::new(player)
                .arg(&temp_path)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                && status.success()
            {
                return;
            }
        }
    }

    // Fallback: decode MP3 to WAV in memory and pipe to `aplay`.
    let Some(wav_bytes) = decode_mp3_to_wav(bytes) else {
        return;
    };
    if let Ok(mut child) = Command::new("aplay")
        .args(["-q", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(&wav_bytes);
        }
        let _ = child.wait();
    }
}

#[cfg(not(target_os = "linux"))]
fn play_sound_blocking(sound: NotificationSound) {
    let Ok(mut device_sink) = rodio::DeviceSinkBuilder::open_default_sink() else {
        return;
    };
    device_sink.log_on_drop(false);
    let player = rodio::Player::connect_new(device_sink.mixer());
    let Ok(source) = Decoder::new(Cursor::new(sound.mp3_bytes())) else {
        return;
    };
    player.append(source);
    player.sleep_until_end();
}

pub fn decode_mp3_to_wav(mp3_bytes: &'static [u8]) -> Option<Vec<u8>> {
    let decoder = Decoder::new(Cursor::new(mp3_bytes)).ok()?;
    let channels = decoder.channels().get();
    let sample_rate = decoder.sample_rate().get();
    let samples: Vec<i16> = decoder
        .map(|s| (s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16)
        .collect();
    if samples.is_empty() {
        return None;
    }

    let data_len = (samples.len() * 2) as u32;
    let byte_rate = sample_rate * channels as u32 * 2;
    let block_align = channels * 2;
    let mut wav = Vec::with_capacity(44 + data_len as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_len).to_le_bytes());
    wav.extend_from_slice(b"WAVE");
    wav.extend_from_slice(b"fmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
    wav.extend_from_slice(&channels.to_le_bytes());
    wav.extend_from_slice(&sample_rate.to_le_bytes());
    wav.extend_from_slice(&byte_rate.to_le_bytes());
    wav.extend_from_slice(&block_align.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        wav.extend_from_slice(&s.to_le_bytes());
    }
    Some(wav)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notification_sound_resolves_default_and_known_names_to_bing_fallback() {
        assert_eq!(
            NotificationSound::from_str_or_default("default"),
            NotificationSound::Bing
        );
        assert_eq!(
            NotificationSound::from_str_or_default("Default"),
            NotificationSound::Bing
        );
        assert_eq!(
            NotificationSound::from_str_or_default(""),
            NotificationSound::Bing
        );
        assert_eq!(
            NotificationSound::from_str_or_default("unknown"),
            NotificationSound::Bing
        );
        assert_eq!(
            NotificationSound::from_str_or_default("Bing"),
            NotificationSound::Bing
        );
        assert_eq!(
            NotificationSound::from_str_or_default("Crackle"),
            NotificationSound::Crackle
        );
        assert_eq!(
            NotificationSound::from_str_or_default("Down"),
            NotificationSound::Down
        );
        assert_eq!(
            NotificationSound::from_str_or_default("Hello"),
            NotificationSound::Hello
        );
        assert_eq!(
            NotificationSound::from_str_or_default("Ripple"),
            NotificationSound::Ripple
        );
        assert_eq!(
            NotificationSound::from_str_or_default("Upstairs"),
            NotificationSound::Upstairs
        );
    }

    #[test]
    fn all_six_bundled_sounds_decode_cleanly() {
        for sound in NotificationSound::ALL {
            let bytes = sound.mp3_bytes();
            assert!(
                !bytes.is_empty(),
                "{} bytes should not be empty",
                sound.as_str()
            );
            let wav = decode_mp3_to_wav(bytes);
            assert!(wav.is_some(), "{} should decode to WAV", sound.as_str());
        }
    }

    #[test]
    fn sound_throttle_enforces_three_second_window() {
        let mut throttle = SoundThrottle::new();
        let t0 = Instant::now();
        assert!(throttle.should_play_at(t0));
        assert!(!throttle.should_play_at(t0 + Duration::from_millis(500)));
        assert!(!throttle.should_play_at(t0 + Duration::from_millis(2999)));
        assert!(throttle.should_play_at(t0 + Duration::from_secs(3)));
        assert!(!throttle.should_play_at(t0 + Duration::from_secs(4)));
        assert!(throttle.should_play_at(t0 + Duration::from_secs(6)));
    }
}
