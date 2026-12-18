//! Contador de FPS dentro del juego (sale en el stream).
//! Linux con MangoHud: el Modo Switch abre Steam con MANGOHUD=1 y un archivo que MangoHud
//! vigila, así cambia en vivo. Windows, o sin MangoHud: el monitor de rendimiento de Steam.

use crate::ajustes::{Ajustes, Fps};
use crate::{plataforma, steam};
use std::sync::atomic::{AtomicI8, Ordering};

const POSICIONES: [(&str, i32); 5] = [("top-left", 1), ("top-center", 5), ("top-right", 2), ("bottom-left", 4), ("bottom-right", 3)];

fn texto_mangohud(f: &Fps, on: bool) -> String {
    let si = |b: bool, s: &str, n: &str| if b { s.to_string() } else { n.to_string() };
    let mut l = vec![
        si(f.fps, "fps", "fps=0"),
        si(f.frametime, "frametime=1", "frametime=0"),
        si(f.gpu, "gpu_stats", "gpu_stats=0"),
        si(f.cpu, "cpu_stats", "cpu_stats=0"),
    ];
    if f.temp {
        l.extend(["gpu_temp".into(), "cpu_temp".into()]);
    }
    if f.ram {
        l.extend(["ram".into(), "vram".into()]);
    }
    let pos = if POSICIONES.iter().any(|p| p.0 == f.posicion) { f.posicion.as_str() } else { "top-left" };
    l.extend(["horizontal".into(), "hud_compact".into(), format!("position={pos}")]);
    l.extend([format!("font_size={}", f.tamano.clamp(12, 48)), "background_alpha=0.35".into()]);
    if !on {
        l.push("no_display".into());
    }
    l.join("\n") + "\n"
}

/// Esquina y nivel de detalle del monitor de Steam para estos ajustes.
fn nivel_steam(f: &Fps) -> (i32, i32) {
    let esquina = POSICIONES.iter().find(|p| p.0 == f.posicion).map_or(1, |p| p.1);
    let nivel = if f.ram || f.temp {
        4
    } else if f.gpu || f.cpu {
        3
    } else if f.frametime {
        2
    } else {
        1
    };
    (esquina, nivel)
}

/// CMsgClientSettings con un solo campo entero, en base64 (lo que espera SetSetting).
fn ajuste_steam(campo: u64, valor: i32) -> String {
    let mut b = Vec::new();
    let mut varint = |mut n: u64| loop {
        let c = (n & 0x7f) as u8;
        n >>= 7;
        b.push(if n > 0 { c | 0x80 } else { c });
        if n == 0 {
            break;
        }
    };
    varint(campo << 3);
    varint(valor as u64);
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut o = String::new();
    for t in b.chunks(3) {
        let n = (t[0] as u32) << 16 | (*t.get(1).unwrap_or(&0) as u32) << 8 | *t.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            o.push(if i <= t.len() { T[(n >> (18 - 6 * i)) as usize & 63] as char } else { '=' });
        }
    }
    o
}

// Último valor conocido del monitor de Steam (-1: todavía no se sabe).
static EN_STEAM: AtomicI8 = AtomicI8::new(-1);

pub fn encendido() -> bool {
    if plataforma::hay_mangohud() {
        return std::fs::read_to_string(plataforma::archivo_mangohud()).is_ok_and(|t| !t.contains("no_display"));
    }
    if EN_STEAM.load(Ordering::Relaxed) < 0
        && let Ok(v) = steam::js("[settingsStore.GetClientSetting('overlay_fps_counter_corner')].flat()[0]")
    {
        EN_STEAM.store((v.as_i64().unwrap_or(0) > 0) as i8, Ordering::Relaxed);
    }
    EN_STEAM.load(Ordering::Relaxed) == 1
}

pub fn poner(on: bool) -> Result<(), String> {
    let f = Ajustes::cargar().fps;
    if plataforma::hay_mangohud() {
        let ruta = plataforma::archivo_mangohud();
        if let Some(d) = ruta.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        return std::fs::write(ruta, texto_mangohud(&f, on)).map_err(|e| e.to_string());
    }
    let (esquina, nivel) = nivel_steam(&f);
    if on {
        steam::js(&format!("SteamClient.Settings.SetSetting('{}')", ajuste_steam(4025, nivel)))?;
    }
    steam::js(&format!("SteamClient.Settings.SetSetting('{}')", ajuste_steam(4000, if on { esquina } else { 0 })))?;
    EN_STEAM.store(on as i8, Ordering::Relaxed);
    Ok(())
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn protobuf_base64() {
        // Comprobado con python: base64(varint(4000<<3) + varint(1)), etc.
        assert_eq!(ajuste_steam(4000, 1), "gPoBAQ==");
        assert_eq!(ajuste_steam(4025, 3), "yPsBAw==");
    }

    #[test]
    fn mangohud_apagado() {
        let t = texto_mangohud(&Fps::default(), false);
        assert!(t.starts_with("fps\nframetime=0\ngpu_stats\ncpu_stats\n"));
        assert!(t.ends_with("no_display\n"));
    }
}
