//! Áudio: decodificação dos arquivos, saídas (WASAPI via rodio/cpal) e captura do microfone.

use crate::lock;
use rodio::{OutputStream, OutputStreamHandle, Sink, Source};
use std::collections::VecDeque;
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub(crate) struct Decoded {
    pub(crate) samples: Arc<Vec<f32>>,
    pub(crate) channels: u16,
    pub(crate) rate: u32,
    pub(crate) duration: f32,
}

pub(crate) fn decode(path: &Path) -> Result<Decoded, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("Não consegui abrir o arquivo: {e}"))?;
    let dec =
        rodio::Decoder::new(std::io::BufReader::new(file)).map_err(|_| "Formato de áudio não suportado".to_string())?;
    let channels = dec.channels().max(1);
    let rate = dec.sample_rate().max(1);
    let mut samples: Vec<f32> = dec.convert_samples::<f32>().collect();
    samples.truncate(samples.len() - samples.len() % channels as usize);
    if samples.is_empty() {
        return Err("O arquivo de áudio está vazio".into());
    }
    let duration = samples.len() as f32 / channels as f32 / rate as f32;
    Ok(Decoded { samples: Arc::new(samples), channels, rate, duration })
}

/// Fonte de áudio que toca amostras já decodificadas e compartilhadas (sem copiar a cada batida).
pub(crate) struct PlaySource {
    pub(crate) data: Arc<Vec<f32>>,
    pub(crate) pos: usize,
    pub(crate) channels: u16,
    pub(crate) rate: u32,
    pub(crate) looped: bool,
}

impl Iterator for PlaySource {
    type Item = f32;
    fn next(&mut self) -> Option<f32> {
        if self.pos >= self.data.len() {
            if self.looped {
                self.pos = 0;
            } else {
                return None;
            }
        }
        let s = self.data[self.pos];
        self.pos += 1;
        Some(s)
    }
}

impl Source for PlaySource {
    fn current_frame_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> u16 {
        self.channels
    }
    fn sample_rate(&self) -> u32 {
        self.rate
    }
    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

pub(crate) fn output_devices() -> Vec<String> {
    use rodio::cpal::traits::{DeviceTrait, HostTrait};
    rodio::cpal::default_host()
        .output_devices()
        .map(|ds| ds.filter_map(|d| d.name().ok()).collect())
        .unwrap_or_default()
}

pub(crate) fn input_devices() -> Vec<String> {
    use rodio::cpal::traits::{DeviceTrait, HostTrait};
    rodio::cpal::default_host().input_devices().map(|ds| ds.filter_map(|d| d.name().ok()).collect()).unwrap_or_default()
}

/// Abre uma saída de áudio. O `bool` indica que o dispositivo pedido não foi encontrado e a saída padrão foi usada.
pub(crate) fn open_output(name: Option<&str>) -> Option<(OutputStream, OutputStreamHandle, bool)> {
    use rodio::cpal::traits::{DeviceTrait, HostTrait};
    if let Some(name) = name {
        if let Ok(mut devices) = rodio::cpal::default_host().output_devices() {
            if let Some(dev) = devices.find(|d| d.name().ok().as_deref() == Some(name)) {
                if let Ok((s, h)) = OutputStream::try_from_device(&dev) {
                    return Some((s, h, false));
                }
            }
        }
    }
    OutputStream::try_default().ok().map(|(s, h)| (s, h, name.is_some()))
}

pub(crate) fn is_virtual_cable(name: &str) -> bool {
    name.to_lowercase().contains("cable input")
}

// ---- microfone: captura (cpal) -> buffer -> fonte tocada na saída principal (rodio faz a conversão de taxa)

pub(crate) fn push_samples(
    buf: &Mutex<VecDeque<f32>>,
    level: &AtomicU32,
    max: usize,
    ch: usize,
    data: impl Iterator<Item = f32>,
) {
    let mut peak = 0f32;
    let mut b = lock(buf);
    for s in data {
        peak = peak.max(s.abs());
        b.push_back(s);
    }
    if b.len() > max {
        let mut extra = b.len() - max;
        extra -= extra % ch;
        b.drain(..extra);
    }
    level.store(peak.to_bits(), Ordering::Relaxed);
}

pub(crate) struct MicSource {
    pub(crate) buf: Arc<Mutex<VecDeque<f32>>>,
    pub(crate) local: Vec<f32>,
    pub(crate) pos: usize,
    pub(crate) channels: u16,
    pub(crate) rate: u32,
}

impl Iterator for MicSource {
    type Item = f32;
    fn next(&mut self) -> Option<f32> {
        if self.pos >= self.local.len() {
            self.local.clear();
            self.pos = 0;
            {
                let mut b = lock(&self.buf);
                let ch = self.channels as usize;
                let mut n = b.len().min(1024);
                n -= n % ch;
                self.local.extend(b.drain(..n));
            }
            if self.local.is_empty() {
                // Sem dados ainda: um quadro de silêncio (a fonte nunca termina).
                self.local.extend(std::iter::repeat(0.0).take(self.channels as usize));
            }
        }
        let s = self.local[self.pos];
        self.pos += 1;
        Some(s)
    }
}

impl Source for MicSource {
    fn current_frame_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> u16 {
        self.channels
    }
    fn sample_rate(&self) -> u32 {
        self.rate
    }
    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

pub(crate) fn open_mic(
    name: Option<&str>,
    handle: &OutputStreamHandle,
) -> Result<(rodio::cpal::Stream, Sink, Arc<AtomicU32>), String> {
    use rodio::cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    use rodio::cpal::SampleFormat;
    let host = rodio::cpal::default_host();
    let dev = name
        .and_then(|n| host.input_devices().ok()?.find(|d| d.name().ok().as_deref() == Some(n)))
        .or_else(|| host.default_input_device())
        .ok_or_else(|| "Nenhum microfone encontrado".to_string())?;
    let supported = dev.default_input_config().map_err(|e| format!("Microfone indisponível: {e}"))?;
    let format = supported.sample_format();
    let config: rodio::cpal::StreamConfig = supported.into();
    let ch = config.channels;
    let rate = config.sample_rate.0;
    let max = (rate as usize * ch as usize) / 6; // no máximo ~160 ms de atraso

    let buf = Arc::new(Mutex::new(VecDeque::<f32>::with_capacity(rate as usize)));
    let level = Arc::new(AtomicU32::new(0));
    let err = |e: rodio::cpal::StreamError| eprintln!("microfone: {e}");
    let (b, l, c) = (buf.clone(), level.clone(), ch as usize);
    let stream = match format {
        SampleFormat::F32 => dev.build_input_stream(
            &config,
            move |d: &[f32], _: &rodio::cpal::InputCallbackInfo| push_samples(&b, &l, max, c, d.iter().copied()),
            err,
            None,
        ),
        SampleFormat::I16 => dev.build_input_stream(
            &config,
            move |d: &[i16], _: &rodio::cpal::InputCallbackInfo| {
                push_samples(&b, &l, max, c, d.iter().map(|&x| x as f32 / 32768.0))
            },
            err,
            None,
        ),
        SampleFormat::U16 => dev.build_input_stream(
            &config,
            move |d: &[u16], _: &rodio::cpal::InputCallbackInfo| {
                push_samples(&b, &l, max, c, d.iter().map(|&x| (x as f32 - 32768.0) / 32768.0))
            },
            err,
            None,
        ),
        other => return Err(format!("Formato de microfone não suportado: {other:?}")),
    }
    .map_err(|e| format!("Não consegui abrir o microfone: {e}"))?;
    stream.play().map_err(|e| format!("Não consegui iniciar o microfone: {e}"))?;

    let sink = Sink::try_new(handle).map_err(|e| format!("Não consegui tocar o microfone: {e}"))?;
    sink.append(MicSource { buf, local: Vec::new(), pos: 0, channels: ch, rate });
    Ok((stream, sink, level))
}
