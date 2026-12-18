//! Registro del ayudante: a la salida estándar (journal) y a un archivo que se ve en la ventana.

use std::io::Write;
use std::sync::Mutex;

static ARCHIVO: Mutex<()> = Mutex::new(());
const TOPE: u64 = 1_000_000;

pub fn ruta() -> std::path::PathBuf {
    crate::plataforma::dir_estado().join("ayudante.log")
}

pub fn decir(texto: &str) {
    let linea = format!("{} {texto}", crate::plataforma::hora());
    let _ = writeln!(std::io::stdout(), "{linea}");
    let _g = ARCHIVO.lock().unwrap_or_else(|e| e.into_inner());
    let ruta = ruta();
    if let Some(d) = ruta.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    if ruta.metadata().is_ok_and(|m| m.len() > TOPE) {
        let _ = std::fs::rename(&ruta, ruta.with_extension("log.1"));
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(ruta) {
        let _ = writeln!(f, "{linea}");
    }
}

#[macro_export]
macro_rules! decir {
    ($($t:tt)*) => { $crate::registro::decir(&format!($($t)*)) };
}
