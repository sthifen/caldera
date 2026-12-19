//! Linux: systemd de usuario, gamescope (pantalla virtual), NetworkManager y udisks.

use super::{Red, correr, orden, salida};
use crate::ajustes::Ajustes;
use crate::{decir, steam};
use std::collections::HashSet;
use std::ffi::CStr;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const UNIDAD: &str = "caldera-ayudante.service";
const MODO: &str = "modo-switch.service";
const FLATPAK: &str = "com.valvesoftware.Steam";

// ───────────────────────── carpetas ─────────────────────────

fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/"))
}

fn xdg(var: &str, defecto: &str) -> PathBuf {
    std::env::var_os(var).map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| home().join(defecto))
}

pub fn dir_config() -> PathBuf {
    xdg("XDG_CONFIG_HOME", ".config").join("caldera")
}
pub fn dir_estado() -> PathBuf {
    xdg("XDG_STATE_HOME", ".local/state").join("caldera")
}
pub fn dir_cache() -> PathBuf {
    xdg("XDG_CACHE_HOME", ".cache").join("caldera")
}
pub fn dir_datos() -> PathBuf {
    xdg("XDG_DATA_HOME", ".local/share").join("caldera")
}
pub fn registro_modo() -> PathBuf {
    dir_estado().join("modo-switch.log")
}
pub fn archivo_mangohud() -> PathBuf {
    xdg("XDG_CONFIG_HOME", ".config").join("MangoHud/caldera.conf")
}

pub fn dir_steam() -> Option<PathBuf> {
    let h = home();
    [".local/share/Steam", ".steam/steam", ".steam/debian-installation", ".var/app/com.valvesoftware.Steam/.local/share/Steam", ".var/app/com.valvesoftware.Steam/data/Steam"]
        .iter()
        .map(|d| h.join(d))
        .find(|d| d.join("steamapps").is_dir() || d.join("ubuntu12_32").is_dir())
}

pub fn hora() -> String {
    // SAFETY: localtime_r y strftime solo escriben en los búferes locales que reciben.
    unsafe {
        let t = libc::time(std::ptr::null_mut());
        let mut tm = std::mem::zeroed();
        let mut b = [0 as libc::c_char; 16];
        libc::localtime_r(&t, &mut tm);
        libc::strftime(b.as_mut_ptr(), b.len(), c"%H:%M:%S".as_ptr(), &tm);
        CStr::from_ptr(b.as_ptr()).to_string_lossy().into_owned()
    }
}

pub fn identidad(m: &std::fs::Metadata) -> u64 {
    std::os::unix::fs::MetadataExt::ino(m)
}

pub fn exe_propio() -> PathBuf {
    std::env::current_exe().unwrap_or_else(|_| "caldera".into())
}

fn existe_programa(nombre: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(nombre).is_file()))
}

pub fn hay_mangohud() -> bool {
    existe_programa("mangohud") || ["/usr/lib64/mangohud", "/usr/lib/mangohud"].iter().any(|d| Path::new(d).exists())
}
pub fn hay_gamescope() -> bool {
    existe_programa("gamescope")
}

// ───────────────────────── red ─────────────────────────

pub fn red() -> Red {
    red_hacia(None)
}

/// Aquí no hace falta: el juego corre en la pantalla virtual de gamescope.
pub fn cortina(_: bool) {}

/// La red por donde se llega a esa dirección (con cable y WiFi a la vez no es siempre la
/// misma por la que se sale a internet).
pub fn red_hacia(destino: Option<std::net::Ipv4Addr>) -> Red {
    let tras = |t: &str, k: &str| t.split_whitespace().skip_while(|w| *w != k).nth(1).unwrap_or("").to_string();
    let ruta = match destino {
        Some(d) => salida("ip", &["-4", "route", "get", &d.to_string()]),
        None => salida("ip", &["-4", "route", "show", "default"]),
    };
    let dev = tras(&ruta.unwrap_or_default(), "dev");
    if dev.is_empty() {
        return Red::default();
    }
    let a = salida("ip", &["-4", "-o", "addr", "show", "dev", &dev]).unwrap_or_default();
    Red {
        ip: tras(&a, "inet").split('/').next().unwrap_or("").into(),
        broadcast: tras(&a, "brd"),
        mac: std::fs::read_to_string(format!("/sys/class/net/{dev}/address")).unwrap_or_default().trim().into(),
        wifi: Path::new(&format!("/sys/class/net/{dev}/wireless")).exists(),
        conexion: salida("nmcli", &["-t", "-g", "GENERAL.CONNECTION", "device", "show", &dev]).unwrap_or_default(),
        dev,
    }
}

/// None si no es WiFi (por cable se activa en la BIOS) o no se pudo leer.
pub fn wowlan(r: &Red) -> Option<bool> {
    if !r.wifi || r.conexion.is_empty() {
        return None;
    }
    let v = salida("nmcli", &["-t", "-g", "802-11-wireless.wake-on-wlan", "connection", "show", &r.conexion])?;
    // nmcli -g da el número (0x8 = magic) o el nombre, según la versión.
    let n = v.trim_start_matches("0x").split_whitespace().next().and_then(|h| u32::from_str_radix(h, 16).ok());
    Some(v.contains("magic") || n.is_some_and(|n| n & 0x8 != 0))
}

pub fn wowlan_activar(r: &Red, si: bool) -> Result<String, String> {
    if !r.wifi || r.conexion.is_empty() {
        return Err("No hay una conexión WiFi activa".into());
    }
    correr("nmcli", &["connection", "modify", &r.conexion, "802-11-wireless.wake-on-wlan", if si { "magic" } else { "default" }])?;
    let _ = correr("nmcli", &["device", "reapply", &r.dev]);
    Ok(if si { "Despertar por WiFi activado".into() } else { "Despertar por WiFi desactivado".into() })
}

fn unidad_de_sistema_activa(u: &str) -> bool {
    salida("systemctl", &["is-active", u]).as_deref() == Some("active")
}

pub fn cortafuegos() -> Option<bool> {
    let puerto = crate::ayudante::PUERTO;
    if unidad_de_sistema_activa("firewalld") {
        let puertos = salida("firewall-cmd", &["--list-ports"])?;
        return Some(puertos.split_whitespace().any(|p| {
            let Some((rango, "tcp")) = p.split_once('/') else { return false };
            let (a, b) = rango.split_once('-').unwrap_or((rango, rango));
            a.parse::<u16>().is_ok_and(|a| a <= puerto) && b.parse::<u16>().is_ok_and(|b| b >= puerto)
        }));
    }
    // ufw no deja leer sus reglas sin permisos: no se puede saber.
    if unidad_de_sistema_activa("ufw") && std::fs::read_to_string("/etc/ufw/ufw.conf").is_ok_and(|t| t.contains("ENABLED=yes")) {
        return None;
    }
    Some(true)
}

pub fn cortafuegos_abrir() -> Result<String, String> {
    let puerto = crate::ayudante::PUERTO;
    let o = if unidad_de_sistema_activa("firewalld") {
        format!("firewall-cmd --permanent --add-port={puerto}/tcp && firewall-cmd --reload")
    } else {
        format!("ufw allow {puerto}/tcp")
    };
    correr("pkexec", &["sh", "-c", &o]).map(|_| "Puerto abierto en el cortafuegos".into())
}

// ───────────────────────── Steam ─────────────────────────

fn es_steam(cmd: &[u8]) -> bool {
    let a0 = cmd.split(|&b| b == 0).next().unwrap_or_default();
    a0.ends_with(b"steamrt64/steam") || a0.ends_with(b"ubuntu12_32/steam")
}

fn procesos_steam() -> Vec<(i32, Vec<u8>)> {
    let Ok(d) = std::fs::read_dir("/proc") else { return Vec::new() };
    d.flatten()
        .filter_map(|e| Some((e.file_name().to_str()?.parse().ok()?, std::fs::read(e.path().join("cmdline")).ok()?)))
        .filter(|(_, c)| es_steam(c))
        .collect()
}

pub fn steam_abierto() -> bool {
    !procesos_steam().is_empty()
}

fn orden_steam() -> Vec<&'static str> {
    if existe_programa("steam") { vec!["steam"] } else { vec!["flatpak", "run", FLATPAK] }
}

fn esperar(segundos: u64, mut listo: impl FnMut() -> bool) -> bool {
    let fin = Instant::now() + Duration::from_secs(segundos);
    while Instant::now() < fin {
        if listo() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    listo()
}

fn senal(cual: libc::c_int) {
    for (pid, _) in procesos_steam() {
        // SAFETY: kill no toca memoria; el pid acaba de salir de /proc y es Steam.
        unsafe { libc::kill(pid, cual) };
    }
}

fn cerrar_steam() {
    // Steam puede reabrirse solo si tenía una actualización pendiente: por eso se insiste.
    for _ in 0..3 {
        if !steam_abierto() {
            return;
        }
        let o = orden_steam();
        let hijo = Command::new(o[0]).args(&o[1..]).arg("-shutdown").stdout(Stdio::null()).stderr(Stdio::null()).spawn();
        let cerro = esperar(25, || !steam_abierto()) && {
            std::thread::sleep(Duration::from_secs(2));
            !steam_abierto()
        };
        if let Ok(mut h) = hijo {
            let _ = h.kill();
            let _ = h.wait();
        }
        if cerro {
            return;
        }
    }
    senal(libc::SIGTERM);
    std::thread::sleep(Duration::from_secs(5));
    senal(libc::SIGKILL);
    std::thread::sleep(Duration::from_secs(1));
}

// ───────────────────────── Modo Switch ─────────────────────────
// Steam corre en una pantalla virtual (gamescope headless), como unidad de systemd: se ve
// solo por Remote Play, no en el monitor, y sin el aviso de compartir pantalla.

pub fn modo_activo() -> bool {
    Command::new("systemctl")
        .args(["--user", "is-active", MODO])
        .output()
        .is_ok_and(|o| matches!(String::from_utf8_lossy(&o.stdout).trim(), "active" | "activating"))
}

/// ¿El Steam abierto es el del Modo Switch (y no el del escritorio)?
pub fn modo_listo() -> bool {
    let grupo = salida("systemctl", &["--user", "show", "-p", "ControlGroup", "--value", MODO]).unwrap_or_default();
    if grupo.is_empty() {
        return false;
    }
    let flatpak = orden_steam().len() > 1; // Flatpak usa su propio grupo
    procesos_steam().iter().any(|(pid, cmd)| {
        cmd.split(|&b| b == 0).any(|a| a == b"-gamepadui")
            && (flatpak || std::fs::read_to_string(format!("/proc/{pid}/cgroup")).is_ok_and(|c| c.contains(&grupo)))
    })
}

pub fn modo_iniciar() -> Result<(), String> {
    if !hay_gamescope() {
        return Err("falta gamescope".into());
    }
    let _ = super::activar_cdp();
    let _ = correr("systemctl", &["--user", "stop", MODO]);
    let exe = exe_propio();
    correr("systemd-run", &["--user", "--unit=modo-switch", "--collect", &exe.to_string_lossy(), "modo-switch"]).map(|_| ())
}

/// En Linux el Modo Switch queda abierto, listo para la próxima vez.
pub fn modo_descansar() {}

pub fn al_arrancar() {}

pub fn modo_normal() -> Result<String, String> {
    let _ = correr("systemctl", &["--user", "stop", MODO]);
    esperar(30, || !steam_abierto());
    let o = orden_steam();
    // Unidad propia: si no, Steam moriría al reiniciar el ayudante.
    let mut args = vec!["--user", "--collect"];
    args.extend(o);
    correr("systemd-run", &args).map(|_| "Steam se abre en el escritorio".into())
}

pub fn hay_nvidia() -> bool {
    id_nvidia().is_some()
}

/// "10de:1f91" de la tarjeta NVIDIA, si hay.
fn id_nvidia() -> Option<String> {
    let leer = |p: &Path, f: &str| std::fs::read_to_string(p.join(f)).unwrap_or_default().trim().to_string();
    std::fs::read_dir("/sys/bus/pci/devices").ok()?.flatten().map(|e| e.path()).find_map(|p| {
        (leer(&p, "vendor") == "0x10de" && leer(&p, "class").starts_with("0x03"))
            .then(|| format!("10de:{}", leer(&p, "device").trim_start_matches("0x")))
    })
}

/// `caldera modo-switch`: lo que corre dentro de la unidad.
pub fn modo_correr() -> Result<(), String> {
    let p = Ajustes::cargar().pantalla;
    cerrar_steam();
    montar_discos(None); // antes de abrir Steam, para que vea esas bibliotecas
    let ruta = registro_modo();
    let _ = std::fs::create_dir_all(dir_estado());
    if ruta.metadata().is_ok_and(|m| m.len() > 5_000_000) {
        let _ = std::fs::rename(&ruta, ruta.with_extension("log.1"));
    }
    let log = std::fs::OpenOptions::new().create(true).append(true).open(&ruta).map_err(|e| e.to_string())?;
    let anotar = |t: String| {
        use std::io::Write;
        let _ = writeln!(&log, "== {} {t}", hora());
    };
    let visible = std::env::var("CALDERA_VISIBLE").map_or(p.visible, |v| v == "1");
    anotar(format!("modo-switch {}x{}@{} gpu={} visible={visible}", p.ancho, p.alto, p.hz, p.gpu));
    let (w, h, hz) = (p.ancho.to_string(), p.alto.to_string(), p.hz.to_string());
    let nvidia = id_nvidia().filter(|_| p.gpu == "nvidia");
    // Si Steam se sale apenas abre (se actualizó y se reinició por fuera), otra vez.
    for intento in 1..=3 {
        let mut c = Command::new("gamescope");
        // Visible: la misma pantalla de gamescope en una ventana del monitor.
        c.args(if visible { ["--backend", "wayland", "-f", "-w", &w, "-h", &h].to_vec() } else { ["--backend", "headless", "-W", &w, "-H", &h].to_vec() });
        c.args(["-r", &hz]);
        if let Some(id) = &nvidia {
            // Juegos y gamescope en la NVIDIA (PRIME).
            c.args(["--prefer-vk-device", id]);
            c.envs([("__NV_PRIME_RENDER_OFFLOAD", "1"), ("__GLX_VENDOR_LIBRARY_NAME", "nvidia"), ("__VK_LAYER_NV_optimus", "NVIDIA_only"), ("DRI_PRIME", "1")]);
        }
        c.args(["-e", "--", "env", "MANGOHUD=1"]).arg(format!("MANGOHUD_CONFIGFILE={}", archivo_mangohud().display()));
        c.args(orden_steam()).arg("-gamepadui");
        c.stdout(log.try_clone().map_err(|e| e.to_string())?).stderr(log.try_clone().map_err(|e| e.to_string())?);
        let inicio = Instant::now();
        c.status().map_err(|e| format!("gamescope: {e}"))?;
        let s = inicio.elapsed().as_secs();
        if s >= 45 {
            break;
        }
        anotar(format!("Steam se salió a los {s} s (intento {intento})"));
        cerrar_steam();
    }
    Ok(())
}

// ───────────────────────── energía ─────────────────────────

/// Frena la suspensión por inactividad y por la tapa. La pantalla sí se apaga.
/// El control de la Switch no cuenta como actividad para el escritorio.
pub struct Despierta(Vec<Child>);

impl Despierta {
    pub fn nueva() -> Self {
        let por = "Jugando desde la Switch";
        let mut o: Vec<Vec<&str>> = vec![vec!["systemd-inhibit", "--what=handle-lid-switch:idle", "--who=Caldera", "--why=Jugando desde la Switch", "sleep", "infinity"]];
        let escritorio = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default().to_uppercase();
        if escritorio.contains("KDE") && existe_programa("kde-inhibit") {
            o.push(vec!["kde-inhibit", "--power", "sleep", "infinity"]);
        } else if existe_programa("gnome-session-inhibit") {
            o.push(vec!["gnome-session-inhibit", "--app-id", "Caldera", "--reason", por, "--inhibit", "suspend", "--inhibit-only"]);
        }
        Self(
            o.iter()
                .filter_map(|c| match Command::new(c[0]).args(&c[1..]).stdout(Stdio::null()).stderr(Stdio::null()).spawn() {
                    Ok(h) => Some(h),
                    Err(e) => {
                        decir!("no pude mantener despierta la PC ({}): {e}", c[0]);
                        None
                    }
                })
                .collect(),
        )
    }

    pub fn vive(&mut self) -> bool {
        self.0.is_empty() || self.0.iter_mut().any(|h| matches!(h.try_wait(), Ok(None)))
    }
}

impl Drop for Despierta {
    fn drop(&mut self) {
        for h in &mut self.0 {
            if matches!(h.try_wait(), Ok(None)) {
                // SAFETY: hijo nuestro que sigue vivo; SIGTERM deja que suelte el freno.
                unsafe { libc::kill(h.id() as i32, libc::SIGTERM) };
            }
            let _ = h.wait();
        }
    }
}

pub fn suspender() -> Result<(), String> {
    correr("systemctl", &["suspend"]).map(|_| ())
}

// ───────────────────────── discos ─────────────────────────

/// (dispositivo, punto de montaje) de las bibliotecas en discos externos. Algunos
/// escritorios no montan solos los ext4, y entonces Steam no ve esos juegos.
fn discos() -> Vec<(String, String)> {
    let Some(t) = dir_steam().and_then(|s| std::fs::read_to_string(s.join("steamapps/libraryfolders.vdf")).ok()) else { return Vec::new() };
    let usuario = home().file_name().map(|u| u.to_string_lossy().into_owned()).unwrap_or_default();
    let mut l: Vec<(String, String)> = steam::rutas_de_bibliotecas(&t)
        .iter()
        .filter_map(|r| {
            let base = [format!("/run/media/{usuario}/"), format!("/media/{usuario}/")].into_iter().find(|b| r.starts_with(b.as_str()))?;
            let nombre = r[base.len()..].split('/').next()?;
            let dev = [format!("/dev/disk/by-uuid/{nombre}"), format!("/dev/disk/by-label/{}", nombre.replace(' ', "\\x20"))];
            Some((dev.into_iter().find(|d| Path::new(d).exists())?, format!("{base}{nombre}")))
        })
        .collect();
    l.sort();
    l.dedup();
    l
}

pub fn discos_de_steam() -> HashSet<String> {
    discos().into_iter().map(|d| d.0).collect()
}

fn montado(punto: &str) -> bool {
    let p = punto.replace(' ', "\\040");
    std::fs::read_to_string("/proc/self/mounts").is_ok_and(|t| t.lines().any(|l| l.split(' ').nth(1) == Some(&p)))
}

pub fn montar_discos(solo: Option<&HashSet<String>>) -> bool {
    if !Ajustes::cargar().montar_discos {
        return false;
    }
    let mut alguno = false;
    for (dev, punto) in discos() {
        if solo.is_some_and(|s| !s.contains(&dev)) || montado(&punto) {
            continue;
        }
        match correr("udisksctl", &["mount", "--no-user-interaction", "-b", &dev]) {
            Ok(t) => {
                decir!("disco de Steam: {t}");
                alguno = true;
            }
            Err(e) => decir!("disco de Steam: {e}"),
        }
    }
    alguno
}

// ───────────────────────── instalación ─────────────────────────

fn dir_unidades() -> PathBuf {
    xdg("XDG_CONFIG_HOME", ".config").join("systemd/user")
}

fn dir_apps() -> PathBuf {
    xdg("XDG_DATA_HOME", ".local/share").join("applications")
}

pub fn exe_instalado() -> PathBuf {
    home().join(".local/bin/caldera")
}

pub fn ayudante_instalado() -> bool {
    dir_unidades().join(UNIDAD).exists()
}

pub fn ayudante_auto() -> bool {
    salida("systemctl", &["--user", "is-enabled", UNIDAD]).as_deref() == Some("enabled")
}

pub fn instalar() -> Result<String, String> {
    super::copiar_programa(&exe_instalado())?;
    let _ = super::activar_cdp();
    let escribir = |p: PathBuf, t: &str| -> Result<(), String> {
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        std::fs::write(&p, t).map_err(|e| format!("{}: {e}", p.display()))
    };
    escribir(
        dir_unidades().join(UNIDAD),
        "[Unit]\nDescription=Caldera: ayudante de la PC para la Switch\n\n[Service]\nExecStart=%h/.local/bin/caldera ayudante\nRestart=on-failure\nRestartSec=3\n\n[Install]\nWantedBy=default.target\n",
    )?;
    let icono = dir_datos().join("caldera.png");
    let _ = std::fs::create_dir_all(dir_datos());
    let i = crate::icono();
    if let Some(b) = image::RgbaImage::from_raw(i.width, i.height, i.rgba) {
        let _ = b.save(&icono);
    }
    escribir(
        dir_apps().join("caldera-pc.desktop"),
        &format!(
            "[Desktop Entry]\nType=Application\nName=Caldera\nComment=Jugar en la Switch desde esta PC\nExec=\"{}\"\nIcon={}\nCategories=Game;Settings;\nStartupWMClass=caldera-pc\n",
            exe_instalado().display(),
            icono.display()
        ),
    )?;
    correr("systemctl", &["--user", "daemon-reload"])?;
    correr("systemctl", &["--user", "enable", UNIDAD])?;
    correr("systemctl", &["--user", "restart", UNIDAD])?;
    Ok("Ayudante instalado y encendido".into())
}

pub fn desinstalar() -> Result<String, String> {
    let _ = correr("systemctl", &["--user", "disable", "--now", UNIDAD]);
    for p in [dir_unidades().join(UNIDAD), dir_apps().join("caldera-pc.desktop"), exe_instalado()] {
        let _ = std::fs::remove_file(p);
    }
    let _ = correr("systemctl", &["--user", "daemon-reload"]);
    Ok(format!("Caldera desinstalada. Tus ajustes siguen en {}", dir_config().display()))
}

pub fn reiniciar_ayudante() -> Result<String, String> {
    correr("systemctl", &["--user", "restart", UNIDAD]).map(|_| "Ayudante reiniciado".into())
}

pub fn ayudante_al_iniciar(si: bool) -> Result<String, String> {
    correr("systemctl", &["--user", if si { "enable" } else { "disable" }, UNIDAD]).map(|_| "El ayudante arranca solo".into())
}

pub fn abrir(ruta: &Path) {
    let _ = orden("xdg-open").arg(ruta).spawn();
}
