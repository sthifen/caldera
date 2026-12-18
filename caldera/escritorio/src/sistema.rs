//! Qué pasa en la PC (ayudante, Steam, Modo Switch, red) y cómo arreglarlo.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

pub const PUERTO: u16 = 8796;
pub const UNIDAD_AYUDANTE: &str = "caldera-ayudante.service";

pub fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/"))
}

/// Carpeta caldera/ del repo (ayudante.py, modo-switch.sh…), si se compiló desde ahí.
pub fn carpeta_caldera() -> Option<PathBuf> {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
    p.join("ayudante.py").exists().then(|| p.canonicalize().unwrap_or(p))
}

pub fn salida(cmd: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(cmd).args(args).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

pub fn correr(cmd: &str, args: &[&str]) -> Result<String, String> {
    let out = Command::new(cmd).args(args).output().map_err(|e| format!("{cmd}: {e}"))?;
    let texto = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    if out.status.success() { Ok(texto.trim().to_string()) } else { Err(texto.trim().to_string()) }
}

pub fn existe_programa(nombre: &str) -> bool {
    std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).any(|d| d.join(nombre).is_file()))
        .unwrap_or(false)
}

fn puerto_abierto(puerto: u16) -> bool {
    TcpStream::connect_timeout(&SocketAddr::from(([127, 0, 0, 1], puerto)), Duration::from_millis(250)).is_ok()
}

/// HTTP mínimo contra el ayudante local.
pub fn ayudante(metodo: &str, ruta: &str) -> Result<String, String> {
    let mut s = TcpStream::connect_timeout(&SocketAddr::from(([127, 0, 0, 1], PUERTO)), Duration::from_millis(400))
        .map_err(|_| "el ayudante no responde".to_string())?;
    let _ = s.set_read_timeout(Some(Duration::from_secs(3)));
    write!(s, "{metodo} {ruta} HTTP/1.0\r\nHost: localhost\r\nContent-Length: 0\r\n\r\n").map_err(|e| e.to_string())?;
    let mut r = String::new();
    s.read_to_string(&mut r).map_err(|e| e.to_string())?;
    let (cabeza, cuerpo) = r.split_once("\r\n\r\n").unwrap_or((&r, ""));
    if cabeza.split_whitespace().nth(1) == Some("200") { Ok(cuerpo.to_string()) } else { Err(cabeza.lines().next().unwrap_or("").to_string()) }
}

#[derive(Clone, Default)]
pub struct Red {
    pub dev: String,
    pub ip: String,
    pub mac: String,
    pub wifi: bool,
    pub conexion: String,
}

#[derive(Clone, Default)]
pub struct Estado {
    pub listo: bool,
    pub ayudante_unidad: bool,
    pub ayudante_responde: bool,
    pub ayudante_auto: bool,
    pub modo_switch: bool,
    pub modo_switch_script: bool,
    pub steam: bool,
    pub steam_cdp: bool,
    pub cdp_flag: bool,
    pub transmitiendo: bool,
    pub red: Red,
    /// None: no es WiFi o no se pudo leer.
    pub wowlan: Option<bool>,
    pub gamescope: bool,
    pub mangohud: bool,
    pub nvidia: bool,
    pub fps_on: bool,
    pub cortafuegos_ok: Option<bool>,
}

fn red() -> Red {
    let ruta = salida("ip", &["-4", "route", "show", "default"]).unwrap_or_default();
    let dev = ruta.split_whitespace().skip_while(|w| *w != "dev").nth(1).unwrap_or("").to_string();
    if dev.is_empty() {
        return Red::default();
    }
    let addr = salida("ip", &["-4", "-o", "addr", "show", "dev", &dev]).unwrap_or_default();
    let ip = addr.split_whitespace().skip_while(|w| *w != "inet").nth(1).unwrap_or("").split('/').next().unwrap_or("").to_string();
    let mac = std::fs::read_to_string(format!("/sys/class/net/{dev}/address")).unwrap_or_default().trim().to_string();
    let wifi = Path::new(&format!("/sys/class/net/{dev}/wireless")).exists();
    let conexion = salida("nmcli", &["-t", "-g", "GENERAL.CONNECTION", "device", "show", &dev]).unwrap_or_default();
    Red { dev, ip, mac, wifi, conexion }
}

fn wowlan(r: &Red) -> Option<bool> {
    if !r.wifi || r.conexion.is_empty() {
        return None;
    }
    let v = salida("nmcli", &["-t", "-g", "802-11-wireless.wake-on-wlan", "connection", "show", &r.conexion])?;
    // nmcli -g da el número (0x8 = magic) o el nombre, según la versión.
    let n = v.trim_start_matches("0x").split_whitespace().next().and_then(|h| u32::from_str_radix(h, 16).ok());
    Some(v.contains("magic") || n.is_some_and(|n| n & 0x8 != 0))
}

fn cortafuegos() -> Option<bool> {
    if salida("systemctl", &["is-active", "firewalld"]).as_deref() != Some("active") {
        return Some(true);
    }
    let puertos = salida("firewall-cmd", &["--list-ports"])?;
    let servicios = salida("firewall-cmd", &["--list-services"]).unwrap_or_default();
    let ok = puertos.split_whitespace().any(|p| {
        let Some((rango, proto)) = p.split_once('/') else { return false };
        if proto != "tcp" {
            return false;
        }
        match rango.split_once('-') {
            Some((a, b)) => a.parse::<u16>().is_ok_and(|a| a <= PUERTO) && b.parse::<u16>().is_ok_and(|b| b >= PUERTO),
            None => rango.parse::<u16>() == Ok(PUERTO),
        }
    });
    Some(ok || servicios.contains("caldera"))
}

/// Última línea de inicio/fin de transmisión en el registro de Steam.
fn transmitiendo() -> bool {
    let ruta = home().join(".local/share/Steam/logs/streaming_log.txt");
    let Ok(mut f) = std::fs::File::open(ruta) else { return false };
    use std::io::Seek;
    let largo = f.metadata().map(|m| m.len()).unwrap_or(0);
    let _ = f.seek(std::io::SeekFrom::Start(largo.saturating_sub(256 * 1024)));
    let mut t = Vec::new();
    let _ = f.read_to_end(&mut t);
    let t = String::from_utf8_lossy(&t);
    let inicio = t.rfind("Streaming started to");
    let fin = t.rfind(">>> Stopped desktop stream");
    match (inicio, fin) {
        (Some(i), Some(f)) => i > f,
        (Some(_), None) => true,
        _ => false,
    }
}

fn unidad_activa(u: &str) -> bool {
    salida("systemctl", &["--user", "is-active", u]).as_deref() == Some("active")
}

pub fn leer_estado() -> Estado {
    let red = red();
    let mut e = Estado {
        ayudante_unidad: home().join(".config/systemd/user").join(UNIDAD_AYUDANTE).exists(),
        ayudante_auto: salida("systemctl", &["--user", "is-enabled", UNIDAD_AYUDANTE]).as_deref() == Some("enabled"),
        modo_switch: unidad_activa("modo-switch.service"),
        modo_switch_script: home().join(".local/bin/modo-switch").exists(),
        steam: salida("pgrep", &["-f", "steamrt64/steam"]).is_some(),
        steam_cdp: puerto_abierto(8080),
        cdp_flag: home().join(".local/share/Steam/.cef-enable-remote-debugging").exists(),
        transmitiendo: transmitiendo(),
        wowlan: wowlan(&red),
        red,
        gamescope: existe_programa("gamescope"),
        mangohud: existe_programa("mangohud") || Path::new("/usr/lib64/mangohud").exists(),
        nvidia: salida("lspci", &["-nn"]).is_some_and(|t| t.lines().any(|l| (l.contains("VGA") || l.contains("3D")) && l.contains("[10de:"))),
        cortafuegos_ok: cortafuegos(),
        ..Default::default()
    };
    if let Ok(s) = ayudante("GET", "/api/status") {
        e.ayudante_responde = true;
        e.fps_on = s.lines().any(|l| l == "fps=1");
    }
    e.listo = true;
    e
}

// ───────────────────────── arreglos ─────────────────────────

pub fn instalar_ayudante() -> Result<String, String> {
    let carpeta = carpeta_caldera().ok_or("No encuentro caldera/ayudante.py (¿moviste el repo?)")?;
    let bin = home().join(".local/bin");
    std::fs::create_dir_all(&bin).map_err(|e| e.to_string())?;
    for (origen, destino) in [("ayudante.py", "caldera-ayudante"), ("modo-switch.sh", "modo-switch"), ("modo-normal.sh", "modo-normal")] {
        let d = bin.join(destino);
        let _ = std::fs::remove_file(&d);
        std::os::unix::fs::symlink(carpeta.join(origen), &d).map_err(|e| format!("{destino}: {e}"))?;
    }
    let dir = home().join(".config/systemd/user");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    std::fs::write(
        dir.join(UNIDAD_AYUDANTE),
        "[Unit]\nDescription=Caldera: ayudante de la PC para la Switch\nAfter=network-online.target\n\n[Service]\nExecStart=%h/.local/bin/caldera-ayudante\nRestart=on-failure\nRestartSec=3\n\n[Install]\nWantedBy=default.target\n",
    )
    .map_err(|e| e.to_string())?;
    correr("systemctl", &["--user", "daemon-reload"])?;
    correr("systemctl", &["--user", "enable", "--now", UNIDAD_AYUDANTE])?;
    Ok("Ayudante instalado y encendido".into())
}

pub fn reiniciar_ayudante() -> Result<String, String> {
    correr("systemctl", &["--user", "restart", UNIDAD_AYUDANTE]).map(|_| "Ayudante reiniciado".into())
}

pub fn ayudante_al_iniciar(si: bool) -> Result<String, String> {
    correr("systemctl", &["--user", if si { "enable" } else { "disable" }, UNIDAD_AYUDANTE])
        .map(|_| if si { "El ayudante arranca solo".into() } else { "El ayudante ya no arranca solo".into() })
}

pub fn activar_cdp() -> Result<String, String> {
    std::fs::write(home().join(".local/share/Steam/.cef-enable-remote-debugging"), "")
        .map(|_| "Listo: se aplica la próxima vez que abra Steam".into())
        .map_err(|e| e.to_string())
}

pub fn wowlan_activar(r: &Red, si: bool) -> Result<String, String> {
    if r.conexion.is_empty() {
        return Err("No hay una conexión WiFi activa".into());
    }
    correr("nmcli", &["connection", "modify", &r.conexion, "802-11-wireless.wake-on-wlan", if si { "magic" } else { "default" }])?;
    let _ = correr("nmcli", &["device", "reapply", &r.dev]);
    Ok(if si { "Despertar por WiFi activado".into() } else { "Despertar por WiFi desactivado".into() })
}

pub fn modo_switch_iniciar() -> Result<String, String> {
    let script = home().join(".local/bin/modo-switch");
    let _ = correr("systemctl", &["--user", "stop", "modo-switch.service"]);
    correr("systemd-run", &["--user", "--unit=modo-switch", "--collect", &script.to_string_lossy()])
        .map(|_| "Modo Switch encendido: Steam se abre en la pantalla virtual".into())
}

pub fn modo_normal() -> Result<String, String> {
    let script = home().join(".local/bin/modo-normal");
    Command::new(script).spawn().map(|_| "Volviendo a Steam normal…".into()).map_err(|e| e.to_string())
}

pub fn suspender() -> Result<String, String> {
    correr("systemctl", &["suspend"]).map(|_| "Suspendiendo".into())
}

pub fn ultimas_lineas(ruta: &Path, n: usize, filtro: Option<&[&str]>) -> String {
    let Ok(mut f) = std::fs::File::open(ruta) else { return format!("(no existe {})", ruta.display()) };
    use std::io::Seek;
    let largo = f.metadata().map(|m| m.len()).unwrap_or(0);
    let _ = f.seek(std::io::SeekFrom::Start(largo.saturating_sub(512 * 1024)));
    let mut t = Vec::new();
    let _ = f.read_to_end(&mut t);
    let t = String::from_utf8_lossy(&t);
    let lineas: Vec<&str> = t
        .lines()
        .filter(|l| filtro.is_none_or(|f| f.iter().any(|k| l.contains(k))))
        .collect();
    let desde = lineas.len().saturating_sub(n);
    let limpio: Vec<String> = lineas[desde..].iter().map(|l| quitar_colores(l)).collect();
    limpio.join("\n")
}

fn quitar_colores(l: &str) -> String {
    let mut o = String::with_capacity(l.len());
    let mut it = l.chars().peekable();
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
