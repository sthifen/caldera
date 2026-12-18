//! La Switch por USB (MTP, p. ej. DBI): ver qué Caldera tiene y mandarle la nueva.

use crate::sistema::{correr, home, salida};
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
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
    let Some(lista) = salida("gio", &["list", "mtp://"]) else { return Switch::default() };
    for dev in lista.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if !dev.to_lowercase().contains("nintendo") && !dev.to_lowercase().contains("switch") {
            continue;
        }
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
    let mut hijo = Command::new("gio").args(["save", &marca]).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map_err(|e| e.to_string())?;
    if let Some(mut entrada) = hijo.stdin.take() {
        let _ = writeln!(entrada, "{}", l.sha);
    }
    let _ = hijo.wait();
    Ok("Caldera enviada a la Switch. Cerrá y abrí NSteamLink para usarla.".into())
}
