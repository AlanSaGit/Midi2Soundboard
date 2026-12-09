//! Interface gráfica (egui).

use crate::audio::{decode, input_devices, is_virtual_cable, open_mic, open_output, output_devices};
use crate::config::{load_config, note_label, save_config, sounds_dir, Config, Mode, AUDIO_EXT, COLORS};
use crate::engine::{assign_sound, gc_sound, Engine, Learn};
use crate::{autostart, lock, midi};
use eframe::egui::{self, Align2, Color32, FontId, Key, Pos2, Rect, RichText, Sense, Vec2};
use rodio::OutputStream;
use std::collections::{HashMap, HashSet};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub(crate) const BG: Color32 = Color32::from_rgb(14, 16, 20);

pub(crate) const PANEL: Color32 = Color32::from_rgb(23, 26, 33);

pub(crate) const PANEL2: Color32 = Color32::from_rgb(31, 35, 44);

pub(crate) const LINE: Color32 = Color32::from_rgb(42, 47, 58);

pub(crate) const TEXT: Color32 = Color32::from_rgb(232, 234, 240);

pub(crate) const MUTED: Color32 = Color32::from_rgb(139, 147, 165);

pub(crate) const ACCENT: Color32 = Color32::from_rgb(255, 90, 54);

pub(crate) const OK: Color32 = Color32::from_rgb(61, 220, 132);

pub(crate) fn rgb(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

pub(crate) fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgb(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()))
}

pub(crate) fn device_combo(
    ui: &mut egui::Ui,
    id: &str,
    current: &mut Option<String>,
    list: &[String],
    default_label: &str,
) -> bool {
    let mut changed = false;
    let text = current.clone().unwrap_or_else(|| default_label.to_string());
    egui::ComboBox::from_id_salt(id).selected_text(text.chars().take(44).collect::<String>()).width(360.0).show_ui(
        ui,
        |ui| {
            if ui.selectable_label(current.is_none(), default_label).clicked() && current.is_some() {
                *current = None;
                changed = true;
            }
            for d in list {
                if ui.selectable_label(current.as_deref() == Some(d.as_str()), d).clicked()
                    && current.as_deref() != Some(d.as_str())
                {
                    *current = Some(d.clone());
                    changed = true;
                }
            }
        },
    );
    changed
}

pub(crate) fn open_url(url: &str) {
    #[cfg(windows)]
    let _ = std::process::Command::new("explorer").arg(url).spawn();
    #[cfg(not(windows))]
    let _ = std::process::Command::new("xdg-open").arg(url).spawn();
}

pub(crate) struct App {
    pub(crate) engine: Arc<Mutex<Engine>>,
    pub(crate) midi_status: Arc<Mutex<Vec<String>>>,
    pub(crate) main_stream: Option<OutputStream>,
    pub(crate) monitor_stream: Option<OutputStream>,
    pub(crate) mic_stream: Option<rodio::cpal::Stream>,
    pub(crate) mic_level: Arc<AtomicU32>,
    pub(crate) mic_peak: f32,
    pub(crate) devices: Vec<String>,
    pub(crate) inputs: Vec<String>,
    pub(crate) show_audio: bool,
    pub(crate) edit: bool,
    pub(crate) selected: Option<u64>,
    pub(crate) learn_key: Option<u64>,
    pub(crate) confirm_delete: Option<u64>,
    pub(crate) mouse_held: Option<u64>,
    pub(crate) start_minimized: bool,
    pub(crate) first_frame: bool,
    pub(crate) dirty_since: Option<Instant>,
    pub(crate) autostart_on: bool,
}

impl App {
    pub(crate) fn new(cc: &eframe::CreationContext<'_>, start_minimized: bool, listener: TcpListener) -> Self {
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
        midi::spawn_midi(engine.clone(), midi_status.clone());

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
    pub(crate) fn apply_audio(&mut self, e: &mut Engine) {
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

    pub(crate) fn handle_keys(&mut self, ctx: &egui::Context, e: &mut Engine) {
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
            let idxs: Vec<usize> =
                (0..e.cfg.pads.len()).filter(|&i| e.cfg.pads[i].key.as_deref() == Some(name)).collect();
            for i in idxs {
                if pressed {
                    e.trigger(i, 110);
                } else {
                    e.release(i);
                }
            }
        }
    }

    pub(crate) fn handle_drops(&mut self, ctx: &egui::Context, e: &mut Engine) {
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

    pub(crate) fn top_bar(&mut self, ctx: &egui::Context, e: &mut Engine) {
        egui::TopBottomPanel::top("top").frame(egui::Frame::side_top_panel(&ctx.style()).fill(PANEL)).show(ctx, |ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(crate::config::APP_NAME).size(17.0).strong().color(TEXT));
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
                        let (txt, col) = if e.cfg.mic_muted {
                            ("Mic: mudo", Color32::from_rgb(255, 110, 130))
                        } else {
                            ("Mic: ligado", OK)
                        };
                        if ui
                            .button(RichText::new(txt).color(col))
                            .on_hover_text("Clique para mutar/desmutar o microfone")
                            .clicked()
                        {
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
                        ui.label(
                            RichText::new("clique num pad para configurar ou arraste áudios para a janela")
                                .color(MUTED),
                        );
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

        egui::TopBottomPanel::bottom("status").frame(egui::Frame::side_top_panel(&ctx.style()).fill(PANEL)).show(
            ctx,
            |ui| {
                ui.horizontal(|ui| {
                    let last = match e.last_note {
                        Some((n, v, ch)) => format!("Última nota: {} · força {v} · canal {ch}", note_label(n)),
                        None => "Última nota: —".into(),
                    };
                    ui.label(RichText::new(last).monospace().small().color(MUTED));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new(concat!("Esc = parar tudo · v", env!("CARGO_PKG_VERSION")))
                                .small()
                                .color(MUTED),
                        );
                    });
                });
            },
        );
    }

    /// Conteúdo da janela "Áudio / Discord". Devolve `true` se for preciso reabrir os dispositivos.
    pub(crate) fn audio_settings(&mut self, ui: &mut egui::Ui, e: &mut Engine) -> bool {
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
        ui.label(
            RichText::new("Para onde vão os sons e o microfone. Para o Discord: CABLE Input.").small().color(MUTED),
        );
        rebuild |= device_combo(ui, "out_dev", &mut e.cfg.output_device, &self.devices, "Padrão do Windows");
        let mut v = e.cfg.out_volume;
        if ui
            .add(
                egui::Slider::new(&mut v, 0.0..=1.5)
                    .text("volume")
                    .custom_formatter(|n, _| format!("{:.0}%", n * 100.0)),
            )
            .changed()
        {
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
                ui.label(
                    RichText::new("O monitor está na mesma saída que a principal, então não toca duas vezes.")
                        .small()
                        .color(MUTED),
                );
            }
            let mut v = e.cfg.monitor_volume;
            if ui
                .add(
                    egui::Slider::new(&mut v, 0.0..=1.5)
                        .text("volume")
                        .custom_formatter(|n, _| format!("{:.0}%", n * 100.0)),
                )
                .changed()
            {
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
            if ui
                .add(
                    egui::Slider::new(&mut v, 0.0..=2.0)
                        .text("volume")
                        .custom_formatter(|n, _| format!("{:.0}%", n * 100.0)),
                )
                .changed()
            {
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
                if ui
                    .add(egui::Button::new(if learning { "Bata no pad…" } else { "Aprender" }).selected(learning))
                    .clicked()
                {
                    e.learn = if learning { None } else { Some(Learn::MicMute) };
                }
                if ui.button("Limpar").clicked() {
                    e.cfg.mic_mute_note = None;
                    e.dirty = true;
                }
            });
            ui.label(
                RichText::new(
                    "Com isso ligado, não use o \"Escutar este dispositivo\" do Windows (sua voz sairia dobrada).",
                )
                .small()
                .color(MUTED),
            );
        }
        ui.add_space(6.0);
        rebuild
    }

    pub(crate) fn editor(&mut self, ui: &mut egui::Ui, e: &mut Engine) {
        ui.add_space(8.0);
        ui.label(RichText::new("Configurar pad").size(16.0).strong());
        ui.add_space(6.0);
        let Some(idx) = self.selected.and_then(|id| e.pad_idx(id)) else {
            ui.label(
                RichText::new("Clique num pad para editar o nome, o som, a nota MIDI e o modo de tocar.").color(MUTED),
            );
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
        if ui
            .add(egui::TextEdit::singleline(&mut e.cfg.pads[idx].name).char_limit(40).desired_width(f32::INFINITY))
            .changed()
        {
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
        let sound_txt =
            if e.cfg.pads[idx].sound.is_some() { e.cfg.pads[idx].sound_name.clone() } else { "Nenhum som".into() };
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
            if ui
                .add(egui::Button::new(if learning { "Bata no pad…" } else { "Aprender" }).selected(learning))
                .clicked()
            {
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
            if ui
                .add(egui::Button::new(if learning { "Aperte uma tecla…" } else { "Gravar tecla" }).selected(learning))
                .clicked()
            {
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
            let txt = RichText::new(if confirming { "Confirmar exclusão" } else { "Excluir pad" })
                .color(Color32::from_rgb(255, 110, 130));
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

    pub(crate) fn grid(&mut self, ui: &mut egui::Ui, e: &mut Engine) {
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
            let rect =
                Rect::from_min_size(origin + Vec2::new(c as f32 * (w + gap), r as f32 * (h + gap)), Vec2::new(w, h));

            if i == e.cfg.pads.len() {
                let resp = ui.interact(rect, ui.id().with("add_pad"), Sense::click());
                let fill = if resp.hovered() { PANEL2 } else { PANEL };
                ui.painter().rect_filled(rect, 12.0, LINE);
                ui.painter().rect_filled(rect.shrink(1.0), 11.0, fill);
                ui.painter().text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    "+ Adicionar pad",
                    FontId::proportional(14.0),
                    MUTED,
                );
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
                Rect::from_min_max(
                    Pos2::new(rr.min.x + 1.0, rr.min.y + 12.0),
                    Pos2::new(rr.min.x + 5.0, rr.max.y - 12.0),
                ),
                2.0,
                col,
            );

            let inner = rr.shrink2(Vec2::new(14.0, 10.0));
            let tp = ui.painter_at(inner);
            let name_col = if pad.sound.is_some() { TEXT } else { MUTED };
            let mut job =
                egui::text::LayoutJob::simple(pad.name.clone(), FontId::proportional(15.0), name_col, inner.width());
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
                    Rect::from_min_size(
                        Pos2::new(rr.min.x + 1.0, rr.max.y - 4.0),
                        Vec2::new((rr.width() - 2.0) * pr, 3.0),
                    ),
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
                egui::Area::new(egui::Id::new("toast")).anchor(Align2::CENTER_BOTTOM, Vec2::new(0.0, -44.0)).show(
                    ctx,
                    |ui| {
                        egui::Frame::popup(ui.style()).show(ui, |ui| {
                            ui.label(RichText::new(msg).color(TEXT));
                        });
                    },
                );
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
