//! Vocal separation with Kim_Vocal_2 (MDX-Net) through ONNX Runtime.
//!
//! The model works on 4-plane complex spectrograms (`[L_re, L_im, R_re, R_im]`),
//! 3072 bins x 256 frames, built here with a 7680-point STFT. Chunks overlap and
//! are cross-faded; the output is the isolated vocal stem at 44.1 kHz stereo.

use std::f32::consts::PI;
use std::path::Path;
use std::sync::Arc;

use ort::session::Session;
use ort::value::TensorRef;
use rustfft::num_complex::Complex32;
use rustfft::Fft as RustFft;
use rustfft::FftPlanner;

use super::wav2vec2;

const N_FFT: usize = 7680;
const HOP: usize = 1024;
const DIM_F: usize = 3072;
const DIM_T: usize = 256;
const TRIM: usize = N_FFT / 2;
const CHUNK: usize = HOP * (DIM_T - 1);
/// The model predicts this many samples between the two trims.
const GEN: usize = CHUNK - 2 * TRIM;
const PADDED: usize = N_FFT + (DIM_T - 1) * HOP;
const OVERLAP: f32 = 0.25;
/// Input peak the model was trained around; leave quieter mixes untouched.
const NORMALIZE_PEAK: f32 = 0.9;

/// Separate the vocals from interleaved stereo samples at 44.1 kHz. The caller
/// falls back to the full mix when this returns an error.
pub(super) fn separate_vocals(
    ort_root: &Path,
    model: &Path,
    samples: &[f32],
) -> Result<Vec<f32>, String> {
    if samples.len() < 2 || samples.len() % 2 != 0 {
        return Err("El audio no es estéreo válido.".to_string());
    }
    let frames = samples.len() / 2;
    if frames == 0 {
        return Err("El audio de la canción está vacío.".to_string());
    }

    let peak = samples
        .iter()
        .fold(0.0f32, |peak, sample| peak.max(sample.abs()));
    let gain = if peak > NORMALIZE_PEAK {
        NORMALIZE_PEAK / peak
    } else {
        1.0
    };

    // The model's own margin: half an FFT of zeros before and after the song.
    let pad = GEN + TRIM - (frames % GEN);
    let padded_frames = TRIM + frames + pad;
    let mut mixture = vec![0.0f32; padded_frames * 2];
    for (index, sample) in samples.iter().enumerate() {
        mixture[index + TRIM * 2] = sample * gain;
    }

    let dll = ort_root.join("onnxruntime.dll");
    let env = wav2vec2::environment(&dll)?;
    let mut session = wav2vec2::session(env, model, "el separador vocal")?;

    let mut stft = Stft::new();
    let ola_window = hann_symmetric(CHUNK);
    let step = ((1.0 - OVERLAP) * CHUNK as f32) as usize;
    let mut result = vec![0.0f32; padded_frames * 2];
    let mut divider = vec![0.0f32; padded_frames * 2];
    let mut chunk = vec![0.0f32; CHUNK * 2];
    let mut padded = vec![0.0f32; PADDED * 2];
    let mut planes = vec![0.0f32; 4 * DIM_F * DIM_T];
    let mut vocals = vec![0.0f32; CHUNK * 2];

    let mut start = 0usize;
    while start < padded_frames {
        if super::is_cancelled() {
            return Err("Sincronización cancelada.".to_string());
        }
        let actual = CHUNK.min(padded_frames - start);
        chunk.fill(0.0);
        let source = &mixture[start * 2..(start + actual) * 2];
        chunk[..source.len()].copy_from_slice(source);
        reflect_pad(&chunk, &mut padded);
        stft.forward(&padded, &mut planes);
        // UVR drops the three lowest bins before inference (DC and rumble).
        for plane in 0..4 {
            let base = plane * DIM_F * DIM_T;
            planes[base..base + 3 * DIM_T].fill(0.0);
        }
        run_model(&mut session, &mut planes)?;
        stft.inverse(&planes, &mut vocals);

        let short_window;
        let chunk_window = if actual == CHUNK {
            &ola_window[..]
        } else {
            short_window = hann_symmetric(actual);
            &short_window[..]
        };
        for frame in 0..actual {
            let weight = chunk_window[frame];
            for channel in 0..2 {
                let index = (start + frame) * 2 + channel;
                result[index] += vocals[frame * 2 + channel] * weight;
                divider[index] += weight;
            }
        }
        start += step;
    }

    let mut out = vec![0.0f32; frames * 2];
    let mut energy = 0.0f64;
    for frame in 0..frames {
        let source = (frame + TRIM) * 2;
        for channel in 0..2 {
            let divisor = divider[source + channel];
            let sample = if divisor > 1e-8 {
                result[source + channel] / divisor * peak
            } else {
                0.0
            };
            out[frame * 2 + channel] = sample;
            energy += (sample as f64) * (sample as f64);
        }
    }
    if (energy / out.len() as f64).sqrt() < 1e-4 {
        return Err("El separador devolvió silencio.".to_string());
    }
    // The writer converts to 16-bit; keep the stem below full scale like UVR.
    let stem_peak = out
        .iter()
        .fold(0.0f32, |peak, sample| peak.max(sample.abs()));
    if stem_peak > NORMALIZE_PEAK {
        let scale = NORMALIZE_PEAK / stem_peak;
        for sample in &mut out {
            *sample *= scale;
        }
    }
    Ok(out)
}

fn run_model(session: &mut Session, planes: &mut [f32]) -> Result<(), String> {
    let input = TensorRef::from_array_view(([1usize, 4, DIM_F, DIM_T], &planes[..]))
        .map_err(|error| format!("No se pudo preparar el espectro: {error}"))?;
    let outputs = session
        .run(ort::inputs!["input" => input])
        .map_err(|error| format!("El separador vocal falló: {error}"))?;
    let (shape, values) = outputs["output"]
        .try_extract_tensor::<f32>()
        .map_err(|error| format!("No se pudo leer la salida del separador: {error}"))?;
    let dims = &**shape;
    if dims != [1i64, 4, DIM_F as i64, DIM_T as i64] || values.len() != planes.len() {
        return Err(format!("Salida inesperada del separador: {dims:?}"));
    }
    planes.copy_from_slice(values);
    Ok(())
}

/// `torch.stft(center=True)`: mirror the chunk edges by half an FFT.
fn reflect_pad(chunk: &[f32], padded: &mut [f32]) {
    padded.fill(0.0);
    for frame in 0..CHUNK {
        padded[(frame + TRIM) * 2] = chunk[frame * 2];
        padded[(frame + TRIM) * 2 + 1] = chunk[frame * 2 + 1];
    }
    for offset in 0..TRIM {
        for channel in 0..2 {
            padded[(TRIM - 1 - offset) * 2 + channel] = chunk[(offset + 1) * 2 + channel];
            padded[(TRIM + CHUNK + offset) * 2 + channel] =
                chunk[(CHUNK - 2 - offset) * 2 + channel];
        }
    }
}

/// Real STFT of both channels into the model's plane layout.
struct Stft {
    forward: Arc<dyn RustFft<f32>>,
    inverse: Arc<dyn RustFft<f32>>,
    window: Vec<f32>,
    envelope: Vec<f32>,
    buffer: Vec<Complex32>,
    scratch: Vec<Complex32>,
}

impl Stft {
    fn new() -> Self {
        let mut planner = FftPlanner::new();
        let forward = planner.plan_fft_forward(N_FFT);
        let inverse = planner.plan_fft_inverse(N_FFT);
        let scratch_len = forward
            .get_inplace_scratch_len()
            .max(inverse.get_inplace_scratch_len());
        let window = hann_periodic(N_FFT);
        let mut envelope = vec![0.0f32; PADDED];
        for frame in 0..DIM_T {
            let offset = frame * HOP;
            for (index, weight) in window.iter().enumerate() {
                envelope[offset + index] += weight * weight;
            }
        }
        Self {
            forward,
            inverse,
            window,
            envelope,
            buffer: vec![Complex32::new(0.0, 0.0); N_FFT],
            scratch: vec![Complex32::new(0.0, 0.0); scratch_len],
        }
    }

    fn forward(&mut self, padded: &[f32], planes: &mut [f32]) {
        for channel in 0..2 {
            for frame in 0..DIM_T {
                for index in 0..N_FFT {
                    let sample = padded[(frame * HOP + index) * 2 + channel];
                    self.buffer[index] = Complex32::new(sample * self.window[index], 0.0);
                }
                self.forward
                    .process_with_scratch(&mut self.buffer, &mut self.scratch);
                for bin in 0..DIM_F {
                    planes[(channel * 2) * DIM_F * DIM_T + bin * DIM_T + frame] =
                        self.buffer[bin].re;
                    planes[(channel * 2 + 1) * DIM_F * DIM_T + bin * DIM_T + frame] =
                        self.buffer[bin].im;
                }
            }
        }
    }

    fn inverse(&mut self, planes: &[f32], interleaved: &mut [f32]) {
        let mut acc = vec![0.0f32; PADDED * 2];
        for channel in 0..2 {
            for frame in 0..DIM_T {
                for bin in 0..N_FFT {
                    self.buffer[bin] = if bin < DIM_F {
                        Complex32::new(
                            planes[(channel * 2) * DIM_F * DIM_T + bin * DIM_T + frame],
                            planes[(channel * 2 + 1) * DIM_F * DIM_T + bin * DIM_T + frame],
                        )
                    } else {
                        Complex32::new(0.0, 0.0)
                    };
                }
                self.buffer[0].im = 0.0;
                for bin in 1..N_FFT / 2 {
                    self.buffer[N_FFT - bin] = self.buffer[bin].conj();
                }
                self.inverse
                    .process_with_scratch(&mut self.buffer, &mut self.scratch);
                let offset = frame * HOP;
                for index in 0..N_FFT {
                    acc[(offset + index) * 2 + channel] +=
                        self.buffer[index].re / N_FFT as f32 * self.window[index];
                }
            }
        }
        for frame in 0..CHUNK {
            let source = (frame + TRIM) * 2;
            for channel in 0..2 {
                let divisor = self.envelope[frame + TRIM];
                interleaved[frame * 2 + channel] = if divisor > 1e-8 {
                    acc[source + channel] / divisor
                } else {
                    0.0
                };
            }
        }
    }
}

fn hann_periodic(length: usize) -> Vec<f32> {
    (0..length)
        .map(|index| 0.5 - 0.5 * (2.0 * PI * index as f32 / length as f32).cos())
        .collect()
}

/// `np.hanning`, used for the overlap-add between chunks.
fn hann_symmetric(length: usize) -> Vec<f32> {
    if length <= 1 {
        return vec![1.0; length];
    }
    (0..length)
        .map(|index| 0.5 - 0.5 * (2.0 * PI * index as f32 / (length - 1) as f32).cos())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stft_and_istft_reconstruct_the_chunk() {
        let mut source = vec![0.0f32; CHUNK * 2];
        for frame in 0..CHUNK {
            let t = frame as f32 / 44_100.0;
            let left = (t * 440.0 * 2.0 * PI).sin() * 0.4 + (t * 97.0 * 2.0 * PI).sin() * 0.2;
            let right = (t * 660.0 * 2.0 * PI).sin() * 0.3;
            source[frame * 2] = left;
            source[frame * 2 + 1] = right;
        }
        let mut padded = vec![0.0f32; PADDED * 2];
        reflect_pad(&source, &mut padded);
        let mut stft = Stft::new();
        let mut planes = vec![0.0f32; 4 * DIM_F * DIM_T];
        stft.forward(&padded, &mut planes);
        let mut rebuilt = vec![0.0f32; CHUNK * 2];
        stft.inverse(&planes, &mut rebuilt);
        let mut error = 0.0f32;
        let mut reference = 0.0f32;
        for index in 0..source.len() {
            let difference = source[index] - rebuilt[index];
            error += difference * difference;
            reference += source[index] * source[index];
        }
        let relative = (error / reference).sqrt();
        assert!(relative < 1e-3, "relative reconstruction error {relative}");
    }
}
