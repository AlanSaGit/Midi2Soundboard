//! Configuração salva em disco: pads, saídas de áudio, microfone e preferências.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub(crate) const APP_NAME: &str = "Midi2Soundboard";

pub(crate) const AUDIO_EXT: &[&str] = &["mp3", "wav", "ogg", "oga", "flac", "m4a", "aac", "mp4", "aif", "aiff", "caf"];

pub(crate) const COLORS: [[u8; 3]; 12] = [
    [255, 90, 54],
    [255, 176, 46],
    [255, 209, 102],
    [168, 224, 108],
    [61, 220, 132],
    [46, 196, 182],
    [90, 169, 255],
    [123, 140, 255],
    [199, 146, 234],
    [255, 123, 172],
    [255, 77, 109],
    [154, 163, 181],
];

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum Mode {
    #[default]
    OneShot,
    Overlap,
    Toggle,
    Hold,
}

impl Mode {
    pub(crate) const ALL: [Mode; 4] = [Mode::OneShot, Mode::Overlap, Mode::Toggle, Mode::Hold];
    pub(crate) fn label(self) -> &'static str {
        match self {
            Mode::OneShot => "Tocar do início",
            Mode::Overlap => "Sobrepor",
            Mode::Toggle => "Liga / desliga",
            Mode::Hold => "Enquanto segurar",
        }
    }
    pub(crate) fn short(self) -> &'static str {
        match self {
            Mode::OneShot => "início",
            Mode::Overlap => "sobrepor",
            Mode::Toggle => "liga/desl.",
            Mode::Hold => "segurar",
        }
    }
    pub(crate) fn hint(self) -> &'static str {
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
pub(crate) struct Pad {
    pub(crate) id: u64,
    pub(crate) name: String,
    pub(crate) color: [u8; 3],
    pub(crate) note: Option<u8>,
    pub(crate) key: Option<String>,
    pub(crate) mode: Mode,
    pub(crate) looped: bool,
    pub(crate) volume: f32,
    pub(crate) velocity: bool,
    pub(crate) sound: Option<String>,
    pub(crate) sound_name: String,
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
pub(crate) struct Config {
    pub(crate) pads: Vec<Pad>,
    pub(crate) master: f32,
    /// Saída principal (para o Discord: o cabo virtual).
    pub(crate) output_device: Option<String>,
    pub(crate) out_volume: f32,
    /// Monitor: uma segunda saída para você ouvir os sons no fone.
    pub(crate) monitor_enabled: bool,
    pub(crate) monitor_device: Option<String>,
    pub(crate) monitor_volume: f32,
    /// Microfone misturado com os sons na saída principal.
    pub(crate) mic_enabled: bool,
    pub(crate) mic_device: Option<String>,
    pub(crate) mic_volume: f32,
    pub(crate) mic_muted: bool,
    pub(crate) mic_mute_note: Option<u8>,
    pub(crate) stop_note: Option<u8>,
    pub(crate) autostart: bool,
    pub(crate) next_id: u64,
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

pub(crate) fn data_dir() -> PathBuf {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_default())
        .join(APP_NAME)
}

pub(crate) fn sounds_dir() -> PathBuf {
    data_dir().join("sons")
}

pub(crate) fn config_path() -> PathBuf {
    data_dir().join("config.json")
}

pub(crate) fn load_config() -> Config {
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

pub(crate) fn save_config(c: &Config) {
    let _ = std::fs::create_dir_all(data_dir());
    if let Ok(s) = serde_json::to_string_pretty(c) {
        let tmp = config_path().with_extension("tmp");
        if std::fs::write(&tmp, s).is_ok() {
            let _ = std::fs::rename(&tmp, config_path());
        }
    }
}

pub(crate) fn note_label(n: u8) -> String {
    const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    format!("{}{} ({})", NAMES[(n % 12) as usize], n as i32 / 12 - 2, n)
}
