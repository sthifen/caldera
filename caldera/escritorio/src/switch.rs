//! La Switch por USB (MTP, p. ej. DBI): ver qué Caldera tiene y mandarle la nueva.

use crate::sistema::{correr, home, salida};
use std::path::PathBuf;
use std::time::SystemTime;

const CARPETA: &str = "switch/nsteamlink";
const NRO: &str = "nsteamlink.nro";
const MARCA: &str = "caldera.sha256";

#[derive(Clone, Default, PartialEq)]
pub enum EnSd {
    #[default]
    Desconocido,
    NoInstalada,
    /// Hay un nsteamlink.nro sin marca (otra versión o la oficial).
    SinMarca,
    Version(String),
}

#[derive(Clone, Default)]
pub struct Switch {
    /// p. ej. mtp://Nintendo_Nintendo_Switch_HomeNX/SD Card
    pub sd: Option<String>,
    pub en_sd: EnSd,
}

#[derive(Clone)]
pub struct Local {
    pub ruta: PathBuf,
    pub sha: String,
    pub fecha: SystemTime,
    pub tamano: u64,
}

/// Busca la Switch entre los dispositivos MTP.
pub fn buscar() -> Switch {
    // Las Switch montadas por MTP aparecen en `gio mount -l` como "-> mtp://Nintendo_…/".
    let Some(lista) = salida("gio", &["mount", "-l"]) else { return Switch::default() };
    let mut vistos = Vec::new();
    for uri in lista.lines().filter_map(|l| l.split("-> ").nth(1)).map(str::trim) {
        let Some(dev) = uri.strip_prefix("mtp://").map(|d| d.trim_end_matches('/')) else { continue };
        let bajo = dev.to_lowercase();
        if (!bajo.contains("nintendo") && !bajo.contains("switch")) || vistos.contains(&dev.to_string()) {
            continue;
        }
        vistos.push(dev.to_string());
        let base = format!("mtp://{dev}");
        let Some(almacenes) = salida("gio", &["list", &format!("{base}/")]) else { continue };
        let sd = almacenes
            .lines()
            .map(str::trim)
            .find(|a| a.to_lowercase().contains("sd"))
            .or_else(|| almacenes.lines().next())
            .map(|a| format!("{base}/{a}"));
        if let Some(sd) = sd {
            let en_sd = leer_sd(&sd);
            return Switch { sd: Some(sd), en_sd };
        }
    }
    Switch::default()
}

fn leer_sd(sd: &str) -> EnSd {
    let Some(lista) = salida("gio", &["list", &format!("{sd}/{CARPETA}/")]) else { return EnSd::NoInstalada };
    if !lista.lines().any(|l| l.trim() == NRO) {
        return EnSd::NoInstalada;
    }
    match salida("gio", &["cat", &format!("{sd}/{CARPETA}/{MARCA}")]) {
        Some(sha) if sha.len() >= 16 => EnSd::Version(sha.trim().to_string()),
        _ => EnSd::SinMarca,
    }
}

/// El .nro más nuevo que haya en la PC.
pub fn local() -> Option<Local> {
    let mut candidatos = vec![home().join(".local/share/caldera/nsteamlink.nro")];
    if let Some(c) = crate::sistema::carpeta_caldera() {
        candidatos.push(c.join("../build/switch/app/nsteamlink.nro"));
    }
    let ruta = candidatos
        .into_iter()
        .filter_map(|p| Some((p.metadata().ok()?.modified().ok()?, p)))
        .max_by_key(|(t, _)| *t)?
        .1;
    let meta = ruta.metadata().ok()?;
    let sha = salida("sha256sum", &[&ruta.to_string_lossy()])?.split_whitespace().next()?.to_string();
    Some(Local { ruta: ruta.canonicalize().unwrap_or(ruta), sha, fecha: meta.modified().ok()?, tamano: meta.len() })
}

/// Copia el .nro y deja la marca con su sha256.
pub fn enviar(sd: &str, l: &Local) -> Result<String, String> {
    let dir = format!("{sd}/{CARPETA}");
    let _ = correr("gio", &["mkdir", "-p", &dir]);
    let destino = format!("{dir}/{NRO}");
    let _ = correr("gio", &["remove", &destino]);
    correr("gio", &["copy", &l.ruta.to_string_lossy(), &destino]).map_err(|e| format!("No se pudo copiar: {e}"))?;
    let marca = format!("{dir}/{MARCA}");
    let _ = correr("gio", &["remove", &marca]);
    // MTP no acepta escrituras en flujo (gio save): se copia un archivo temporal.
    let tmp = std::env::temp_dir().join(format!("caldera-{}.sha256", std::process::id()));
    std::fs::write(&tmp, format!("{}\n", l.sha)).map_err(|e| e.to_string())?;
    let r = correr("gio", &["copy", &tmp.to_string_lossy(), &marca]);
    let _ = std::fs::remove_file(&tmp);
    r.map_err(|e| format!("Se copió la app, pero no la marca de versión: {e}"))?;
    Ok("Caldera enviada a la Switch. Cerrá y abrí NSteamLink para usarla.".into())
}
