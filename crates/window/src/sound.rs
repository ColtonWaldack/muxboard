//! The sounds that say an agent needs you. They are made here, note by note, so there are no audio
//! files.

use muxboard_core::config::Sound;
use std::f32::consts::TAU;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const RATE: u32 = 44_100;
/// A sudden start would crackle.
const ATTACK: f32 = 0.005;
/// Several agents can finish at once.
const AGAIN: Duration = Duration::from_millis(400);

#[derive(Clone, Copy)]
enum Wave {
    Sine,
    Triangle,
}
use Wave::{Sine, Triangle};

/// A note starts `at` this many seconds, glides from `from` to `to` hertz, and is gone after `fade`.
struct Note {
    at: f32,
    from: f32,
    to: f32,
    fade: f32,
    loud: f32,
    wave: Wave,
}

const fn note(at: f32, hz: f32, fade: f32, loud: f32, wave: Wave) -> Note {
    Note { at, from: hz, to: hz, fade, loud, wave }
}

const fn glide(at: f32, from: f32, to: f32, fade: f32, loud: f32, wave: Wave) -> Note {
    Note { at, from, to, fade, loud, wave }
}

/// The sounds that can be chosen, apart from none and the system's own.
pub const OWN: [Sound; 8] =
    [Sound::Chime, Sound::Bell, Sound::Ping, Sound::Marimba, Sound::Pluck, Sound::Knock, Sound::Pop, Sound::Rise];

fn notes(sound: Sound) -> &'static [Note] {
    match sound {
        Sound::None | Sound::System => &[],
        Sound::Chime => &const { [note(0.0, 659.0, 0.6, 0.3, Sine), note(0.13, 988.0, 1.0, 0.3, Sine)] },
        Sound::Bell => &const { [note(0.0, 880.0, 1.6, 0.28, Sine), note(0.0, 2429.0, 0.9, 0.12, Sine), note(0.0, 4752.0, 0.4, 0.05, Sine)] },
        Sound::Ping => &const { [note(0.0, 1319.0, 0.7, 0.36, Sine), note(0.0, 2637.0, 0.3, 0.08, Sine)] },
        Sound::Marimba => &const {
            [
                note(0.0, 523.0, 0.35, 0.35, Sine),
                note(0.0, 2093.0, 0.07, 0.1, Sine),
                note(0.12, 659.0, 0.35, 0.35, Sine),
                note(0.12, 2637.0, 0.07, 0.1, Sine),
                note(0.24, 784.0, 0.5, 0.35, Sine),
                note(0.24, 3136.0, 0.07, 0.1, Sine),
            ]
        },
        Sound::Pluck => &const { [note(0.0, 392.0, 0.5, 0.4, Triangle), note(0.15, 587.0, 0.7, 0.4, Triangle)] },
        Sound::Knock => &const { [glide(0.0, 420.0, 150.0, 0.09, 0.85, Triangle), glide(0.17, 420.0, 150.0, 0.12, 0.85, Triangle)] },
        Sound::Pop => &const { [glide(0.0, 300.0, 1100.0, 0.18, 0.85, Sine)] },
        Sound::Rise => &const {
            [
                note(0.0, 440.0, 0.3, 0.33, Triangle),
                note(0.08, 554.0, 0.3, 0.33, Triangle),
                note(0.16, 659.0, 0.3, 0.33, Triangle),
                note(0.24, 880.0, 0.7, 0.4, Triangle),
            ]
        },
    }
}

/// The sound as samples from -1 to 1.
fn samples(sound: Sound) -> Vec<f32> {
    let notes = notes(sound);
    let seconds = notes.iter().map(|note| note.at + note.fade).fold(0.0, f32::max);
    let mut samples = vec![0.0; (seconds * RATE as f32) as usize];
    for Note { at, from, to, fade, loud, wave } in notes {
        let start = (at * RATE as f32) as usize;
        let mut turn = 0.0f32;
        for (n, sample) in samples[start..].iter_mut().enumerate() {
            let time = n as f32 / RATE as f32;
            if time >= *fade {
                break;
            }
            turn = (turn + from * (to / from).powf(time / fade) / RATE as f32).fract();
            let shape = match wave {
                Sine => (turn * TAU).sin(),
                Triangle => 1.0 - 4.0 * ((turn + 0.25).fract() - 0.5).abs(),
            };
            let volume = if time < ATTACK { loud * time / ATTACK } else { loud * (0.0001 / loud).powf((time - ATTACK) / (fade - ATTACK)) };
            *sample += shape * volume;
        }
    }
    samples
}

/// The sound as the contents of a WAV file.
fn wav(sound: Sound) -> Vec<u8> {
    let samples = samples(sound);
    let bytes = samples.len() as u32 * 2;
    let mut wav = Vec::with_capacity(44 + bytes as usize);
    wav.extend(b"RIFF");
    wav.extend((36 + bytes).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend(1u16.to_le_bytes()); // Plain samples,
    wav.extend(1u16.to_le_bytes()); // one channel.
    wav.extend(RATE.to_le_bytes());
    wav.extend((RATE * 2).to_le_bytes());
    wav.extend(2u16.to_le_bytes());
    wav.extend(16u16.to_le_bytes());
    wav.extend(b"data");
    wav.extend(bytes.to_le_bytes());
    wav.extend(samples.iter().flat_map(|sample| ((sample.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes()));
    wav
}

static LAST: Mutex<Option<(Sound, Instant)>> = Mutex::new(None);

/// Plays a sound, in place of the one that is playing.
pub fn play(sound: Sound) {
    if sound == Sound::None {
        return;
    }
    let mut last = LAST.lock().unwrap_or_else(|broken| broken.into_inner());
    if last.is_some_and(|(before, at)| before == sound && at.elapsed() < AGAIN) {
        return;
    }
    *last = Some((sound, Instant::now()));
    system::play(sound);
}

#[cfg(windows)]
mod system {
    use super::{wav, Sound};
    use windows_sys::Win32::Media::Audio::{PlaySoundW, SND_ALIAS, SND_ASYNC, SND_MEMORY, SND_NODEFAULT, SND_SYNC};

    pub fn play(sound: Sound) {
        if sound == Sound::System {
            let name: Vec<u16> = "Notification.Default\0".encode_utf16().collect();
            // SAFETY: the name ends with a zero, and is read before this returns.
            unsafe { PlaySoundW(name.as_ptr(), std::ptr::null_mut(), SND_ALIAS | SND_ASYNC | SND_NODEFAULT) };
            return;
        }
        // On a thread of its own, which keeps the samples for as long as they are played.
        std::thread::spawn(move || {
            let wav = wav(sound);
            // SAFETY: `wav` is a whole WAV file and outlives the call, which waits for the end.
            unsafe { PlaySoundW(wav.as_ptr().cast(), std::ptr::null_mut(), SND_MEMORY | SND_SYNC | SND_NODEFAULT) };
        });
    }
}

#[cfg(target_os = "macos")]
mod system {
    use super::{wav, Sound};
    use objc2::rc::Retained;
    use objc2::AnyThread;
    use objc2_app_kit::{NSBeep, NSSound};
    use objc2_foundation::NSData;
    use std::cell::RefCell;

    thread_local! {
        /// It stops when nobody holds it any more.
        static PLAYING: RefCell<Option<Retained<NSSound>>> = const { RefCell::new(None) };
    }

    pub fn play(sound: Sound) {
        if sound == Sound::System {
            // SAFETY: it has no conditions. It is the alert sound chosen in the system's settings.
            unsafe { NSBeep() };
            return;
        }
        let made = NSSound::initWithData(NSSound::alloc(), &NSData::with_bytes(&wav(sound)));
        PLAYING.with_borrow_mut(|playing| {
            if let Some(before) = playing.take() {
                before.stop();
            }
            if let Some(made) = made {
                made.play();
                *playing = Some(made);
            }
        });
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
mod system {
    pub fn play(_: super::Sound) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_sound_is_heard_and_ends_softly() {
        for sound in OWN {
            let samples = samples(sound);
            let loudest = samples.iter().fold(0.0f32, |most, sample| most.max(sample.abs()));
            assert!((0.25..=1.0).contains(&loudest), "{sound:?} reaches {loudest}");
            assert!(samples[0].abs() < 0.01 && samples.last().unwrap().abs() < 0.01, "{sound:?} would crackle");
            assert!((0.15..2.0).contains(&(samples.len() as f32 / RATE as f32)), "{sound:?}");
        }
        assert!(samples(Sound::None).is_empty());
    }

    #[test]
    fn a_sound_is_a_whole_wav_file() {
        let wav = wav(Sound::Pop);
        let number = |at: usize| u32::from_le_bytes(wav[at..at + 4].try_into().unwrap()) as usize;
        assert_eq!((&wav[..4], &wav[8..16], &wav[36..40]), (&b"RIFF"[..], &b"WAVEfmt "[..], &b"data"[..]));
        assert_eq!((number(4), number(40)), (wav.len() - 8, wav.len() - 44));
    }
}
