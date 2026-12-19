use crate::hook::ToastStatus;
use std::f64::consts::{PI, TAU};
use std::path::PathBuf;
use windows::core::PCWSTR;
use windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};

const SAMPLE_RATE: u32 = 44_100;

struct PopVoice {
    start_sec: f64,
    freq_start: f64,
    freq_end: f64,
    pitch_decay: f64,
    amp: f64,
    decay_rate: f64,
    pan: f64,
    woodiness: f64,
    shimmer: f64,
}

fn synth_tactile_ui(voices: &[PopVoice], total_sec: f64) -> Vec<u8> {
    let num_samples = (total_sec * SAMPLE_RATE as f64) as usize;
    let mut left = vec![0.0f64; num_samples];
    let mut right = vec![0.0f64; num_samples];

    for v in voices {
        let start_idx = (v.start_sec * SAMPLE_RATE as f64) as usize;
        if start_idx >= num_samples {
            continue;
        }
        let pan_l = ((1.0 - v.pan) * 0.5).sqrt();
        let pan_r = ((1.0 + v.pan) * 0.5).sqrt();

        let mut phase_l = 0.0f64;
        let mut phase_r = 0.0f64;
        let dt = 1.0 / SAMPLE_RATE as f64;

        for i in start_idx..num_samples {
            let t = (i - start_idx) as f64 * dt;
            let env = (-t * v.decay_rate).exp();
            if env < 0.0004 {
                break;
            }

            // Crisp 3.5ms raised-cosine attack for organic tap without digital click
            let attack = if t < 0.0035 {
                0.5 * (1.0 - (PI * t / 0.0035).cos())
            } else {
                1.0
            };

            // Subtle pitch glide gives a tactile bubble/marimba pop character
            let f_inst = v.freq_end + (v.freq_start - v.freq_end) * (-t * v.pitch_decay).exp();
            phase_l += TAU * (f_inst * 0.999) * dt;
            phase_r += TAU * (f_inst * 1.001) * dt;

            // Fast woody mallet transient + warm 2nd harmonic + gentle crystalline overtone
            let mallet = (-t * 65.0).exp() * 0.55 * v.woodiness;
            let h2 = (-t * (v.decay_rate * 2.4)).exp() * 0.22 * v.woodiness;
            let h3 = (-t * (v.decay_rate * 3.6)).exp() * 0.12 * v.shimmer;

            let sig_l = (phase_l + mallet * (phase_l * 2.71).sin()).sin()
                + h2 * (phase_l * 2.0).sin()
                + h3 * (phase_l * 3.0).sin();
            let sig_r = (phase_r + mallet * (phase_r * 2.71).sin()).sin()
                + h2 * (phase_r * 2.0).sin()
                + h3 * (phase_r * 3.0).sin();

            let g = v.amp * attack * env;
            left[i] += sig_l * g * pan_l;
            right[i] += sig_r * g * pan_r;
        }
    }

    // Subtle tight stereo room reflection (~68ms / ~92ms)
    let d_l = (0.068 * SAMPLE_RATE as f64) as usize;
    let d_r = (0.092 * SAMPLE_RATE as f64) as usize;
    let mut out_l = left.clone();
    let mut out_r = right.clone();
    for i in 0..num_samples {
        if i >= d_l {
            out_l[i] += right[i - d_l] * 0.11;
        }
        if i >= d_r {
            out_r[i] += left[i - d_r] * 0.10;
        }
    }

    // Soft limiter + clean 18ms tail fade
    let fade = (0.018 * SAMPLE_RATE as f64) as usize;
    for i in 0..num_samples {
        let tail = if i + fade > num_samples {
            (num_samples - i) as f64 / fade as f64
        } else {
            1.0
        };
        out_l[i] = (out_l[i] * 0.88).tanh() * tail;
        out_r[i] = (out_r[i] * 0.88).tanh() * tail;
    }

    encode_stereo_wav(&out_l, &out_r)
}

fn encode_stereo_wav(left: &[f64], right: &[f64]) -> Vec<u8> {
    let num_samples = left.len();
    let data_bytes = (num_samples * 4) as u32;
    let mut wav = Vec::with_capacity(44 + data_bytes as usize);

    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    wav.extend_from_slice(b"WAVE");
    wav.extend_from_slice(b"fmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
    wav.extend_from_slice(&2u16.to_le_bytes()); // Stereo
    wav.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    wav.extend_from_slice(&(SAMPLE_RATE * 4).to_le_bytes());
    wav.extend_from_slice(&4u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_bytes.to_le_bytes());

    for i in 0..num_samples {
        let sl = (left[i].clamp(-1.0, 1.0) * 32767.0) as i16;
        let sr = (right[i].clamp(-1.0, 1.0) * 32767.0) as i16;
        wav.extend_from_slice(&sl.to_le_bytes());
        wav.extend_from_slice(&sr.to_le_bytes());
    }

    wav
}

/// Optional user override: drop `done.wav`, `question.wav`, `paused.wav`, or `blocked.wav`
/// into `%USERPROFILE%\.gemini\config\sounds\` to override the built-in sounds.
fn load_custom_wav(status: ToastStatus) -> Option<Vec<u8>> {
    let home = std::env::var_os("USERPROFILE")?;
    let name = match status {
        ToastStatus::Finished => "done.wav",
        ToastStatus::Question => "question.wav",
        ToastStatus::Paused => "paused.wav",
        ToastStatus::Blocked => "blocked.wav",
    };
    let path = PathBuf::from(home)
        .join(".gemini")
        .join("config")
        .join("sounds")
        .join(name);
    let bytes = std::fs::read(path).ok()?;
    if bytes.len() > 44 && &bytes[0..4] == b"RIFF" {
        Some(bytes)
    } else {
        None
    }
}

pub struct ActiveSound {
    _buffer: Vec<u8>,
}

impl ActiveSound {
    pub fn play(status: ToastStatus) -> Self {
        let buffer = load_custom_wav(status).unwrap_or_else(|| match status {
            ToastStatus::Finished => synth_tactile_ui(
                &[
                    // Crisp ascending marimba/glass double-pop (D5 -> A5 + gentle D6 sparkle)
                    PopVoice {
                        start_sec: 0.000,
                        freq_start: 560.0,
                        freq_end: 587.33,
                        pitch_decay: 48.0,
                        amp: 0.42,
                        decay_rate: 12.5,
                        pan: -0.18,
                        woodiness: 1.0,
                        shimmer: 0.7,
                    },
                    PopVoice {
                        start_sec: 0.068,
                        freq_start: 840.0,
                        freq_end: 880.00,
                        pitch_decay: 45.0,
                        amp: 0.40,
                        decay_rate: 9.5,
                        pan: 0.18,
                        woodiness: 0.9,
                        shimmer: 1.0,
                    },
                    PopVoice {
                        start_sec: 0.128,
                        freq_start: 1174.66,
                        freq_end: 1174.66,
                        pitch_decay: 30.0,
                        amp: 0.16,
                        decay_rate: 7.5,
                        pan: 0.05,
                        woodiness: 0.4,
                        shimmer: 1.1,
                    },
                ],
                0.55,
            ),
            ToastStatus::Question => synth_tactile_ui(
                &[
                    // Light inquisitive rising pluck (C5 -> G5 with subtle upward bend)
                    PopVoice {
                        start_sec: 0.000,
                        freq_start: 510.0,
                        freq_end: 523.25,
                        pitch_decay: 45.0,
                        amp: 0.40,
                        decay_rate: 13.0,
                        pan: -0.20,
                        woodiness: 0.95,
                        shimmer: 0.8,
                    },
                    PopVoice {
                        start_sec: 0.095,
                        freq_start: 710.0,
                        freq_end: 783.99,
                        pitch_decay: 26.0,
                        amp: 0.40,
                        decay_rate: 8.5,
                        pan: 0.22,
                        woodiness: 0.85,
                        shimmer: 1.0,
                    },
                ],
                0.55,
            ),
            ToastStatus::Paused => synth_tactile_ui(
                &[
                    // Soft neutral woody double-knock (F#5 -> C#5)
                    PopVoice {
                        start_sec: 0.000,
                        freq_start: 740.0,
                        freq_end: 739.99,
                        pitch_decay: 40.0,
                        amp: 0.34,
                        decay_rate: 14.0,
                        pan: -0.14,
                        woodiness: 1.1,
                        shimmer: 0.5,
                    },
                    PopVoice {
                        start_sec: 0.100,
                        freq_start: 565.0,
                        freq_end: 554.37,
                        pitch_decay: 40.0,
                        amp: 0.34,
                        decay_rate: 10.5,
                        pan: 0.14,
                        woodiness: 1.0,
                        shimmer: 0.4,
                    },
                ],
                0.50,
            ),
            ToastStatus::Blocked => synth_tactile_ui(
                &[
                    // Warm muted low-mid descending double-thud (E4 -> B3)
                    PopVoice {
                        start_sec: 0.000,
                        freq_start: 350.0,
                        freq_end: 329.63,
                        pitch_decay: 32.0,
                        amp: 0.46,
                        decay_rate: 13.5,
                        pan: -0.10,
                        woodiness: 1.25,
                        shimmer: 0.2,
                    },
                    PopVoice {
                        start_sec: 0.115,
                        freq_start: 270.0,
                        freq_end: 246.94,
                        pitch_decay: 24.0,
                        amp: 0.48,
                        decay_rate: 9.5,
                        pan: 0.10,
                        woodiness: 1.2,
                        shimmer: 0.15,
                    },
                ],
                0.55,
            ),
        });

        unsafe {
            let _ = PlaySoundW(
                PCWSTR(buffer.as_ptr() as *const u16),
                None,
                SND_MEMORY | SND_ASYNC | SND_NODEFAULT,
            );
        }

        Self { _buffer: buffer }
    }
}

impl Drop for ActiveSound {
    fn drop(&mut self) {
        unsafe {
            let _ = PlaySoundW(PCWSTR::null(), None, SND_ASYNC);
        }
    }
}
