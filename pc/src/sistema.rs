//! Lo que la ventana muestra de la PC, y los pedidos al ayudante.

use crate::ayudante::PUERTO;
use crate::plataforma::{self, Red};
use crate::steam;
use std::io::{Read, Seek, SeekFrom, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// HTTP mínimo contra el ayudante local.
pub fn ayudante(metodo: &str, ruta: &str) -> Result<String, String> {
    let mut s = TcpStream::connect_timeout(&SocketAddr::from(([127, 0, 0, 1], PUERTO)), Duration::from_millis(400))
        .map_err(|_| "El ayudante no responde".to_string())?;
    let _ = s.set_read_timeout(Some(Duration::from_secs(40)));
    write!(s, "{metodo} {ruta} HTTP/1.0\r\nHost: localhost\r\nContent-Length: 0\r\n\r\n").map_err(|e| e.to_string())?;
    let mut r = String::new();
    s.read_to_string(&mut r).map_err(|e| e.to_string())?;
    let (cabeza, cuerpo) = r.split_once("\r\n\r\n").unwrap_or((&r, ""));
    if cabeza.split_whitespace().nth(1) == Some("200") {
        Ok(cuerpo.to_string())
    } else if cuerpo.is_empty() {
        Err(cabeza.lines().next().unwrap_or("").to_string())
    } else {
        Err(cuerpo.to_string())
    }
}

#[derive(Clone, Default)]
pub struct Estado {
    pub listo: bool,
    pub hay_steam: bool,
    pub ayudante_instalado: bool,
    pub ayudante_responde: bool,
    pub ayudante_auto: bool,
    /// El ayudante que corre es de otra versión que esta ventana.
    pub ayudante_viejo: bool,
    pub modo_switch: bool,
    pub steam: bool,
    pub steam_cdp: bool,
    pub cdp_flag: bool,
    pub transmitiendo: bool,
    pub red: Red,
    /// None: no aplica o no se pudo leer.
    pub wowlan: Option<bool>,
    pub gamescope: bool,
    pub mangohud: bool,
    pub nvidia: bool,
    pub monitor_virtual: bool,
    pub fps_on: bool,
    pub cortafuegos_ok: Option<bool>,
}

pub fn leer_estado() -> Estado {
    let red = plataforma::red();
    let dir = plataforma::dir_steam();
    let mut e = Estado {
        hay_steam: dir.is_some(),
        ayudante_instalado: plataforma::ayudante_instalado(),
        ayudante_auto: plataforma::ayudante_auto(),
        steam: plataforma::steam_abierto(),
        steam_cdp: steam::puerto_abierto(steam::PUERTO_CDP),
        cdp_flag: dir.is_some_and(|d| d.join(steam::BANDERA_CDP).exists()),
        wowlan: plataforma::wowlan(&red),
        red,
        mangohud: plataforma::hay_mangohud(),
        nvidia: plataforma::hay_nvidia(),
        cortafuegos_ok: plataforma::cortafuegos(),
        #[cfg(not(windows))]
        gamescope: plataforma::hay_gamescope(),
        #[cfg(windows)]
        monitor_virtual: plataforma::hay_monitor_virtual(),
        ..Default::default()
    };
    if let Ok(s) = ayudante("GET", "/api/status") {
        let si = |k: &str| s.lines().any(|l| l == format!("{k}=1"));
        e.ayudante_responde = true;
        e.ayudante_viejo = !s.lines().any(|l| l == concat!("version=", env!("CARGO_PKG_VERSION")));
        (e.fps_on, e.modo_switch, e.transmitiendo) = (si("fps"), si("modo"), si("stream"));
    }
    e.listo = true;
    e
}

pub fn modo_switch_iniciar() -> Result<String, String> {
    ayudante("POST", "/api/modo-switch").map(|_| "Modo Switch encendiéndose: tarda menos de un minuto".into())
}

pub fn modo_normal() -> Result<String, String> {
    ayudante("POST", "/api/modo-normal")
}

pub fn suspender() -> Result<String, String> {
    plataforma::suspender().map(|_| "Suspendiendo".into())
}

/// Registros que se pueden mirar en la ventana.
pub fn registro(cual: usize) -> String {
    let de_steam = |f: &str| plataforma::dir_steam().unwrap_or_default().join("logs").join(f);
    let (ruta, filtro): (PathBuf, Option<&[&str]>) = match cual {
        0 => (crate::registro::ruta(), None),
        #[cfg(not(windows))]
        1 => (plataforma::registro_modo(), Some(&["==", "error", "Error", "fatal", "gamescope] [", "pipewire"])),
        #[cfg(windows)]
        1 => (de_steam("console_log.txt"), Some(&["Session state", "GameAction", "Error", "error"])),
        _ => (de_steam("streaming_log.txt"), Some(&[">>>", "Streaming started", "focus changed", "Stopped", "itrate"])),
    };
    ultimas_lineas(&ruta, 200, filtro)
}

fn ultimas_lineas(ruta: &Path, n: usize, filtro: Option<&[&str]>) -> String {
    let Ok(mut f) = std::fs::File::open(ruta) else { return format!("(no existe {})", ruta.display()) };
    let largo = f.metadata().map(|m| m.len()).unwrap_or(0);
    let _ = f.seek(SeekFrom::Start(largo.saturating_sub(512 * 1024)));
    let mut t = Vec::new();
    let _ = f.read_to_end(&mut t);
    let t = String::from_utf8_lossy(&t);
    let l: Vec<&str> = t.lines().filter(|l| filtro.is_none_or(|f| f.iter().any(|k| l.contains(k)))).collect();
    l[l.len().saturating_sub(n)..].iter().map(|l| quitar_colores(l)).collect::<Vec<_>>().join("\n")
}

fn quitar_colores(l: &str) -> String {
    let mut o = String::with_capacity(l.len());
    let mut it = l.chars();
    while let Some(c) = it.next() {
        if c == '\u{1b}' {
            for d in it.by_ref() {
                if d.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            o.push(c);
        }
    }
    o
}
