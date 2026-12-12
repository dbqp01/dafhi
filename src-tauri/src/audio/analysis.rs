//! Local DSP analysis (SoundEvaluate): decodes a track to mono and computes
//! spectral, tempo and tonal features plus a heuristic mood. No ML models.
//!
//! The mood is a heuristic over the waveform; lyrics semantics are left to an
//! LLM/peer, and `TrackAnalysis.MoodSource` records where a label came from.

use std::f32::consts::PI;
use std::sync::Arc;

use rustfft::num_complex::Complex;
use rustfft::{Fft, FftPlanner};

use super::decoder::SymphoniaDecoder;
use super::{AudioError, AudioResult};
use crate::models::AnalysisFeatures;

/// Bump when features or formulas change; older analyses are recomputed.
pub const ANALYZER_VERSION: u32 = 1;

const SAMPLED_TRACK_THRESHOLD_MS: u64 = 5 * 60 * 1000;
const SAMPLED_WINDOW_MS: u64 = 20_000;
/// Analizar 3 ventanas en Android reduce cómputo, pero el decode sigue dominando
/// y BPM/tonalidad pueden variar por sección: se marca `sampled: true`.
#[cfg(target_os = "android")]
const SAMPLE_LONG_TRACKS: bool = true;
#[cfg(not(target_os = "android"))]
const SAMPLE_LONG_TRACKS: bool = false;

const KRUMHANSL_MAJOR: [f64; 12] = [
    6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88,
];
const KRUMHANSL_MINOR: [f64; 12] = [
    6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17,
];

#[derive(Debug, Clone)]
pub struct AnalysisDraft {
    pub bpm: f32,
    pub key_root: u8,
    pub mode: &'static str,
    pub energy: f32,
    pub valence: f32,
    pub arousal: f32,
    pub mood_label: &'static str,
    pub mood_confidence: f32,
    pub sampled: bool,
    pub duration_ms: u64,
    pub sample_rate: u32,
    pub channels: u32,
    pub features: AnalysisFeatures,
}

/// Analyzes one audio file. On Android, tracks over 5 minutes use three 20 s
/// windows (start/middle/end); desktop decodes the whole track.
pub fn analyze_file(path: &str) -> AudioResult<AnalysisDraft> {
    let mut decoder = SymphoniaDecoder::open(path)?;
    let sample_rate = decoder.sample_rate();
    if sample_rate == 0 {
        return Err(AudioError::Message(format!(
            "Unknown sample rate for '{path}'"
        )));
    }
    let duration_ms = decoder.duration_ms();
    let sampled = SAMPLE_LONG_TRACKS && duration_ms > SAMPLED_TRACK_THRESHOLD_MS;

    let mut analyzer = Analyzer::new(sample_rate as usize);
    let mut chunk: Vec<f32> = Vec::new();

    if sampled {
        let starts = [0, duration_ms * 2 / 5, duration_ms * 3 / 4];
        let target_frames = (sample_rate as u64 * SAMPLED_WINDOW_MS / 1000).max(1);
        for (index, start_ms) in starts.iter().enumerate() {
            if index > 0 {
                analyzer.flush_segment();
                decoder.seek(*start_ms)?;
            }
            let mut frames = 0u64;
            loop {
                chunk.clear();
                match decoder.decode_next(&mut chunk) {
                    Ok(true) => {}
                    Ok(false) => break,
                    Err(err) => return Err(err),
                }
                let channels = decoder.channels().max(1);
                frames += (chunk.len() / channels) as u64;
                analyzer.push_interleaved(&chunk, channels);
                if frames >= target_frames {
                    break;
                }
            }
        }
    } else {
        loop {
            chunk.clear();
            match decoder.decode_next(&mut chunk) {
                Ok(true) => {
                    let channels = decoder.channels().max(1);
                    analyzer.push_interleaved(&chunk, channels);
                }
                Ok(false) => break,
                Err(err) => return Err(err),
            }
        }
    }

    Ok(analyzer.finish(
        sampled,
        duration_ms,
        sample_rate,
        decoder.channels().max(1) as u32,
    ))
}

struct Analyzer {
    sample_rate: usize,
    n_fft: usize,
    hop: usize,
    window: Vec<f32>,
    fft: Arc<dyn Fft<f32>>,
    buffer: Vec<f32>,
    scratch: Vec<Complex<f32>>,
    magnitudes: Vec<f32>,
    prev_magnitudes: Vec<f32>,
    chroma: [f64; 12],
    onset: Vec<f32>,
    frames: u64,
    sum_rms_sq: f64,
    sum_centroid: f64,
    sum_rolloff: f64,
    sum_flux: f64,
    sum_zcr: f64,
    samples: u64,
}

impl Analyzer {
    fn new(sample_rate: usize) -> Self {
        let sample_rate = sample_rate.max(8_000);
        // ~46 ms windows: enough frequency resolution for chroma, short enough
        // to see transients for onsets.
        let n_fft = ((sample_rate as f32 * 0.046).round() as usize)
            .next_power_of_two()
            .clamp(512, 4096);
        let hop = n_fft / 4;
        let window = (0..n_fft)
            .map(|i| 0.5 - 0.5 * (2.0 * PI * i as f32 / (n_fft - 1) as f32).cos())
            .collect();
        let fft = FftPlanner::<f32>::new().plan_fft_forward(n_fft);
        Self {
            sample_rate,
            n_fft,
            hop,
            window,
            fft,
            buffer: Vec::with_capacity(n_fft * 2),
            scratch: vec![Complex::default(); n_fft],
            magnitudes: vec![0.0; n_fft / 2 + 1],
            prev_magnitudes: vec![0.0; n_fft / 2 + 1],
            chroma: [0.0; 12],
            onset: Vec::new(),
            frames: 0,
            sum_rms_sq: 0.0,
            sum_centroid: 0.0,
            sum_rolloff: 0.0,
            sum_flux: 0.0,
            sum_zcr: 0.0,
            samples: 0,
        }
    }

    fn flush_segment(&mut self) {
        self.buffer.clear();
        self.prev_magnitudes.fill(0.0);
    }

    fn push_interleaved(&mut self, interleaved: &[f32], channels: usize) {
        let channels = channels.max(1);
        let frames = interleaved.len() / channels;
        for frame in interleaved.chunks_exact(channels).take(frames) {
            let mono = frame.iter().sum::<f32>() / channels as f32;
            self.buffer.push(mono);
            self.sum_rms_sq += (mono as f64) * (mono as f64);
            self.samples += 1;
        }
        while self.buffer.len() >= self.n_fft {
            self.analyze_frame();
            self.buffer.drain(..self.hop);
        }
    }

    fn analyze_frame(&mut self) {
        let mut crossings = 0u32;
        for pair in self.buffer[..self.n_fft].windows(2) {
            if (pair[0] >= 0.0) != (pair[1] >= 0.0) {
                crossings += 1;
            }
        }
        self.sum_zcr += crossings as f64 / (self.n_fft - 1) as f64;

        for i in 0..self.n_fft {
            self.scratch[i] = Complex::new(self.buffer[i] * self.window[i], 0.0);
        }
        let fft = Arc::clone(&self.fft);
        fft.process(&mut self.scratch);

        let bins = self.magnitudes.len();
        let mut magnitude_sum = 0.0f64;
        for i in 0..bins {
            self.magnitudes[i] = self.scratch[i].norm() / self.n_fft as f32;
            magnitude_sum += self.magnitudes[i] as f64;
        }

        let nyquist = self.sample_rate as f32 / 2.0;
        let bin_hz = self.sample_rate as f32 / self.n_fft as f32;
        let mut centroid = 0.0f64;
        let mut rolloff = 0.0f64;
        let mut flux = 0.0f64;
        if magnitude_sum > 1e-9 {
            let mut cumulative = 0.0f64;
            let mut rolloff_found = false;
            for i in 1..bins {
                let magnitude = self.magnitudes[i] as f64;
                centroid += (i as f64 * bin_hz as f64) * magnitude;
                cumulative += magnitude;
                if !rolloff_found && cumulative >= magnitude_sum * 0.85 {
                    rolloff = i as f64 * bin_hz as f64;
                    rolloff_found = true;
                }
            }
            centroid /= magnitude_sum;
            for i in 1..bins {
                let norm = self.magnitudes[i] as f64 / magnitude_sum;
                flux += (norm - self.prev_magnitudes[i] as f64).max(0.0);
            }
            for i in 1..bins {
                let freq = i as f32 * bin_hz;
                if !(55.0..=5_000.0).contains(&freq) || freq > nyquist {
                    continue;
                }
                let midi = 69.0 + 12.0 * (freq / 440.0).log2();
                let pitch_class = (midi.round() as i32).rem_euclid(12) as usize;
                self.chroma[pitch_class] += self.magnitudes[i] as f64;
            }
            for i in 1..bins {
                self.prev_magnitudes[i] = self.magnitudes[i] / magnitude_sum as f32;
            }
        } else {
            self.prev_magnitudes.fill(0.0);
        }

        self.sum_centroid += centroid;
        self.sum_rolloff += rolloff;
        self.sum_flux += flux;
        self.onset.push(flux as f32);
        self.frames += 1;
    }

    fn finish(
        self,
        sampled: bool,
        duration_ms: u64,
        sample_rate: u32,
        channels: u32,
    ) -> AnalysisDraft {
        let frames = self.frames.max(1) as f64;
        let rms = if self.samples > 0 {
            (self.sum_rms_sq / self.samples as f64).sqrt()
        } else {
            0.0
        };
        let rms_db = 20.0 * rms.max(1e-6).log10();
        let centroid = (self.sum_centroid / frames) as f32;
        let rolloff = (self.sum_rolloff / frames) as f32;
        let flux = (self.sum_flux / frames) as f32;
        let zcr = (self.sum_zcr / frames) as f32;
        let frame_rate = self.sample_rate as f64 / self.hop as f64;
        let (bpm, tempo_confidence) = estimate_tempo(&self.onset, frame_rate);
        let (key_root, mode, key_confidence) = estimate_key(&self.chroma);

        let energy = (((rms_db + 40.0) / 34.0) as f32).clamp(0.0, 1.0);
        let tempo_norm = if bpm > 0.0 {
            ((bpm - 60.0) / 140.0).clamp(0.0, 1.0)
        } else {
            0.4
        };
        let brightness = ((centroid.max(1.0).log2() - 8.0) / 3.0).clamp(0.0, 1.0);
        let flux_norm = (flux * 8.0).clamp(0.0, 1.0);
        let major = if mode == "major" { 1.0 } else { 0.0 };

        let arousal = (0.5 * energy + 0.3 * tempo_norm + 0.2 * flux_norm).clamp(0.0, 1.0);
        let valence =
            (0.1 + 0.8 * (0.45 * major + 0.3 * brightness + 0.25 * tempo_norm)).clamp(0.0, 1.0);
        let mood_label = mood_label(valence, arousal);
        let sampled_penalty = if sampled { 0.7 } else { 1.0 };
        let mood_confidence = ((0.2 + 0.5 * key_confidence + 0.3 * tempo_confidence)
            * sampled_penalty)
            .clamp(0.0, 1.0);

        AnalysisDraft {
            bpm,
            key_root,
            mode,
            energy,
            valence,
            arousal,
            mood_label,
            mood_confidence,
            sampled,
            duration_ms,
            sample_rate,
            channels,
            features: AnalysisFeatures {
                spectral_centroid: centroid,
                spectral_rolloff: rolloff,
                spectral_flux: flux,
                zero_crossing_rate: zcr,
                rms_db: rms_db as f32,
                tempo_confidence,
                key_confidence,
                analyzed_ms: self.samples * 1000 / self.sample_rate.max(1) as u64,
            },
        }
    }
}

/// Autocorrelation of the onset envelope over 60–200 BPM, with parabolic
/// interpolation around the best lag.
fn estimate_tempo(onset: &[f32], frame_rate: f64) -> (f32, f32) {
    let lag_min = (60.0 * frame_rate / 200.0).ceil() as usize;
    let lag_max = (60.0 * frame_rate / 60.0).floor() as usize;
    if onset.len() < lag_max * 2 || lag_max <= lag_min || lag_min == 0 {
        return (0.0, 0.0);
    }
    let mean = onset.iter().map(|&v| v as f64).sum::<f64>() / onset.len() as f64;
    let centered: Vec<f64> = onset.iter().map(|&v| v as f64 - mean).collect();
    let mut values = vec![0.0f64; lag_max + 2];
    let mut best_lag = lag_min;
    let mut best = f64::MIN;
    let mut total = 0.0f64;
    let mut count = 0usize;
    for lag in lag_min..=lag_max {
        let n = centered.len() - lag;
        let r = centered
            .iter()
            .take(n)
            .zip(centered[lag..].iter())
            .map(|(a, b)| a * b)
            .sum::<f64>()
            / n as f64;
        values[lag] = r;
        total += r;
        count += 1;
        if r > best {
            best = r;
            best_lag = lag;
        }
    }
    if best <= 0.0 || count == 0 {
        return (0.0, 0.0);
    }
    let (left, center, right) = (values[best_lag - 1], values[best_lag], values[best_lag + 1]);
    let denominator = left - 2.0 * center + right;
    let offset = if denominator.abs() > 1e-12 {
        (0.5 * (left - right) / denominator).clamp(-0.5, 0.5)
    } else {
        0.0
    };
    let lag = best_lag as f64 + offset;
    let bpm = (60.0 * frame_rate / lag) as f32;
    let mean_r = total / count as f64;
    let confidence = ((best - mean_r) / best).clamp(0.0, 1.0) as f32;
    (bpm, confidence)
}

/// Krumhansl–Schmuckler key finding over an accumulated chroma vector.
fn estimate_key(chroma: &[f64; 12]) -> (u8, &'static str, f32) {
    let sum: f64 = chroma.iter().sum();
    if sum <= 1e-9 {
        return (0, "major", 0.0);
    }
    let normalized: Vec<f64> = chroma.iter().map(|v| v / sum).collect();
    let centering = normalized.iter().sum::<f64>() / 12.0;
    let mut centered = [0.0f64; 12];
    let mut norm = 0.0f64;
    for i in 0..12 {
        centered[i] = normalized[i] - centering;
        norm += centered[i] * centered[i];
    }
    norm = norm.sqrt().max(1e-12);

    let mut best = (0u8, "major", f64::MIN);
    let mut second = f64::MIN;
    for root in 0..12u8 {
        for (mode, profile) in [("major", KRUMHANSL_MAJOR), ("minor", KRUMHANSL_MINOR)] {
            let profile_centering = profile.iter().sum::<f64>() / 12.0;
            let mut profile_norm = 0.0f64;
            let mut correlation = 0.0f64;
            for i in 0..12 {
                let value = profile[(i + 12 - root as usize) % 12] - profile_centering;
                correlation += centered[i] * value;
                profile_norm += value * value;
            }
            let correlation = correlation / (norm * profile_norm.sqrt().max(1e-12));
            if correlation > best.2 {
                second = best.2;
                best = (root, mode, correlation);
            } else if correlation > second {
                second = correlation;
            }
        }
    }
    let confidence =
        ((best.2 - if second.is_finite() { second } else { 0.0 }) * 4.0).clamp(0.0, 1.0) as f32;
    (best.0, best.1, confidence)
}

fn mood_label(valence: f32, arousal: f32) -> &'static str {
    match (valence >= 0.55, valence <= 0.45, arousal >= 0.55) {
        (true, _, true) => "eufórico",
        (true, _, false) => "alegre",
        (_, true, true) => "tenso",
        (_, true, false) => "melancólico",
        _ if arousal >= 0.55 => "enérgico",
        _ => "neutro",
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use super::*;

    fn write_wav(path: &Path, sample_rate: u32, samples: &[f32]) {
        let data_size = samples.len() as u32 * 2;
        let mut bytes = Vec::with_capacity(44 + data_size as usize);
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&(36 + data_size).to_le_bytes());
        bytes.extend_from_slice(b"WAVE");
        bytes.extend_from_slice(b"fmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&sample_rate.to_le_bytes());
        bytes.extend_from_slice(&(sample_rate * 2).to_le_bytes());
        bytes.extend_from_slice(&2u16.to_le_bytes());
        bytes.extend_from_slice(&16u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&data_size.to_le_bytes());
        for sample in samples {
            bytes.extend_from_slice(&((sample.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
        }
        fs::write(path, bytes).expect("write wav");
    }

    #[test]
    fn detects_tempo_from_a_click_track() {
        let sample_rate = 44_100u32;
        let seconds = 8.0f32;
        let bpm = 100.0f32;
        let total = (sample_rate as f32 * seconds) as usize;
        let mut samples = vec![0.0f32; total];
        let beat = 60.0 / bpm;
        let mut next = 0.0f32;
        while next < seconds {
            let start = (next * sample_rate as f32) as usize;
            for i in 0..(sample_rate as usize / 50) {
                let t = i as f32 / sample_rate as f32;
                let envelope = (-t * 40.0).exp();
                if start + i < total {
                    samples[start + i] = envelope * (2.0 * PI * 1_000.0 * t).sin() * 0.8;
                }
            }
            next += beat;
        }
        let dir = std::env::temp_dir().join(format!("ciacco_tempo_{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("click.wav");
        write_wav(&path, sample_rate, &samples);

        let draft = analyze_file(&path.to_string_lossy()).expect("analyze");
        fs::remove_dir_all(&dir).ok();

        assert!(
            (draft.bpm - 100.0).abs() < 5.0,
            "expected ~100 BPM, got {}",
            draft.bpm
        );
        assert!(draft.features.tempo_confidence > 0.0);
        assert_eq!(draft.mood_label, mood_label(draft.valence, draft.arousal));
    }

    #[test]
    fn detects_the_pitch_class_of_a_sine_as_its_key() {
        let sample_rate = 44_100u32;
        let samples: Vec<f32> = (0..sample_rate * 3)
            .map(|i| 0.3 * (2.0 * PI * 440.0 * i as f32 / sample_rate as f32).sin())
            .collect();
        let dir = std::env::temp_dir().join(format!("ciacco_key_{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("sine.wav");
        write_wav(&path, sample_rate, &samples);

        let draft = analyze_file(&path.to_string_lossy()).expect("analyze");
        fs::remove_dir_all(&dir).ok();

        assert_eq!(draft.key_root, 9, "A=440 Hz must map to pitch class A");
        assert_eq!(
            crate::models::key_label(draft.key_root, draft.mode),
            format!("A {}", draft.mode)
        );
        assert!(draft.features.spectral_centroid > 300.0);
        assert!(draft.features.spectral_centroid < 700.0);
        assert!(draft.energy > 0.0 && draft.energy <= 1.0);
        assert!((0.0..=1.0).contains(&draft.valence));
        assert!((0.0..=1.0).contains(&draft.arousal));
    }

    #[test]
    fn tempo_autocorrelation_ignores_silence() {
        let (bpm, confidence) = estimate_tempo(&[0.0; 600], 86.0);
        assert_eq!(bpm, 0.0);
        assert_eq!(confidence, 0.0);
    }

    #[test]
    fn krumhansl_profiles_pick_the_rotated_tonic() {
        let mut chroma = [0.0f64; 12];
        for (i, weight) in KRUMHANSL_MINOR.iter().enumerate() {
            chroma[(i + 9) % 12] += weight;
        }
        let (root, mode, confidence) = estimate_key(&chroma);
        assert_eq!(root, 9);
        assert_eq!(mode, "minor");
        assert!(confidence > 0.0);
    }
}
