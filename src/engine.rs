//! Motor do soundboard: estado compartilhado entre a interface e a thread MIDI.

use crate::audio::{decode, Decoded, PlaySource};
use crate::config::{note_label, sounds_dir, Config, Mode, Pad, AUDIO_EXT, COLORS};
use eframe::egui;
use rodio::{OutputStreamHandle, Sink};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Learn {
    Note(u64),
    Stop,
    MicMute,
}

pub(crate) struct Voice {
    /// Um sink por saída; o `bool` marca o monitor.
    pub(crate) sinks: Vec<(Sink, bool)>,
    pub(crate) base: f32,
    pub(crate) duration: f32,
    pub(crate) looped: bool,
    pub(crate) started: Instant,
}

impl Voice {
    pub(crate) fn done(&self) -> bool {
        self.sinks.iter().all(|(s, _)| s.empty())
    }
    pub(crate) fn stop(&self) {
        for (s, _) in &self.sinks {
            s.stop();
        }
    }
}

pub(crate) struct Engine {
    pub(crate) cfg: Config,
    pub(crate) sounds: HashMap<String, Arc<Decoded>>,
    pub(crate) voices: HashMap<u64, Vec<Voice>>,
    pub(crate) handle: Option<OutputStreamHandle>,
    pub(crate) monitor: Option<OutputStreamHandle>,
    pub(crate) mic_sink: Option<Sink>,
    pub(crate) learn: Option<Learn>,
    pub(crate) last_note: Option<(u8, u8, u8)>,
    pub(crate) hits: HashMap<u64, Instant>,
    pub(crate) dirty: bool,
    pub(crate) repaint: Option<egui::Context>,
    pub(crate) toast: Option<(String, Instant)>,
}

impl Engine {
    pub(crate) fn pad_idx(&self, id: u64) -> Option<usize> {
        self.cfg.pads.iter().position(|p| p.id == id)
    }

    pub(crate) fn toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), Instant::now()));
    }

    pub(crate) fn add_pad(&mut self) -> u64 {
        let id = self.cfg.next_id;
        self.cfg.next_id += 1;
        let color = COLORS[self.cfg.pads.len() % COLORS.len()];
        self.cfg.pads.push(Pad { id, color, ..Pad::default() });
        self.dirty = true;
        id
    }

    pub(crate) fn trigger(&mut self, idx: usize, vel: u8) {
        let pad = self.cfg.pads[idx].clone();
        self.hits.insert(pad.id, Instant::now());
        let Some(snd) = pad.sound.as_ref().and_then(|s| self.sounds.get(s)).cloned() else { return };
        let targets: Vec<(OutputStreamHandle, bool)> =
            [self.handle.clone().map(|h| (h, false)), self.monitor.clone().map(|h| (h, true))]
                .into_iter()
                .flatten()
                .collect();
        if targets.is_empty() {
            return;
        }
        let base = pad.volume * if pad.velocity { 0.25 + 0.75 * vel as f32 / 127.0 } else { 1.0 };
        let (vol_main, vol_mon) =
            (base * self.cfg.master * self.cfg.out_volume, base * self.cfg.master * self.cfg.monitor_volume);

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

    pub(crate) fn release(&mut self, idx: usize) {
        if self.cfg.pads[idx].mode == Mode::Hold {
            let id = self.cfg.pads[idx].id;
            self.stop_pad(id);
        }
    }

    pub(crate) fn stop_pad(&mut self, id: u64) {
        if let Some(list) = self.voices.remove(&id) {
            for v in list {
                v.stop();
            }
        }
    }

    pub(crate) fn stop_all(&mut self) {
        for (_, list) in self.voices.drain() {
            for v in list {
                v.stop();
            }
        }
    }

    /// Reaplica volume geral, das saídas e do microfone aos sons que estão tocando.
    pub(crate) fn apply_volumes(&self) {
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

    pub(crate) fn toggle_mic_mute(&mut self) {
        self.cfg.mic_muted = !self.cfg.mic_muted;
        self.apply_volumes();
        self.dirty = true;
    }

    /// Libera uma nota de qualquer outro uso antes de ligá-la a algo novo.
    pub(crate) fn free_note(&mut self, note: u8) {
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
    pub(crate) fn progress(&self, id: u64) -> Option<f32> {
        let v = self.voices.get(&id)?.iter().rev().find(|v| !v.done())?;
        let e = v.started.elapsed().as_secs_f32();
        Some(if v.looped { (e % v.duration) / v.duration } else { (e / v.duration).min(1.0) })
    }

    pub(crate) fn cleanup(&mut self) {
        for list in self.voices.values_mut() {
            list.retain(|v| !v.done());
        }
        self.voices.retain(|_, l| !l.is_empty());
    }

    pub(crate) fn midi(&mut self, msg: &[u8]) {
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

pub(crate) fn gc_sound(e: &mut Engine, old: Option<String>) {
    let Some(old) = old else { return };
    if e.cfg.pads.iter().any(|p| p.sound.as_deref() == Some(old.as_str())) {
        return;
    }
    e.sounds.remove(&old);
    let _ = std::fs::remove_file(sounds_dir().join(&old));
}

pub(crate) fn sanitize(name: &str) -> String {
    name.chars().map(|c| if c.is_alphanumeric() || ".-_ ".contains(c) { c } else { '_' }).collect()
}

pub(crate) fn is_default_name(n: &str) -> bool {
    n == "Novo pad" || n.strip_prefix("Pad ").is_some_and(|r| !r.is_empty() && r.chars().all(|c| c.is_ascii_digit()))
}

pub(crate) fn assign_sound(e: &mut Engine, idx: usize, path: &Path) -> Result<(), String> {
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
