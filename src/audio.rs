//! Microphone capture (WASAPI via cpal) and 16 kHz mono WAV encoding for Whisper.
//! Audio stays in memory and is only sent to the local whisper-server.

use crate::types::Shared;
use anyhow::Result;
use std::sync::Arc;

pub const TARGET_SR: u32 = 16_000;

/// Linear-interpolation resample to 16 kHz (good enough for speech).
pub fn resample_to_16k(samples: &[f32], sr: u32) -> Vec<f32> {
    if sr == TARGET_SR || samples.is_empty() {
        return samples.to_vec();
    }
    let ratio = sr as f64 / TARGET_SR as f64;
    let n = (samples.len() as f64 / ratio) as usize;
    (0..n)
        .map(|i| {
            let pos = i as f64 * ratio;
            let j = pos as usize;
            let frac = (pos - j as f64) as f32;
            let a = samples[j];
            let b = *samples.get(j + 1).unwrap_or(&a);
            a + (b - a) * frac
        })
        .collect()
}

/// 16-bit PCM mono WAV at 16 kHz.
pub fn wav_bytes(samples: &[f32]) -> Vec<u8> {
    let data_len = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes()); // fmt chunk size
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&TARGET_SR.to_le_bytes());
    out.extend_from_slice(&(TARGET_SR * 2).to_le_bytes()); // byte rate
    out.extend_from_slice(&2u16.to_le_bytes()); // block align
    out.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        let v = (s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
        out.extend_from_slice(&v.to_le_bytes());
    }
    out
}

/// Boosts quiet recordings so Whisper hears them clearly.
pub fn normalize(samples: &mut [f32]) {
    let peak = samples.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    if peak > 0.001 && peak < 0.5 {
        let g = (0.5 / peak).min(8.0);
        samples.iter_mut().for_each(|s| *s *= g);
    }
}

#[cfg(windows)]
pub struct Recorder {
    stream: cpal::Stream,
    buf: Arc<std::sync::Mutex<Vec<f32>>>,
    sr: u32,
}

#[cfg(windows)]
impl Recorder {
    /// Starts recording from the default microphone. Updates `shared` level live.
    pub fn start(shared: Arc<Shared>) -> Result<Self> {
        use anyhow::{anyhow, bail};
        use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
        use cpal::SampleFormat;
        use std::sync::Mutex;

        let host = cpal::default_host();
        let device = host
            .default_input_device()
            .ok_or_else(|| anyhow!("no microphone found (Settings > Privacy > Microphone)"))?;
        let cfg = device.default_input_config()?;
        let sr = cfg.sample_rate().0;
        let ch = cfg.channels() as usize;
        let buf = Arc::new(Mutex::new(Vec::<f32>::with_capacity(sr as usize * 12)));

        // Mix to mono, store, and publish an RMS level for the UI.
        fn push(data: &[f32], ch: usize, buf: &Mutex<Vec<f32>>, shared: &Shared) {
            let mut sum = 0.0f32;
            let mut b = buf.lock().unwrap();
            for frame in data.chunks(ch) {
                let m = frame.iter().sum::<f32>() / ch as f32;
                sum += m * m;
                b.push(m);
            }
            let frames = (data.len() / ch).max(1) as f32;
            shared.set_level((sum / frames).sqrt());
        }

        let err = |e| eprintln!("mic stream error: {e}");
        let sc: cpal::StreamConfig = cfg.clone().into();
        let stream = match cfg.sample_format() {
            SampleFormat::F32 => {
                let (b, s) = (buf.clone(), shared.clone());
                device.build_input_stream(&sc, move |d: &[f32], _: &cpal::InputCallbackInfo| push(d, ch, &b, &s), err, None)?
            }
            SampleFormat::I16 => {
                let (b, s) = (buf.clone(), shared.clone());
                device.build_input_stream(
                    &sc,
                    move |d: &[i16], _: &cpal::InputCallbackInfo| {
                        let f: Vec<f32> = d.iter().map(|v| *v as f32 / 32768.0).collect();
                        push(&f, ch, &b, &s)
                    },
                    err,
                    None,
                )?
            }
            SampleFormat::U16 => {
                let (b, s) = (buf.clone(), shared.clone());
                device.build_input_stream(
                    &sc,
                    move |d: &[u16], _: &cpal::InputCallbackInfo| {
                        let f: Vec<f32> = d.iter().map(|v| (*v as f32 - 32768.0) / 32768.0).collect();
                        push(&f, ch, &b, &s)
                    },
                    err,
                    None,
                )?
            }
            other => bail!("unsupported microphone format: {other:?}"),
        };
        stream.play()?;
        Ok(Self { stream, buf, sr })
    }

    /// Stops and returns 16 kHz mono samples.
    pub fn stop(self) -> Vec<f32> {
        use cpal::traits::StreamTrait;
        let _ = self.stream.pause();
        drop(self.stream);
        let raw = std::mem::take(&mut *self.buf.lock().unwrap());
        let mut s = resample_to_16k(&raw, self.sr);
        normalize(&mut s);
        s
    }
}

#[cfg(not(windows))]
pub struct Recorder;

#[cfg(not(windows))]
impl Recorder {
    pub fn start(_shared: Arc<Shared>) -> Result<Self> {
        anyhow::bail!("microphone capture is only implemented on Windows")
    }
    pub fn stop(self) -> Vec<f32> {
        vec![]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resample_and_wav() {
        let s48: Vec<f32> = (0..48_000).map(|i| (i as f32 * 0.01).sin() * 0.3).collect();
        let s16 = resample_to_16k(&s48, 48_000);
        assert_eq!(s16.len(), 16_000);
        let wav = wav_bytes(&s16);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(wav.len(), 44 + 16_000 * 2);
        let mut q = vec![0.1, -0.05];
        normalize(&mut q);
        assert!((q[0] - 0.5).abs() < 1e-5);
    }
}
