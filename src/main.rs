// Midi2Soundboard — soundboard nativo para controladores MIDI.
// Interface: egui/eframe · MIDI: midir · Áudio: rodio (WASAPI)
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eframe::egui::{self, Align2, Color32, FontId, Key, Pos2, Rect, RichText, Sense, Vec2};
use rodio::{OutputStream, OutputStreamHandle, Sink, Source};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::Write as _;
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const APP_NAME: &str = "Midi2Soundboard";
const SINGLE_INSTANCE_PORT: u16 = 47863;
const AUDIO_EXT: &[&str] = &["mp3", "wav", "ogg", "oga", "flac", "m4a", "aac", "mp4", "aif", "aiff", "caf"];

const BG: Color32 = Color32::from_rgb(14, 16, 20);
const PANEL: Color32 = Color32::from_rgb(23, 26, 33);
const PANEL2: Color32 = Color32::from_rgb(31, 35, 44);
const LINE: Color32 = Color32::from_rgb(42, 47, 58);
const TEXT: Color32 = Color32::from_rgb(232, 234, 240);
const MUTED: Color32 = Color32::from_rgb(139, 147, 165);
const ACCENT: Color32 = Color32::from_rgb(255, 90, 54);
const OK: Color32 = Color32::from_rgb(61, 220, 132);

const COLORS: [[u8; 3]; 12] = [
    [255, 90, 54], [255, 176, 46], [255, 209, 102], [168, 224, 108],
    [61, 220, 132], [46, 196, 182], [90, 169, 255], [123, 140, 255],
    [199, 146, 234], [255, 123, 172], [255, 77, 109], [154, 163, 181],
];

// ---------------------------------------------------------------- configuração

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
enum Mode {
    #[default]
    OneShot,
    Overlap,
    Toggle,
    Hold,
}

impl Mode {
    const ALL: [Mode; 4] = [Mode::OneShot, Mode::Overlap, Mode::Toggle, Mode::Hold];
    fn label(self) -> &'static str {
        match self {
            Mode::OneShot => "Tocar do início",
            Mode::Overlap => "Sobrepor",
            Mode::Toggle => "Liga / desliga",
            Mode::Hold => "Enquanto segurar",
        }
    }
    fn short(self) -> &'static str {
        match self {
            Mode::OneShot => "início",
            Mode::Overlap => "sobrepor",
            Mode::Toggle => "liga/desl.",
            Mode::Hold => "segurar",
        }
    }
    fn hint(self) -> &'static str {
        match self {
            Mode::OneShot => "Cada batida reinicia o som.",
            Mode::Overlap => "Cada batida toca uma nova cópia por cima.",
            Mode::Toggle => "Uma batida liga, a próxima desliga.",
            Mode::Hold => "Toca só enquanto o pad estiver pressionado.",
        }
    }
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
struct Pad {
    id: u64,
    name: String,
    color: [u8; 3],
    note: Option<u8>,
    key: Option<String>,
    mode: Mode,
    looped: bool,
    volume: f32,
    velocity: bool,
    sound: Option<String>,
    sound_name: String,
}

impl Default for Pad {
    fn default() -> Self {
        Pad {
            id: 0,
            name: "Novo pad".into(),
            color: COLORS[0],
            note: None,
            key: None,
            mode: Mode::OneShot,
            looped: false,
            volume: 1.0,
            velocity: true,
            sound: None,
            sound_name: String::new(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
struct Config {
    pads: Vec<Pad>,
    master: f32,
    /// Saída principal (para o Discord: o cabo virtual).
    output_device: Option<String>,
    out_volume: f32,
    /// Monitor: uma segunda saída para você ouvir os sons no fone.
    monitor_enabled: bool,
    monitor_device: Option<String>,
    monitor_volume: f32,
    /// Microfone misturado com os sons na saída principal.
    mic_enabled: bool,
    mic_device: Option<String>,
    mic_volume: f32,
    mic_muted: bool,
    mic_mute_note: Option<u8>,
    stop_note: Option<u8>,
    autostart: bool,
    next_id: u64,
}

impl Default for Config {
    fn default() -> Self {
        // Grade 4x4 com o pad 1 embaixo à esquerda (notas 36..51), igual aos controladores estilo MPC.
        let keys = ["1", "2", "3", "4", "Q", "W", "E", "R", "A", "S", "D", "F", "Z", "X", "C", "V"];
        let pads = (0..16)
            .map(|i| {
                let (row, col) = (i / 4, i % 4);
                Pad {
                    id: i as u64 + 1,
                    name: format!("Pad {}", i + 1),
                    color: COLORS[i % COLORS.len()],
                    note: Some((36 + (3 - row) * 4 + col) as u8),
                    key: Some(keys[i].to_string()),
                    ..Pad::default()
                }
            })
            .collect();
        Config {
            pads,
            master: 0.9,
            output_device: None,
            out_volume: 1.0,
            monitor_enabled: false,
            monitor_device: None,
            monitor_volume: 0.8,
            mic_enabled: false,
            mic_device: None,
            mic_volume: 1.0,
            mic_muted: false,
            mic_mute_note: None,
            stop_note: None,
            autostart: true,
            next_id: 17,
        }
    }
}

fn data_dir() -> PathBuf {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_default())
        .join(APP_NAME)
}
fn sounds_dir() -> PathBuf {
    data_dir().join("sons")
}
fn config_path() -> PathBuf {
    data_dir().join("config.json")
}

fn load_config() -> Config {
    let path = config_path();
    match std::fs::read_to_string(&path) {
        Ok(s) => match serde_json::from_str(&s) {
            Ok(c) => c,
            Err(_) => {
                // Guarda o arquivo estragado em vez de sobrescrever sem aviso.
                let _ = std::fs::copy(&path, path.with_extension("json.bak"));
                Config::default()
            }
        },
        Err(_) => Config::default(),
    }
}

fn save_config(c: &Config) {
    let _ = std::fs::create_dir_all(data_dir());
    if let Ok(s) = serde_json::to_string_pretty(c) {
        let tmp = config_path().with_extension("tmp");
        if std::fs::write(&tmp, s).is_ok() {
            let _ = std::fs::rename(&tmp, config_path());
        }
    }
}

fn note_label(n: u8) -> String {
    const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    format!("{}{} ({})", NAMES[(n % 12) as usize], n as i32 / 12 - 2, n)
}

fn rgb(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgb(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()))
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

// ---------------------------------------------------------------- áudio

struct Decoded {
    samples: Arc<Vec<f32>>,
    channels: u16,
    rate: u32,
    duration: f32,
}

fn decode(path: &Path) -> Result<Decoded, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("Não consegui abrir o arquivo: {e}"))?;
    let dec = rodio::Decoder::new(std::io::BufReader::new(file))
        .map_err(|_| "Formato de áudio não suportado".to_string())?;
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
struct PlaySource {
    data: Arc<Vec<f32>>,
    pos: usize,
    channels: u16,
    rate: u32,
    looped: bool,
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

fn output_devices() -> Vec<String> {
    use rodio::cpal::traits::{DeviceTrait, HostTrait};
    rodio::cpal::default_host()
        .output_devices()
        .map(|ds| ds.filter_map(|d| d.name().ok()).collect())
        .unwrap_or_default()
}

fn input_devices() -> Vec<String> {
    use rodio::cpal::traits::{DeviceTrait, HostTrait};
    rodio::cpal::default_host()
        .input_devices()
        .map(|ds| ds.filter_map(|d| d.name().ok()).collect())
        .unwrap_or_default()
}

/// Abre uma saída de áudio. O `bool` indica que o dispositivo pedido não foi encontrado e a saída padrão foi usada.
fn open_output(name: Option<&str>) -> Option<(OutputStream, OutputStreamHandle, bool)> {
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

fn device_combo(ui: &mut egui::Ui, id: &str, current: &mut Option<String>, list: &[String], default_label: &str) -> bool {
    let mut changed = false;
    let text = current.clone().unwrap_or_else(|| default_label.to_string());
    egui::ComboBox::from_id_salt(id).selected_text(text.chars().take(44).collect::<String>()).width(360.0).show_ui(ui, |ui| {
        if ui.selectable_label(current.is_none(), default_label).clicked() && current.is_some() {
            *current = None;
            changed = true;
        }
        for d in list {
            if ui.selectable_label(current.as_deref() == Some(d.as_str()), d).clicked() && current.as_deref() != Some(d.as_str()) {
                *current = Some(d.clone());
                changed = true;
            }
        }
    });
    changed
}

fn open_url(url: &str) {
    #[cfg(windows)]
    let _ = std::process::Command::new("explorer").arg(url).spawn();
    #[cfg(not(windows))]
    let _ = std::process::Command::new("xdg-open").arg(url).spawn();
}

fn is_virtual_cable(name: &str) -> bool {
    name.to_lowercase().contains("cable input")
}

// ---- microfone: captura (cpal) -> buffer -> fonte tocada na saída principal (rodio faz a conversão de taxa)

fn push_samples(buf: &Mutex<VecDeque<f32>>, level: &AtomicU32, max: usize, ch: usize, data: impl Iterator<Item = f32>) {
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

struct MicSource {
    buf: Arc<Mutex<VecDeque<f32>>>,
    local: Vec<f32>,
    pos: usize,
    channels: u16,
    rate: u32,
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

fn open_mic(name: Option<&str>, handle: &OutputStreamHandle) -> Result<(rodio::cpal::Stream, Sink, Arc<AtomicU32>), String> {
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

// ---------------------------------------------------------------- motor (compartilhado com a thread MIDI)

#[derive(Clone, Copy, PartialEq, Eq)]
enum Learn {
    Note(u64),
    Stop,
    MicMute,
}

struct Voice {
    /// Um sink por saída; o `bool` marca o monitor.
    sinks: Vec<(Sink, bool)>,
    base: f32,
    duration: f32,
    looped: bool,
    started: Instant,
}

impl Voice {
    fn done(&self) -> bool {
        self.sinks.iter().all(|(s, _)| s.empty())
    }
    fn stop(&self) {
        for (s, _) in &self.sinks {
            s.stop();
        }
    }
}

struct Engine {
    cfg: Config,
    sounds: HashMap<String, Arc<Decoded>>,
    voices: HashMap<u64, Vec<Voice>>,
    handle: Option<OutputStreamHandle>,
    monitor: Option<OutputStreamHandle>,
    mic_sink: Option<Sink>,
    learn: Option<Learn>,
    last_note: Option<(u8, u8, u8)>,
    hits: HashMap<u64, Instant>,
    dirty: bool,
    repaint: Option<egui::Context>,
    toast: Option<(String, Instant)>,
}

impl Engine {
    fn pad_idx(&self, id: u64) -> Option<usize> {
        self.cfg.pads.iter().position(|p| p.id == id)
    }

    fn toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), Instant::now()));
    }

    fn add_pad(&mut self) -> u64 {
        let id = self.cfg.next_id;
        self.cfg.next_id += 1;
        let color = COLORS[self.cfg.pads.len() % COLORS.len()];
        self.cfg.pads.push(Pad { id, color, ..Pad::default() });
        self.dirty = true;
        id
    }

    fn trigger(&mut self, idx: usize, vel: u8) {
        let pad = self.cfg.pads[idx].clone();
        self.hits.insert(pad.id, Instant::now());
        let Some(snd) = pad.sound.as_ref().and_then(|s| self.sounds.get(s)).cloned() else { return };
        let targets: Vec<(OutputStreamHandle, bool)> =
            [self.handle.clone().map(|h| (h, false)), self.monitor.clone().map(|h| (h, true))].into_iter().flatten().collect();
        if targets.is_empty() {
            return;
        }
        let base = pad.volume * if pad.velocity { 0.25 + 0.75 * vel as f32 / 127.0 } else { 1.0 };
        let (vol_main, vol_mon) = (base * self.cfg.master * self.cfg.out_volume, base * self.cfg.master * self.cfg.monitor_volume);

        let list = self.voices.entry(pad.id).or_default();
        list.retain(|v| !v.done());
        if pad.mode == Mode::Toggle && !list.is_empty() {
            for v in list.drain(..) {
                v.stop();
            }
            return;
        }
        if pad.mode != Mode::Overlap {
            for v in list.drain(..) {
                v.stop();
            }
        }
        let mut sinks = Vec::new();
        for (h, is_monitor) in targets {
            let Ok(sink) = Sink::try_new(&h) else { continue };
            sink.set_volume(if is_monitor { vol_mon } else { vol_main });
            sink.append(PlaySource {
                data: snd.samples.clone(),
                pos: 0,
                channels: snd.channels,
                rate: snd.rate,
                looped: pad.looped,
            });
            sinks.push((sink, is_monitor));
        }
        if !sinks.is_empty() {
            list.push(Voice { sinks, base, duration: snd.duration, looped: pad.looped, started: Instant::now() });
        }
    }

    fn release(&mut self, idx: usize) {
        if self.cfg.pads[idx].mode == Mode::Hold {
            let id = self.cfg.pads[idx].id;
            self.stop_pad(id);
        }
    }

    fn stop_pad(&mut self, id: u64) {
        if let Some(list) = self.voices.remove(&id) {
            for v in list {
                v.stop();
            }
        }
    }

    fn stop_all(&mut self) {
        for (_, list) in self.voices.drain() {
            for v in list {
                v.stop();
            }
        }
    }

    /// Reaplica volume geral, das saídas e do microfone aos sons que estão tocando.
    fn apply_volumes(&self) {
        let c = &self.cfg;
        for list in self.voices.values() {
            for v in list {
                for (s, is_monitor) in &v.sinks {
                    s.set_volume(v.base * c.master * if *is_monitor { c.monitor_volume } else { c.out_volume });
                }
            }
        }
        if let Some(s) = &self.mic_sink {
            s.set_volume(if c.mic_muted { 0.0 } else { c.mic_volume });
        }
    }

    fn toggle_mic_mute(&mut self) {
        self.cfg.mic_muted = !self.cfg.mic_muted;
        self.apply_volumes();
        self.dirty = true;
    }

    /// Libera uma nota de qualquer outro uso antes de ligá-la a algo novo.
    fn free_note(&mut self, note: u8) {
        for p in &mut self.cfg.pads {
            if p.note == Some(note) {
                p.note = None;
            }
        }
        if self.cfg.stop_note == Some(note) {
            self.cfg.stop_note = None;
        }
        if self.cfg.mic_mute_note == Some(note) {
            self.cfg.mic_mute_note = None;
        }
    }

    /// Progresso (0..1) do som mais recente do pad, se estiver tocando.
    fn progress(&self, id: u64) -> Option<f32> {
        let v = self.voices.get(&id)?.iter().rev().find(|v| !v.done())?;
        let e = v.started.elapsed().as_secs_f32();
        Some(if v.looped { (e % v.duration) / v.duration } else { (e / v.duration).min(1.0) })
    }

    fn cleanup(&mut self) {
        for list in self.voices.values_mut() {
            list.retain(|v| !v.done());
        }
        self.voices.retain(|_, l| !l.is_empty());
    }

    fn midi(&mut self, msg: &[u8]) {
        if msg.len() < 3 {
            return;
        }
        let (status, note, vel) = (msg[0], msg[1], msg[2]);
        let cmd = status & 0xF0;
        if cmd == 0x90 && vel > 0 {
            self.last_note = Some((note, vel, (status & 0x0F) + 1));
            match self.learn.take() {
                Some(Learn::Note(id)) => {
                    self.free_note(note);
                    if let Some(i) = self.pad_idx(id) {
                        self.cfg.pads[i].note = Some(note);
                        self.hits.insert(id, Instant::now());
                        let name = self.cfg.pads[i].name.clone();
                        self.toast(format!("Nota {} ligada a “{}”", note_label(note), name));
                    }
                    self.dirty = true;
                    return;
                }
                Some(Learn::Stop) => {
                    self.free_note(note);
                    self.cfg.stop_note = Some(note);
                    self.toast("Nota de parar tudo definida");
                    self.dirty = true;
                    return;
                }
                Some(Learn::MicMute) => {
                    self.free_note(note);
                    self.cfg.mic_mute_note = Some(note);
                    self.toast("Nota de mutar o microfone definida");
                    self.dirty = true;
                    return;
                }
                None => {}
            }
            if self.cfg.stop_note == Some(note) {
                self.stop_all();
                return;
            }
            if self.cfg.mic_mute_note == Some(note) {
                self.toggle_mic_mute();
                let msg = if self.cfg.mic_muted { "Microfone mutado" } else { "Microfone ligado" };
                self.toast(msg);
                return;
            }
            let idxs: Vec<usize> = (0..self.cfg.pads.len()).filter(|&i| self.cfg.pads[i].note == Some(note)).collect();
            for i in idxs {
                self.trigger(i, vel);
            }
        } else if cmd == 0x80 || (cmd == 0x90 && vel == 0) {
            let idxs: Vec<usize> = (0..self.cfg.pads.len()).filter(|&i| self.cfg.pads[i].note == Some(note)).collect();
            for i in idxs {
                self.release(i);
            }
        }
    }
}

fn gc_sound(e: &mut Engine, old: Option<String>) {
    let Some(old) = old else { return };
    if e.cfg.pads.iter().any(|p| p.sound.as_deref() == Some(old.as_str())) {
        return;
    }
    e.sounds.remove(&old);
    let _ = std::fs::remove_file(sounds_dir().join(&old));
}

fn sanitize(name: &str) -> String {
    name.chars().map(|c| if c.is_alphanumeric() || ".-_ ".contains(c) { c } else { '_' }).collect()
}

fn is_default_name(n: &str) -> bool {
    n == "Novo pad" || n.strip_prefix("Pad ").is_some_and(|r| !r.is_empty() && r.chars().all(|c| c.is_ascii_digit()))
}

fn assign_sound(e: &mut Engine, idx: usize, path: &Path) -> Result<(), String> {
    let fname = path.file_name().and_then(|s| s.to_str()).unwrap_or("som").to_string();
    let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
    if !AUDIO_EXT.contains(&ext.as_str()) {
        return Err(format!("“{fname}” não parece um arquivo de áudio"));
    }
    let decoded = decode(path).map_err(|err| format!("{fname}: {err}"))?;
    std::fs::create_dir_all(sounds_dir()).map_err(|err| format!("Não consegui criar a pasta de sons: {err}"))?;
    let id = e.cfg.next_id;
    e.cfg.next_id += 1;
    let stored = format!("{id}_{}", sanitize(&fname));
    std::fs::copy(path, sounds_dir().join(&stored)).map_err(|err| format!("Não consegui copiar o som: {err}"))?;
    e.sounds.insert(stored.clone(), Arc::new(decoded));
    let pad_id = e.cfg.pads[idx].id;
    e.stop_pad(pad_id);
    let old = e.cfg.pads[idx].sound.replace(stored);
    e.cfg.pads[idx].sound_name = fname.clone();
    if is_default_name(&e.cfg.pads[idx].name) {
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or(&fname);
        e.cfg.pads[idx].name = stem.chars().take(40).collect();
    }
    gc_sound(e, old);
    e.dirty = true;
    Ok(())
}

// ---------------------------------------------------------------- MIDI (thread própria: funciona com a janela minimizada)

fn spawn_midi(engine: Arc<Mutex<Engine>>, status: Arc<Mutex<Vec<String>>>) {
    std::thread::spawn(move || {
        let mut conns: Vec<midir::MidiInputConnection<()>> = Vec::new();
        let mut current: Option<Vec<String>> = None;
        loop {
            let names: Vec<String> = match midir::MidiInput::new("m2s-scan") {
                Ok(mi) => mi.ports().iter().filter_map(|p| mi.port_name(p).ok()).collect(),
                Err(_) => Vec::new(),
            };
            if current.as_ref() != Some(&names) {
                conns.clear();
                let mut shown = Vec::new();
                for name in &names {
                    let Ok(mi) = midir::MidiInput::new(APP_NAME) else { continue };
                    let ports = mi.ports();
                    let Some(port) = ports.iter().find(|p| mi.port_name(p).ok().as_deref() == Some(name.as_str())).cloned() else {
                        continue;
                    };
                    let eng = engine.clone();
                    let res = mi.connect(
                        &port,
                        "m2s-in",
                        move |_ts, msg, _| {
                            let mut e = lock(&eng);
                            e.midi(msg);
                            if let Some(c) = &e.repaint {
                                c.request_repaint();
                            }
                        },
                        (),
                    );
                    match res {
                        Ok(c) => {
                            conns.push(c);
                            shown.push(name.clone());
                        }
                        Err(_) => shown.push(format!("{name} (em uso por outro programa)")),
                    }
                }
                current = Some(names);
                *lock(&status) = shown;
                if let Some(c) = &lock(&engine).repaint {
                    c.request_repaint();
                }
            }
            std::thread::sleep(Duration::from_secs(2));
        }
    });
}

// ---------------------------------------------------------------- iniciar com o Windows

#[cfg(windows)]
mod autostart {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;
    const RUN: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
    const NAME: &str = "Midi2Soundboard";

    pub fn is_enabled() -> bool {
        RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey(RUN)
            .and_then(|k| k.get_value::<String, _>(NAME))
            .is_ok()
    }

    pub fn set(on: bool) -> std::io::Result<()> {
        let (key, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(RUN)?;
        if on {
            let exe = std::env::current_exe()?;
            key.set_value(NAME, &format!("\"{}\" --minimizado", exe.display()))
        } else {
            match key.delete_value(NAME) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            }
        }
    }
}

#[cfg(not(windows))]
mod autostart {
    pub fn is_enabled() -> bool {
        false
    }
    pub fn set(_on: bool) -> std::io::Result<()> {
        Ok(())
    }
}

// ---------------------------------------------------------------- interface

struct App {
    engine: Arc<Mutex<Engine>>,
    midi_status: Arc<Mutex<Vec<String>>>,
    main_stream: Option<OutputStream>,
    monitor_stream: Option<OutputStream>,
    mic_stream: Option<rodio::cpal::Stream>,
    mic_level: Arc<AtomicU32>,
    mic_peak: f32,
    devices: Vec<String>,
    inputs: Vec<String>,
    show_audio: bool,
    edit: bool,
    selected: Option<u64>,
    learn_key: Option<u64>,
    confirm_delete: Option<u64>,
    mouse_held: Option<u64>,
    start_minimized: bool,
    first_frame: bool,
    dirty_since: Option<Instant>,
    autostart_on: bool,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>, start_minimized: bool, listener: TcpListener) -> Self {
        let ctx = cc.egui_ctx.clone();
        let mut visuals = egui::Visuals::dark();
        visuals.panel_fill = BG;
        visuals.window_fill = PANEL;
        visuals.extreme_bg_color = PANEL2;
        visuals.selection.bg_fill = ACCENT;
        visuals.widgets.inactive.weak_bg_fill = PANEL2;
        visuals.widgets.inactive.bg_fill = PANEL2;
        ctx.set_visuals(visuals);
        ctx.style_mut(|s| {
            s.spacing.button_padding = Vec2::new(10.0, 5.0);
            s.spacing.item_spacing = Vec2::new(8.0, 6.0);
        });

        let mut cfg = load_config();
        if cfg.pads.is_empty() {
            cfg = Config::default();
        }
        if cfg.autostart {
            let _ = autostart::set(true); // atualiza o caminho caso o .exe tenha mudado de lugar
        }
        let autostart_on = autostart::is_enabled();

        let files: HashSet<String> = cfg.pads.iter().filter_map(|p| p.sound.clone()).collect();
        let engine = Arc::new(Mutex::new(Engine {
            cfg,
            sounds: HashMap::new(),
            voices: HashMap::new(),
            handle: None,
            monitor: None,
            mic_sink: None,
            learn: None,
            last_note: None,
            hits: HashMap::new(),
            dirty: false,
            repaint: Some(ctx.clone()),
            toast: None,
        }));

        // Carrega os sons salvos em segundo plano.
        let eng = engine.clone();
        std::thread::spawn(move || {
            for f in files {
                let res = decode(&sounds_dir().join(&f));
                let mut e = lock(&eng);
                match res {
                    Ok(d) => {
                        e.sounds.insert(f, Arc::new(d));
                    }
                    Err(_) => e.toast(format!("Não consegui carregar o som {f}")),
                }
                if let Some(c) = &e.repaint {
                    c.request_repaint();
                }
            }
        });

        // Se abrirem o app de novo, a janela que já está aberta aparece.
        let eng = engine.clone();
        std::thread::spawn(move || {
            for s in listener.incoming() {
                if s.is_ok() {
                    if let Some(c) = &lock(&eng).repaint {
                        c.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                        c.send_viewport_cmd(egui::ViewportCommand::Focus);
                        c.request_repaint();
                    }
                }
            }
        });

        let midi_status = Arc::new(Mutex::new(Vec::new()));
        spawn_midi(engine.clone(), midi_status.clone());

        let mut app = App {
            engine,
            midi_status,
            main_stream: None,
            monitor_stream: None,
            mic_stream: None,
            mic_level: Arc::new(AtomicU32::new(0)),
            mic_peak: 0.0,
            devices: output_devices(),
            inputs: input_devices(),
            show_audio: false,
            edit: false,
            selected: None,
            learn_key: None,
            confirm_delete: None,
            mouse_held: None,
            start_minimized,
            first_frame: true,
            dirty_since: None,
            autostart_on,
        };
        let eng = app.engine.clone();
        app.apply_audio(&mut lock(&eng));
        app
    }

    /// (Re)abre saída principal, monitor e microfone conforme a configuração.
    fn apply_audio(&mut self, e: &mut Engine) {
        e.stop_all();
        e.mic_sink = None;
        self.mic_stream = None;
        e.handle = None;
        e.monitor = None;
        self.main_stream = None;
        self.monitor_stream = None;

        match open_output(e.cfg.output_device.as_deref()) {
            Some((s, h, fallback)) => {
                self.main_stream = Some(s);
                e.handle = Some(h);
                if fallback {
                    e.toast("A saída escolhida não foi encontrada; usando a padrão do Windows");
                }
            }
            None => e.toast("Nenhuma saída de áudio encontrada"),
        }
        if e.cfg.monitor_enabled && e.cfg.monitor_device != e.cfg.output_device {
            if let Some((s, h, _)) = open_output(e.cfg.monitor_device.as_deref()) {
                self.monitor_stream = Some(s);
                e.monitor = Some(h);
            }
        }
        if e.cfg.mic_enabled {
            if let Some(h) = e.handle.clone() {
                match open_mic(e.cfg.mic_device.as_deref(), &h) {
                    Ok((stream, sink, level)) => {
                        self.mic_stream = Some(stream);
                        e.mic_sink = Some(sink);
                        self.mic_level = level;
                    }
                    Err(err) => e.toast(err),
                }
            }
        }
        e.apply_volumes();
    }

    fn handle_keys(&mut self, ctx: &egui::Context, e: &mut Engine) {
        let events = ctx.input(|i| i.events.clone());
        let typing = ctx.wants_keyboard_input();
        for ev in events {
            let egui::Event::Key { key, pressed, repeat, modifiers, .. } = ev else { continue };
            if let Some(pid) = self.learn_key {
                if pressed {
                    if key != Key::Escape {
                        let name = key.name().to_string();
                        for p in &mut e.cfg.pads {
                            if p.key.as_deref() == Some(name.as_str()) {
                                p.key = None;
                            }
                        }
                        if let Some(i) = e.pad_idx(pid) {
                            e.cfg.pads[i].key = Some(name);
                        }
                        e.dirty = true;
                    }
                    self.learn_key = None;
                }
                continue;
            }
            if key == Key::Escape {
                if pressed {
                    e.learn = None;
                    e.stop_all();
                }
                continue;
            }
            if typing || repeat || modifiers.ctrl || modifiers.alt || modifiers.command {
                continue;
            }
            let name = key.name();
            let idxs: Vec<usize> = (0..e.cfg.pads.len()).filter(|&i| e.cfg.pads[i].key.as_deref() == Some(name)).collect();
            for i in idxs {
                if pressed {
                    e.trigger(i, 110);
                } else {
                    e.release(i);
                }
            }
        }
    }

    fn handle_drops(&mut self, ctx: &egui::Context, e: &mut Engine) {
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).collect());
        if dropped.is_empty() {
            return;
        }
        let mut target = if self.edit { self.selected } else { None };
        for path in dropped {
            let idx = match target.take().and_then(|id| e.pad_idx(id)) {
                Some(i) => i,
                None => match e.cfg.pads.iter().position(|p| p.sound.is_none()) {
                    Some(i) => i,
                    None => {
                        e.add_pad();
                        e.cfg.pads.len() - 1
                    }
                },
            };
            if let Err(err) = assign_sound(e, idx, &path) {
                e.toast(err);
            }
        }
    }

    fn top_bar(&mut self, ctx: &egui::Context, e: &mut Engine) {
        egui::TopBottomPanel::top("top").frame(egui::Frame::side_top_panel(&ctx.style()).fill(PANEL)).show(ctx, |ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("Midi2Soundboard").size(17.0).strong().color(TEXT));
                ui.add_space(8.0);
                let st = lock(&self.midi_status).clone();
                let (col, txt) = if st.is_empty() {
                    (Color32::from_gray(90), "Nenhum controlador MIDI — conecte o cabo USB-C".to_string())
                } else {
                    (OK, st.join(", "))
                };
                let (r, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
                ui.painter().circle_filled(r.center(), 4.5, col);
                ui.label(RichText::new(txt).small().color(MUTED));

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let label = if self.edit { "Concluir" } else { "Editar" };
                    if ui.add(egui::Button::new(label).selected(self.edit)).clicked() {
                        self.edit = !self.edit;
                        e.learn = None;
                        self.learn_key = None;
                        self.confirm_delete = None;
                    }
                    if ui.button("Parar tudo").on_hover_text("Atalho: Esc").clicked() {
                        e.stop_all();
                    }

                    if ui.add(egui::Button::new("Áudio / Discord").selected(self.show_audio)).clicked() {
                        self.show_audio = !self.show_audio;
                        if self.show_audio {
                            self.devices = output_devices();
                            self.inputs = input_devices();
                        }
                    }
                    if e.cfg.mic_enabled && e.mic_sink.is_some() {
                        let (txt, col) = if e.cfg.mic_muted { ("Mic: mudo", Color32::from_rgb(255, 110, 130)) } else { ("Mic: ligado", OK) };
                        if ui.button(RichText::new(txt).color(col)).on_hover_text("Clique para mutar/desmutar o microfone").clicked() {
                            e.toggle_mic_mute();
                        }
                    }
                    let mut m = e.cfg.master;
                    if ui.add(egui::Slider::new(&mut m, 0.0..=1.0).show_value(false)).changed() {
                        e.cfg.master = m;
                        e.apply_volumes();
                        e.dirty = true;
                    }
                    ui.label(RichText::new("Volume").color(MUTED));
                });
            });
            ui.add_space(6.0);
        });

        if self.edit {
            egui::TopBottomPanel::top("editbar")
                .frame(egui::Frame::side_top_panel(&ctx.style()).fill(Color32::from_rgb(28, 22, 17)))
                .show(ctx, |ui| {
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Edição:").strong());
                        ui.label(RichText::new("clique num pad para configurar ou arraste áudios para a janela").color(MUTED));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let mut auto = self.autostart_on;
                            if ui.checkbox(&mut auto, "Iniciar com o Windows").changed() {
                                match autostart::set(auto) {
                                    Ok(()) => {
                                        self.autostart_on = auto;
                                        e.cfg.autostart = auto;
                                        e.dirty = true;
                                    }
                                    Err(_) => e.toast("Não consegui mudar a inicialização automática"),
                                }
                            }
                            ui.separator();
                            if ui.button("+ Pad").clicked() {
                                let id = e.add_pad();
                                self.selected = Some(id);
                            }
                            let learning = e.learn == Some(Learn::Stop);
                            let txt = if learning { "Bata no pad…" } else { "Aprender" };
                            if ui.add(egui::Button::new(txt).selected(learning)).clicked() {
                                e.learn = if learning { None } else { Some(Learn::Stop) };
                            }
                            let stop = e.cfg.stop_note.map(note_label).unwrap_or_else(|| "—".into());
                            ui.label(RichText::new(format!("Parar tudo via MIDI: {stop}")).color(MUTED));
                        });
                    });
                    ui.add_space(4.0);
                });
        }

        egui::TopBottomPanel::bottom("status").frame(egui::Frame::side_top_panel(&ctx.style()).fill(PANEL)).show(ctx, |ui| {
            ui.horizontal(|ui| {
                let last = match e.last_note {
                    Some((n, v, ch)) => format!("Última nota: {} · força {v} · canal {ch}", note_label(n)),
                    None => "Última nota: —".into(),
                };
                ui.label(RichText::new(last).monospace().small().color(MUTED));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new("Esc = parar tudo").small().color(MUTED));
                });
            });
        });
    }

    /// Conteúdo da janela "Áudio / Discord". Devolve `true` se for preciso reabrir os dispositivos.
    fn audio_settings(&mut self, ui: &mut egui::Ui, e: &mut Engine) -> bool {
        let mut rebuild = false;
        let section = |ui: &mut egui::Ui, t: &str| {
            ui.add_space(10.0);
            ui.label(RichText::new(t).strong().color(TEXT));
        };

        // --- assistente do Discord
        let cable = self.devices.iter().find(|d| is_virtual_cable(d)).cloned();
        egui::Frame::group(ui.style()).fill(PANEL2).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Usar no Discord").strong().color(TEXT));
            match &cable {
                Some(c) => {
                    ui.label(RichText::new(format!("Cabo virtual encontrado: {c}")).color(OK));
                    if ui.button("Configurar para o Discord").clicked() {
                        e.cfg.output_device = Some(c.clone());
                        e.cfg.monitor_enabled = true;
                        e.cfg.monitor_device = None;
                        e.cfg.mic_enabled = true;
                        e.cfg.mic_muted = false;
                        e.dirty = true;
                        rebuild = true;
                        e.toast("Pronto! Agora escolha CABLE Output como entrada no Discord");
                    }
                    ui.label(
                        RichText::new(
                            "No Discord: Configurações → Voz e vídeo → Dispositivo de entrada → CABLE Output. \
                             Desligue também a supressão de ruído do Discord, senão ele pode cortar os sons.",
                        )
                        .small()
                        .color(MUTED),
                    );
                }
                None => {
                    ui.label(
                        RichText::new(
                            "Para os sons chegarem no Discord é preciso um microfone virtual. \
                             Instale o VB-Audio Virtual Cable (grátis), reinicie o PC e volte aqui.",
                        )
                        .color(MUTED),
                    );
                    ui.horizontal(|ui| {
                        if ui.button("Baixar VB-Cable").clicked() {
                            open_url("https://vb-audio.com/Cable/");
                        }
                        if ui.button("Procurar de novo").clicked() {
                            self.devices = output_devices();
                            self.inputs = input_devices();
                        }
                    });
                }
            }
        });

        // --- saída principal
        section(ui, "Saída principal");
        ui.label(RichText::new("Para onde vão os sons e o microfone. Para o Discord: CABLE Input.").small().color(MUTED));
        rebuild |= device_combo(ui, "out_dev", &mut e.cfg.output_device, &self.devices, "Padrão do Windows");
        let mut v = e.cfg.out_volume;
        if ui.add(egui::Slider::new(&mut v, 0.0..=1.5).text("volume").custom_formatter(|n, _| format!("{:.0}%", n * 100.0))).changed() {
            e.cfg.out_volume = v;
            e.apply_volumes();
            e.dirty = true;
        }

        // --- monitor
        section(ui, "Ouvir no meu fone (monitor)");
        if ui.checkbox(&mut e.cfg.monitor_enabled, "Tocar os sons também em outra saída").changed() {
            rebuild = true;
            e.dirty = true;
        }
        if e.cfg.monitor_enabled {
            rebuild |= device_combo(ui, "mon_dev", &mut e.cfg.monitor_device, &self.devices, "Padrão do Windows");
            if e.cfg.monitor_device == e.cfg.output_device {
                ui.label(RichText::new("O monitor está na mesma saída que a principal, então não toca duas vezes.").small().color(MUTED));
            }
            let mut v = e.cfg.monitor_volume;
            if ui.add(egui::Slider::new(&mut v, 0.0..=1.5).text("volume").custom_formatter(|n, _| format!("{:.0}%", n * 100.0))).changed() {
                e.cfg.monitor_volume = v;
                e.apply_volumes();
                e.dirty = true;
            }
        }

        // --- microfone
        section(ui, "Microfone junto com os sons");
        if ui.checkbox(&mut e.cfg.mic_enabled, "Misturar meu microfone na saída principal").changed() {
            rebuild = true;
            e.dirty = true;
        }
        if e.cfg.mic_enabled {
            rebuild |= device_combo(ui, "mic_dev", &mut e.cfg.mic_device, &self.inputs, "Microfone padrão do Windows");
            let mut v = e.cfg.mic_volume;
            if ui.add(egui::Slider::new(&mut v, 0.0..=2.0).text("volume").custom_formatter(|n, _| format!("{:.0}%", n * 100.0))).changed() {
                e.cfg.mic_volume = v;
                e.apply_volumes();
                e.dirty = true;
            }
            ui.horizontal(|ui| {
                let mut muted = e.cfg.mic_muted;
                if ui.checkbox(&mut muted, "Mudo").changed() {
                    e.toggle_mic_mute();
                }
                // medidor de nível
                let level = f32::from_bits(self.mic_level.load(Ordering::Relaxed));
                self.mic_peak = (self.mic_peak * 0.85).max(level);
                let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width().min(220.0), 8.0), Sense::hover());
                ui.painter().rect_filled(r, 4.0, LINE);
                let w = r.width() * self.mic_peak.sqrt().min(1.0);
                let col = if e.cfg.mic_muted { MUTED } else { OK };
                ui.painter().rect_filled(Rect::from_min_size(r.min, Vec2::new(w, r.height())), 4.0, col);
            });
            ui.horizontal(|ui| {
                let n = e.cfg.mic_mute_note.map(note_label).unwrap_or_else(|| "—".into());
                ui.label(RichText::new(format!("Mutar pelo MIDI: {n}")).color(MUTED));
                let learning = e.learn == Some(Learn::MicMute);
                if ui.add(egui::Button::new(if learning { "Bata no pad…" } else { "Aprender" }).selected(learning)).clicked() {
                    e.learn = if learning { None } else { Some(Learn::MicMute) };
                }
                if ui.button("Limpar").clicked() {
                    e.cfg.mic_mute_note = None;
                    e.dirty = true;
                }
            });
            ui.label(
                RichText::new("Com isso ligado, não use o \"Escutar este dispositivo\" do Windows (sua voz sairia dobrada).")
                    .small()
                    .color(MUTED),
            );
        }
        ui.add_space(6.0);
        rebuild
    }

    fn editor(&mut self, ui: &mut egui::Ui, e: &mut Engine) {
        ui.add_space(8.0);
        ui.label(RichText::new("Configurar pad").size(16.0).strong());
        ui.add_space(6.0);
        let Some(idx) = self.selected.and_then(|id| e.pad_idx(id)) else {
            ui.label(RichText::new("Clique num pad para editar o nome, o som, a nota MIDI e o modo de tocar.").color(MUTED));
            ui.add_space(6.0);
            ui.label(RichText::new("Dica: arraste vários arquivos de áudio de uma vez para a janela e eles vão preenchendo os pads vazios.").color(MUTED));
            return;
        };
        let pid = e.cfg.pads[idx].id;
        let caption = |ui: &mut egui::Ui, t: &str| {
            ui.add_space(6.0);
            ui.label(RichText::new(t).small().color(MUTED));
        };

        caption(ui, "Nome");
        if ui.add(egui::TextEdit::singleline(&mut e.cfg.pads[idx].name).char_limit(40).desired_width(f32::INFINITY)).changed() {
            e.dirty = true;
        }

        caption(ui, "Cor");
        ui.horizontal_wrapped(|ui| {
            for c in COLORS {
                let (r, resp) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
                ui.painter().rect_filled(r, 5.0, rgb(c));
                if e.cfg.pads[idx].color == c {
                    ui.painter().circle_filled(r.center(), 4.0, Color32::WHITE);
                }
                if resp.clicked() {
                    e.cfg.pads[idx].color = c;
                    e.dirty = true;
                }
            }
        });

        caption(ui, "Som");
        let sound_txt = if e.cfg.pads[idx].sound.is_some() { e.cfg.pads[idx].sound_name.clone() } else { "Nenhum som".into() };
        ui.label(RichText::new(sound_txt).color(TEXT));
        ui.horizontal_wrapped(|ui| {
            if ui.button("Escolher arquivo…").clicked() {
                if let Some(p) = rfd::FileDialog::new().add_filter("Áudio", AUDIO_EXT).pick_file() {
                    if let Err(err) = assign_sound(e, idx, &p) {
                        e.toast(err);
                    }
                }
            }
            let has = e.cfg.pads[idx].sound.is_some();
            if ui.add_enabled(has, egui::Button::new("Testar")).clicked() {
                e.trigger(idx, 127);
            }
            if ui.add_enabled(has, egui::Button::new("Remover")).clicked() {
                e.stop_pad(pid);
                let old = e.cfg.pads[idx].sound.take();
                e.cfg.pads[idx].sound_name.clear();
                gc_sound(e, old);
                e.dirty = true;
            }
        });
        ui.label(RichText::new("MP3, WAV, OGG, FLAC, M4A… ou arraste o arquivo para a janela.").small().color(MUTED));

        caption(ui, "Volume do pad");
        let mut vol = e.cfg.pads[idx].volume;
        if ui
            .add(egui::Slider::new(&mut vol, 0.0..=2.0).custom_formatter(|n, _| format!("{:.0}%", n * 100.0)))
            .changed()
        {
            e.cfg.pads[idx].volume = vol;
            e.dirty = true;
        }

        caption(ui, "Modo");
        let mut mode = e.cfg.pads[idx].mode;
        egui::ComboBox::from_id_salt("modo").selected_text(mode.label()).width(200.0).show_ui(ui, |ui| {
            for m in Mode::ALL {
                ui.selectable_value(&mut mode, m, m.label());
            }
        });
        if mode != e.cfg.pads[idx].mode {
            e.cfg.pads[idx].mode = mode;
            if mode == Mode::Toggle {
                e.cfg.pads[idx].looped = true;
            }
            e.stop_pad(pid);
            e.dirty = true;
        }
        ui.label(RichText::new(mode.hint()).small().color(MUTED));
        ui.add_space(4.0);
        if ui.checkbox(&mut e.cfg.pads[idx].looped, "Repetir em loop").changed() {
            e.dirty = true;
        }
        if ui.checkbox(&mut e.cfg.pads[idx].velocity, "Volume segue a força da batida").changed() {
            e.dirty = true;
        }

        caption(ui, "Nota MIDI");
        ui.horizontal(|ui| {
            let n = e.cfg.pads[idx].note.map(note_label).unwrap_or_else(|| "—".into());
            ui.label(RichText::new(n).strong());
            let learning = e.learn == Some(Learn::Note(pid));
            if ui.add(egui::Button::new(if learning { "Bata no pad…" } else { "Aprender" }).selected(learning)).clicked() {
                e.learn = if learning { None } else { Some(Learn::Note(pid)) };
            }
            if ui.button("Limpar").clicked() {
                e.cfg.pads[idx].note = None;
                e.dirty = true;
            }
        });

        caption(ui, "Tecla de atalho");
        ui.horizontal(|ui| {
            let k = e.cfg.pads[idx].key.clone().unwrap_or_else(|| "—".into());
            ui.label(RichText::new(k).strong());
            let learning = self.learn_key == Some(pid);
            if ui.add(egui::Button::new(if learning { "Aperte uma tecla…" } else { "Gravar tecla" }).selected(learning)).clicked() {
                self.learn_key = if learning { None } else { Some(pid) };
            }
            if ui.button("Limpar").clicked() {
                e.cfg.pads[idx].key = None;
                e.dirty = true;
            }
        });

        ui.add_space(18.0);
        ui.horizontal(|ui| {
            if ui.button("Duplicar").clicked() {
                let id = e.cfg.next_id;
                e.cfg.next_id += 1;
                let mut copy = e.cfg.pads[idx].clone();
                copy.id = id;
                copy.name = format!("{} (cópia)", copy.name).chars().take(40).collect();
                copy.note = None;
                copy.key = None;
                e.cfg.pads.insert(idx + 1, copy);
                self.selected = Some(id);
                e.dirty = true;
            }
            let confirming = self.confirm_delete == Some(pid);
            let txt = RichText::new(if confirming { "Confirmar exclusão" } else { "Excluir pad" }).color(Color32::from_rgb(255, 110, 130));
            if ui.button(txt).clicked() {
                if confirming {
                    e.stop_pad(pid);
                    let pad = e.cfg.pads.remove(idx);
                    gc_sound(e, pad.sound);
                    self.selected = None;
                    self.confirm_delete = None;
                    e.dirty = true;
                } else {
                    self.confirm_delete = Some(pid);
                }
            }
        });
    }

    fn grid(&mut self, ui: &mut egui::Ui, e: &mut Engine) {
        let cols = 4usize;
        let gap = 10.0;
        let full = ui.available_width();
        let avail = full.min(900.0);
        let w = (avail - gap * (cols as f32 - 1.0)) / cols as f32;
        let h = w * 0.75;
        let n = e.cfg.pads.len() + usize::from(self.edit);
        let rows = n.div_ceil(cols);
        let origin = ui.cursor().min + Vec2::new((full - avail) / 2.0, 0.0);
        ui.allocate_exact_size(Vec2::new(full, rows as f32 * (h + gap)), Sense::hover());

        for i in 0..n {
            let (r, c) = (i / cols, i % cols);
            let rect = Rect::from_min_size(origin + Vec2::new(c as f32 * (w + gap), r as f32 * (h + gap)), Vec2::new(w, h));

            if i == e.cfg.pads.len() {
                let resp = ui.interact(rect, ui.id().with("add_pad"), Sense::click());
                let fill = if resp.hovered() { PANEL2 } else { PANEL };
                ui.painter().rect_filled(rect, 12.0, LINE);
                ui.painter().rect_filled(rect.shrink(1.0), 11.0, fill);
                ui.painter().text(rect.center(), Align2::CENTER_CENTER, "+ Adicionar pad", FontId::proportional(14.0), MUTED);
                if resp.clicked() {
                    let id = e.add_pad();
                    self.selected = Some(id);
                }
                continue;
            }

            let pid = e.cfg.pads[i].id;
            let resp = ui.interact(rect, ui.id().with(("pad", pid)), Sense::click_and_drag());
            if self.edit {
                if resp.clicked() {
                    self.selected = Some(pid);
                    self.confirm_delete = None;
                }
            } else if resp.is_pointer_button_down_on() && self.mouse_held != Some(pid) {
                if let Some(prev) = self.mouse_held.and_then(|id| e.pad_idx(id)) {
                    e.release(prev);
                }
                self.mouse_held = Some(pid);
                e.trigger(i, 110);
            }

            let pad = &e.cfg.pads[i];
            let col = rgb(pad.color);
            let progress = e.progress(pid);
            let hit = e.hits.get(&pid).is_some_and(|t| t.elapsed() < Duration::from_millis(110));
            let mut bg = if progress.is_some() { mix(PANEL, col, 0.28) } else { PANEL };
            if hit {
                bg = mix(bg, col, 0.25);
            }
            let selected = self.edit && self.selected == Some(pid);
            let border = if selected { ACCENT } else { mix(LINE, col, 0.35) };
            let rr = if hit { rect.shrink(2.0) } else { rect };
            let p = ui.painter();
            if selected {
                p.rect_filled(rr.expand(3.0), 14.0, ACCENT);
                p.rect_filled(rr.expand(1.0), 12.0, BG);
            }
            p.rect_filled(rr, 12.0, border);
            p.rect_filled(rr.shrink(1.0), 11.0, bg);
            p.rect_filled(
                Rect::from_min_max(Pos2::new(rr.min.x + 1.0, rr.min.y + 12.0), Pos2::new(rr.min.x + 5.0, rr.max.y - 12.0)),
                2.0,
                col,
            );

            let inner = rr.shrink2(Vec2::new(14.0, 10.0));
            let tp = ui.painter_at(inner);
            let name_col = if pad.sound.is_some() { TEXT } else { MUTED };
            let mut job = egui::text::LayoutJob::simple(pad.name.clone(), FontId::proportional(15.0), name_col, inner.width());
            job.wrap.max_rows = 2;
            let name_g = ui.fonts(|f| f.layout_job(job));
            let name_h = name_g.size().y;
            tp.galley(inner.min, name_g, name_col);

            let sub = match &pad.sound {
                Some(_) => pad.sound_name.clone(),
                None if self.edit => "arraste um áudio aqui".into(),
                None => "vazio".into(),
            };
            let mut job = egui::text::LayoutJob::simple(sub, FontId::proportional(11.5), MUTED, inner.width());
            job.wrap.max_rows = 1;
            let sub_g = ui.fonts(|f| f.layout_job(job));
            tp.galley(Pos2::new(inner.min.x, inner.min.y + name_h + 2.0), sub_g, MUTED);

            let left = format!("{}{}", pad.mode.short(), if pad.looped { " · loop" } else { "" });
            let right = [pad.note.map(note_label), pad.key.clone().map(|k| format!("tecla {k}"))]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" · ");
            tp.text(Pos2::new(inner.min.x, inner.max.y), Align2::LEFT_BOTTOM, left, FontId::proportional(11.0), MUTED);
            tp.text(
                Pos2::new(inner.max.x, inner.max.y),
                Align2::RIGHT_BOTTOM,
                if right.is_empty() { "—".to_string() } else { right },
                FontId::proportional(11.0),
                MUTED,
            );

            if let Some(pr) = progress {
                ui.painter().rect_filled(
                    Rect::from_min_size(Pos2::new(rr.min.x + 1.0, rr.max.y - 4.0), Vec2::new((rr.width() - 2.0) * pr, 3.0)),
                    1.5,
                    col,
                );
            }
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.first_frame {
            self.first_frame = false;
            if self.start_minimized {
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
            }
        }

        let engine = self.engine.clone();
        let mut e = lock(&engine);
        e.cleanup();

        // Soltar o pad clicado com o mouse (modo "Enquanto segurar").
        if let Some(held) = self.mouse_held {
            if !ctx.input(|i| i.pointer.any_down()) {
                if let Some(idx) = e.pad_idx(held) {
                    e.release(idx);
                }
                self.mouse_held = None;
            }
        }

        self.handle_keys(ctx, &mut e);
        self.handle_drops(ctx, &mut e);
        self.top_bar(ctx, &mut e);

        if self.show_audio {
            let mut open = true;
            let mut rebuild = false;
            egui::Window::new("Áudio / Discord")
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .default_width(420.0)
                .anchor(Align2::RIGHT_TOP, Vec2::new(-16.0, 56.0))
                .show(ctx, |ui| {
                    egui::ScrollArea::vertical().max_height(ctx.screen_rect().height() - 140.0).show(ui, |ui| {
                        rebuild = self.audio_settings(ui, &mut e);
                    });
                });
            if !open {
                self.show_audio = false;
                if e.learn == Some(Learn::MicMute) {
                    e.learn = None;
                }
            }
            if rebuild {
                self.apply_audio(&mut e);
            }
            if e.cfg.mic_enabled {
                ctx.request_repaint_after(Duration::from_millis(33));
            }
        }

        if self.edit {
            egui::SidePanel::right("editor")
                .resizable(false)
                .exact_width(310.0)
                .frame(egui::Frame::side_top_panel(&ctx.style()).fill(PANEL))
                .show(ctx, |ui| {
                    egui::ScrollArea::vertical().show(ui, |ui| self.editor(ui, &mut e));
                });
        }

        egui::CentralPanel::default().show(ctx, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                ui.add_space(6.0);
                self.grid(ui, &mut e);
            });
        });

        let toast = e.toast.clone();
        if let Some((msg, t)) = toast {
            if t.elapsed() < Duration::from_millis(2800) {
                egui::Area::new(egui::Id::new("toast"))
                    .anchor(Align2::CENTER_BOTTOM, Vec2::new(0.0, -44.0))
                    .show(ctx, |ui| {
                        egui::Frame::popup(ui.style()).show(ui, |ui| {
                            ui.label(RichText::new(msg).color(TEXT));
                        });
                    });
                ctx.request_repaint_after(Duration::from_millis(100));
            } else {
                e.toast = None;
            }
        }

        // Salva a configuração pouco depois de cada mudança.
        if e.dirty {
            let since = *self.dirty_since.get_or_insert_with(Instant::now);
            if since.elapsed() > Duration::from_millis(400) {
                save_config(&e.cfg);
                e.dirty = false;
                self.dirty_since = None;
            } else {
                ctx.request_repaint_after(Duration::from_millis(450));
            }
        }

        let animating = !e.voices.is_empty() || e.hits.values().any(|t| t.elapsed() < Duration::from_millis(150));
        e.hits.retain(|_, t| t.elapsed() < Duration::from_secs(1));
        if animating {
            ctx.request_repaint_after(Duration::from_millis(16));
        }
    }
}

impl Drop for App {
    fn drop(&mut self) {
        save_config(&lock(&self.engine).cfg);
    }
}

// ---------------------------------------------------------------- início

/// Garante uma única cópia aberta (duas brigariam pelo controlador MIDI).
fn single_instance() -> Option<TcpListener> {
    match TcpListener::bind(("127.0.0.1", SINGLE_INSTANCE_PORT)) {
        Ok(l) => Some(l),
        Err(_) => {
            if let Ok(mut s) = TcpStream::connect(("127.0.0.1", SINGLE_INSTANCE_PORT)) {
                let _ = s.write_all(b"show");
            }
            None
        }
    }
}

fn main() -> eframe::Result {
    let start_minimized = std::env::args().any(|a| a == "--minimizado");
    let Some(listener) = single_instance() else { return Ok(()) };

    let icon = egui::IconData { rgba: include_bytes!("../assets/icon64.rgba").to_vec(), width: 64, height: 64 };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(APP_NAME)
            .with_inner_size([1120.0, 800.0])
            .with_min_inner_size([680.0, 500.0])
            .with_icon(icon),
        ..Default::default()
    };
    eframe::run_native(APP_NAME, options, Box::new(move |cc| Ok(Box::new(App::new(cc, start_minimized, listener)))))
}
