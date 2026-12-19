//! Lo que cambia entre Linux y Windows. Los dos módulos ofrecen las mismas funciones.

#[cfg(not(windows))]
mod linux;
#[cfg(not(windows))]
pub use linux::*;
#[cfg(windows)]
mod cortina;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use cortina::cortina;
#[cfg(windows)]
pub use windows::*;

use std::path::PathBuf;
use std::process::Command;

/// La red por donde sale la PC.
#[derive(Clone, Default, Debug)]
pub struct Red {
    pub dev: String,
    pub ip: String,
    pub mac: String,
    pub broadcast: String,
    #[cfg_attr(windows, allow(dead_code))]
    pub wifi: bool,
    /// Linux: conexión de NetworkManager. Windows: nombre del adaptador.
    pub conexion: String,
}

/// Programa de consola, sin que en Windows se abra una ventana negra.
pub fn orden(cmd: &str) -> Command {
    #[allow(unused_mut)]
    let mut c = Command::new(cmd);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    c
}

pub fn salida(cmd: &str, args: &[&str]) -> Option<String> {
    let out = orden(cmd).args(args).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

pub fn correr(cmd: &str, args: &[&str]) -> Result<String, String> {
    let out = orden(cmd).args(args).output().map_err(|e| format!("{cmd}: {e}"))?;
    let texto = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)).trim().to_string();
    if out.status.success() { Ok(texto) } else { Err(if texto.is_empty() { format!("{cmd} falló") } else { texto }) }
}

/// Copia este programa y, si está al lado, el .nro de la Switch a su lugar definitivo.
fn copiar_programa(destino: &std::path::Path) -> Result<(), String> {
    let yo = exe_propio();
    if let Some(d) = destino.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    if yo.canonicalize().ok() != destino.canonicalize().ok() {
        let nuevo = destino.with_extension("nuevo");
        std::fs::copy(&yo, &nuevo).map_err(|e| format!("no pude copiar el programa: {e}"))?;
        std::fs::rename(&nuevo, destino).map_err(|e| format!("no pude instalar el programa: {e}"))?;
    }
    if let Some(nro) = yo.parent().map(|d| d.join("caldera.nro")).filter(|n| n.is_file()) {
        let d: PathBuf = dir_datos().join("caldera.nro");
        if nro.canonicalize().ok() != d.canonicalize().ok() {
            let _ = std::fs::create_dir_all(dir_datos());
            std::fs::copy(nro, d).map_err(|e| format!("no pude copiar caldera.nro: {e}"))?;
        }
    }
    Ok(())
}

pub fn activar_cdp() -> Result<String, String> {
    let dir = dir_steam().ok_or("No encuentro Steam en esta PC")?;
    std::fs::write(dir.join(crate::steam::BANDERA_CDP), "").map_err(|e| e.to_string())?;
    Ok("Listo: se aplica la próxima vez que abra Steam".into())
}
