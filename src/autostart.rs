//! Iniciar junto com o Windows (chave Run do usuário no registro).

#[cfg(windows)]
mod imp {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;

    const RUN: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
    const NAME: &str = "Midi2Soundboard";

    pub fn is_enabled() -> bool {
        RegKey::predef(HKEY_CURRENT_USER).open_subkey(RUN).and_then(|k| k.get_value::<String, _>(NAME)).is_ok()
    }

    /// Liga ou desliga. Ao ligar, grava o caminho atual do .exe (abre minimizado).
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
mod imp {
    pub fn is_enabled() -> bool {
        false
    }

    pub fn set(_on: bool) -> std::io::Result<()> {
        Ok(())
    }
}

pub(crate) use imp::{is_enabled, set};
