//! La Switch conectada a la PC: ver qué Caldera tiene y mandarle la nueva.
//! Linux: por USB (MTP, p. ej. con DBI). Windows: la microSD en un lector.

use crate::plataforma;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

const CARPETA: &str = "switch/caldera";
const NRO: &str = "caldera.nro";
const MARCA: &str = "caldera.sha256";

#[derive(Clone, Default, PartialEq)]
pub enum EnSd {
    #[default]
    Desconocido,
    NoInstalada,
    /// Hay un caldera.nro sin marca: copiado a mano.
    SinMarca,
    Version(String),
}

#[derive(Clone, Default)]
pub struct Switch {
    /// Linux: mtp://…/SD Card. Windows: la unidad, p. ej. E:\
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

/// El .nro más nuevo que haya en la PC: instalado, junto al programa o recién compilado.
pub fn local() -> Option<Local> {
    let exe = plataforma::exe_propio();
    let mut c = vec![plataforma::dir_datos().join(NRO)];
    c.extend(exe.parent().map(|d| d.join(NRO)));
    c.extend(exe.ancestors().skip(1).map(|d| d.join("build/switch/app/nsteamlink.nro")));
    let ruta = c.into_iter().filter_map(|p| Some((p.metadata().ok()?.modified().ok()?, p))).max_by_key(|(t, _)| *t)?.1;
    let meta = ruta.metadata().ok()?;
    let sha = Sha256::digest(std::fs::read(&ruta).ok()?).iter().map(|b| format!("{b:02x}")).collect();
    Some(Local { sha, fecha: meta.modified().ok()?, tamano: meta.len(), ruta })
}

fn version(marca: Option<String>) -> EnSd {
    match marca {
        Some(s) if s.trim().len() == 64 => EnSd::Version(s.trim().to_string()),
        _ => EnSd::SinMarca,
    }
}

pub const ENVIADA: &str = "Caldera enviada. Cerrala y volvé a abrirla en la Switch para usar la nueva.";

#[cfg(not(windows))]
mod medio {
    use super::*;
    use crate::plataforma::{correr, salida};

    /// Busca la Switch entre los dispositivos MTP montados.
    pub fn buscar() -> Switch {
        let Some(lista) = salida("gio", &["mount", "-l"]) else { return Switch::default() };
        let mut vistos = Vec::new();
        for uri in lista.lines().filter_map(|l| l.split("-> ").nth(1)).map(str::trim) {
            let Some(dev) = uri.strip_prefix("mtp://").map(|d| d.trim_end_matches('/')) else { continue };
            let bajo = dev.to_lowercase();
            if (!bajo.contains("nintendo") && !bajo.contains("switch")) || vistos.contains(&dev) {
                continue;
            }
            vistos.push(dev);
            let Some(almacenes) = salida("gio", &["list", &format!("mtp://{dev}/")]) else { continue };
            let sd = almacenes.lines().map(str::trim).find(|a| a.to_lowercase().contains("sd")).or_else(|| almacenes.lines().next());
            if let Some(sd) = sd.map(|a| format!("mtp://{dev}/{a}")) {
                return Switch { en_sd: leer(&sd), sd: Some(sd) };
            }
        }
        Switch::default()
    }

    fn leer(sd: &str) -> EnSd {
        match salida("gio", &["list", &format!("{sd}/{CARPETA}/")]) {
            Some(l) if l.lines().any(|l| l.trim() == NRO) => version(salida("gio", &["cat", &format!("{sd}/{CARPETA}/{MARCA}")])),
            _ => EnSd::NoInstalada,
        }
    }

    fn copiar(origen: &Path, destino: &str) -> Result<(), String> {
        let _ = correr("gio", &["remove", destino]);
        correr("gio", &["copy", &origen.to_string_lossy(), destino]).map(|_| ())
    }

    pub fn enviar(sd: &str, l: &Local) -> Result<String, String> {
        let dir = format!("{sd}/{CARPETA}");
        let _ = correr("gio", &["mkdir", "-p", &dir]);
        copiar(&l.ruta, &format!("{dir}/{NRO}")).map_err(|e| format!("No se pudo copiar: {e}"))?;
        // MTP no acepta escrituras en flujo (gio save): se copia un archivo temporal.
        let tmp = std::env::temp_dir().join(format!("caldera-{}.sha256", std::process::id()));
        std::fs::write(&tmp, format!("{}\n", l.sha)).map_err(|e| e.to_string())?;
        let r = copiar(&tmp, &format!("{dir}/{MARCA}"));
        let _ = std::fs::remove_file(&tmp);
        r.map_err(|e| format!("Se copió la app, pero no la marca de versión: {e}"))?;
        Ok(ENVIADA.into())
    }
}

#[cfg(windows)]
mod medio {
    use super::*;

    /// Una unidad extraíble con las carpetas de una Switch con homebrew.
    pub fn buscar() -> Switch {
        let sd = plataforma::unidades().into_iter().find(|u| u.join("switch").is_dir() && (u.join("Nintendo").is_dir() || u.join("atmosphere").is_dir()));
        Switch { en_sd: sd.as_deref().map_or(EnSd::Desconocido, leer), sd: sd.map(|s| s.to_string_lossy().into_owned()) }
    }

    fn leer(sd: &Path) -> EnSd {
        let d = sd.join(CARPETA);
        if d.join(NRO).is_file() { version(std::fs::read_to_string(d.join(MARCA)).ok()) } else { EnSd::NoInstalada }
    }

    pub fn enviar(sd: &str, l: &Local) -> Result<String, String> {
        let d = Path::new(sd).join(CARPETA);
        let r = || -> std::io::Result<()> {
            std::fs::create_dir_all(&d)?;
            std::fs::copy(&l.ruta, d.join(NRO))?;
            std::fs::write(d.join(MARCA), format!("{}\n", l.sha))
        };
        r().map(|_| ENVIADA.into()).map_err(|e| format!("No se pudo copiar: {e}"))
    }
}

pub use medio::{buscar, enviar};
