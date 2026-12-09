//! Entrada MIDI numa thread própria: funciona com a janela minimizada e reconecta sozinha.

use crate::config::APP_NAME;
use crate::engine::Engine;
use crate::lock;
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub(crate) fn spawn_midi(engine: Arc<Mutex<Engine>>, status: Arc<Mutex<Vec<String>>>) {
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
                    let Some(port) =
                        ports.iter().find(|p| mi.port_name(p).ok().as_deref() == Some(name.as_str())).cloned()
                    else {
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
