//! Midi2Soundboard — soundboard nativo para controladores MIDI.
//!
//! Interface: egui/eframe · MIDI: midir · Áudio: rodio/cpal (WASAPI)
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod audio;
mod autostart;
mod config;
mod engine;
mod midi;

use eframe::egui;
use std::io::Write as _;
use std::net::{TcpListener, TcpStream};
use std::sync::{Mutex, MutexGuard};

const SINGLE_INSTANCE_PORT: u16 = 47863;

pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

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
            .with_title(config::APP_NAME)
            .with_inner_size([1120.0, 800.0])
            .with_min_inner_size([680.0, 500.0])
            .with_icon(icon),
        ..Default::default()
    };
    eframe::run_native(
        config::APP_NAME,
        options,
        Box::new(move |cc| Ok(Box::new(app::App::new(cc, start_minimized, listener)))),
    )
}
