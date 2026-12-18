//! Portadas y fondos reducidos para la Switch: de la caché de Steam o de su CDN.

use crate::plataforma;
use image::{RgbImage, imageops};
use std::path::{Path, PathBuf};
use std::time::Duration;

fn medidas(tipo: &str) -> Option<(&'static str, u32, u32)> {
    match tipo {
        "cover" => Some(("library_600x900.jpg", 240, 360)),
        "hero" => Some(("library_hero.jpg", 640, 360)),
        _ => None,
    }
}

fn buscar(dir: &Path, nombre: &str, fondo: u8) -> Option<PathBuf> {
    let directo = dir.join(nombre);
    if directo.is_file() {
        return Some(directo);
    }
    if fondo == 0 {
        return None;
    }
    std::fs::read_dir(dir).ok()?.flatten().filter(|e| e.path().is_dir()).find_map(|e| buscar(&e.path(), nombre, fondo - 1))
}

fn original(appid: u32, nombre: &str) -> Option<Vec<u8>> {
    let local = plataforma::dir_steam()
        .and_then(|s| buscar(&s.join("appcache/librarycache").join(appid.to_string()), nombre, 3))
        .and_then(|p| std::fs::read(p).ok());
    if local.is_some() {
        return local;
    }
    let agente: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(8))).build().into();
    agente
        .get(format!("https://shared.steamstatic.com/store_item_assets/steam/apps/{appid}/{nombre}"))
        .call()
        .ok()?
        .body_mut()
        .read_to_vec()
        .ok()
}

/// Recorta al centro para llenar exactamente w x h.
fn encajar(img: &RgbImage, w: u32, h: u32) -> RgbImage {
    let e = (w as f64 / img.width() as f64).max(h as f64 / img.height() as f64);
    let (aw, ah) = (w.max((img.width() as f64 * e).round() as u32), h.max((img.height() as f64 * e).round() as u32));
    let g = imageops::resize(img, aw, ah, imageops::FilterType::Lanczos3);
    imageops::crop_imm(&g, (aw - w) / 2, (ah - h) / 2, w, h).to_image()
}

pub fn arte(appid: u32, tipo: &str) -> Option<Vec<u8>> {
    let (nombre, w, h) = medidas(tipo)?;
    let dir = plataforma::dir_cache();
    let ruta = dir.join(format!("{appid}.{tipo}.jpg"));
    if let Ok(b) = std::fs::read(&ruta) {
        return Some(b);
    }
    let img = image::load_from_memory(&original(appid, nombre)?).ok()?.to_rgb8();
    if img.width() == 0 || img.height() == 0 {
        return None;
    }
    let mut datos = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut datos, 85).encode_image(&encajar(&img, w, h)).ok()?;
    let _ = std::fs::create_dir_all(&dir);
    let tmp = dir.join(format!("{appid}.{tipo}.{:?}.tmp", std::thread::current().id()));
    if std::fs::write(&tmp, &datos).is_ok() {
        let _ = std::fs::rename(tmp, ruta);
    }
    Some(datos)
}

#[cfg(test)]
mod pruebas {
    #[test]
    fn llena_la_medida() {
        for (a, b) in [(600, 900), (1920, 620), (10, 10), (333, 7)] {
            assert_eq!(super::encajar(&image::RgbImage::new(a, b), 240, 360).dimensions(), (240, 360));
        }
    }
}
