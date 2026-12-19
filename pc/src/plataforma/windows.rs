//! Windows: registro, powercfg/netsh y Big Picture.
//!
//! Aquí no hay una pantalla virtual como la de gamescope: el Modo Switch es Steam en Big
//! Picture en el monitor. Con un monitor virtual instalado (p. ej. Virtual Display Driver) y
//! la opción activada, ese monitor pasa a ser el principal mientras se juega.

use super::{Red, correr, orden, salida};
use crate::ajustes::Ajustes;
use crate::{decir, steam};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE, LUID};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::NetworkManagement::IpHelper::*;
use windows_sys::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN};
use windows_sys::Win32::Security::*;
use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
use windows_sys::Win32::System::Power::*;
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::System::SystemInformation::GetLocalTime;
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::{SW_HIDE, SW_SHOWNORMAL};

const ARRANQUE: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const REGLA: &str = "Caldera";

static MODO: AtomicBool = AtomicBool::new(false);

pub(super) fn w(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

pub(super) fn de_w(b: &[u16]) -> String {
    String::from_utf16_lossy(&b[..b.iter().position(|&c| c == 0).unwrap_or(b.len())])
}

// ───────────────────────── carpetas ─────────────────────────

fn carpeta(var: &str) -> PathBuf {
    std::env::var_os(var).map(PathBuf::from).unwrap_or_else(std::env::temp_dir)
}
pub fn dir_config() -> PathBuf {
    carpeta("APPDATA").join("Caldera")
}
pub fn dir_estado() -> PathBuf {
    carpeta("LOCALAPPDATA").join(r"Caldera\registro")
}
pub fn dir_cache() -> PathBuf {
    carpeta("LOCALAPPDATA").join(r"Caldera\cache")
}
pub fn dir_datos() -> PathBuf {
    carpeta("LOCALAPPDATA").join("Caldera")
}
pub fn archivo_mangohud() -> PathBuf {
    dir_config().join("mangohud.conf") // no se usa: hay_mangohud() es false
}

pub fn dir_steam() -> Option<PathBuf> {
    leer_registro(r"Software\Valve\Steam", "SteamPath")
        .map(|p| PathBuf::from(p.replace('/', "\\")))
        .into_iter()
        .chain([carpeta("ProgramFiles(x86)").join("Steam")])
        .find(|d| d.join("steam.exe").is_file())
}

pub fn hora() -> String {
    // SAFETY: GetLocalTime solo escribe la estructura que recibe.
    let t = unsafe {
        let mut t = std::mem::zeroed();
        GetLocalTime(&mut t);
        t
    };
    format!("{:02}:{:02}:{:02}", t.wHour, t.wMinute, t.wSecond)
}

/// En Windows la fecha de creación no sirve (NTFS la repite al recrear un archivo):
/// la rotación se nota porque el archivo se achica.
pub fn identidad(_: &std::fs::Metadata) -> u64 {
    0
}

pub fn exe_propio() -> PathBuf {
    std::env::current_exe().unwrap_or_else(|_| "caldera.exe".into())
}

pub fn hay_mangohud() -> bool {
    false
}

// ───────────────────────── registro de Windows ─────────────────────────

fn leer_registro(clave: &str, valor: &str) -> Option<String> {
    let mut b = [0u16; 1024];
    let mut n = std::mem::size_of_val(&b) as u32;
    // SAFETY: `n` es el tamaño real de `b` en bytes y las cadenas terminan en cero.
    let r = unsafe { RegGetValueW(HKEY_CURRENT_USER, w(clave).as_ptr(), w(valor).as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), b.as_mut_ptr().cast(), &mut n) };
    (r == 0).then(|| de_w(&b))
}

fn escribir_registro(clave: &str, valor: &str, texto: Option<&str>) -> Result<(), String> {
    let (clave, valor) = (w(clave), w(valor));
    // SAFETY: cadenas terminadas en cero; el tamaño va en bytes e incluye el cero final.
    let r = unsafe {
        match texto {
            Some(t) => {
                let t = w(t);
                RegSetKeyValueW(HKEY_CURRENT_USER, clave.as_ptr(), valor.as_ptr(), REG_SZ, t.as_ptr().cast(), (t.len() * 2) as u32)
            }
            None => RegDeleteKeyValueW(HKEY_CURRENT_USER, clave.as_ptr(), valor.as_ptr()),
        }
    };
    if r == 0 || (texto.is_none() && r == 2) { Ok(()) } else { Err(format!("registro de Windows: error {r}")) }
}

/// Pide permiso de administrador (aviso de Windows) y corre algo.
fn como_admin(programa: &str, args: &str) -> Result<(), String> {
    // SAFETY: cadenas terminadas en cero; los demás punteros pueden ser nulos.
    let r = unsafe { ShellExecuteW(std::ptr::null_mut(), w("runas").as_ptr(), w(programa).as_ptr(), w(args).as_ptr(), std::ptr::null(), SW_HIDE) };
    if r as isize > 32 { Ok(()) } else { Err("Windows no dio permiso".into()) }
}

pub fn abrir(ruta: &Path) {
    // SAFETY: igual que arriba.
    unsafe { ShellExecuteW(std::ptr::null_mut(), w("open").as_ptr(), w(&ruta.to_string_lossy()).as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL) };
}

// ───────────────────────── red ─────────────────────────

pub fn red() -> Red {
    red_hacia(None)
}

/// La red por donde se llega a esa dirección: con cable y WiFi a la vez, la de la Switch no
/// siempre es la que Windows usa para internet.
pub fn red_hacia(destino: Option<std::net::Ipv4Addr>) -> Red {
    leer_red(destino.unwrap_or([1, 1, 1, 1].into())).unwrap_or_default()
}

fn leer_red(destino: std::net::Ipv4Addr) -> Option<Red> {
    let mut indice = 0u32;
    let mut n = 32 * 1024u32;
    let mut b = vec![0u64; n as usize / 8]; // u64 para que quede alineado
    // SAFETY: `b` está alineado y mide `n` bytes; la lista que devuelve Windows apunta dentro
    // de `b`, que vive hasta el final, y cada puntero se comprueba antes de usarlo.
    unsafe {
        if GetBestInterface(u32::from_ne_bytes(destino.octets()), &mut indice) != 0 {
            return None;
        }
        let banderas = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
        let mut r = GetAdaptersAddresses(AF_INET as u32, banderas, std::ptr::null(), b.as_mut_ptr().cast(), &mut n);
        if r == 111 {
            b = vec![0u64; n as usize / 8 + 1];
            r = GetAdaptersAddresses(AF_INET as u32, banderas, std::ptr::null(), b.as_mut_ptr().cast(), &mut n);
        }
        if r != 0 {
            return None;
        }
        let mut p = b.as_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        while !p.is_null() {
            let a = &*p;
            if a.Anonymous1.Anonymous.IfIndex != indice {
                p = a.Next;
                continue;
            }
            let texto = |s: *const u16| {
                let mut l = 0;
                while !s.is_null() && *s.add(l) != 0 {
                    l += 1;
                }
                if l == 0 { String::new() } else { String::from_utf16_lossy(std::slice::from_raw_parts(s, l)) }
            };
            let mac = a.PhysicalAddress[..(a.PhysicalAddressLength as usize).min(8)].iter().map(|x| format!("{x:02x}")).collect::<Vec<_>>().join(":");
            let u = a.FirstUnicastAddress;
            if u.is_null() || (*u).Address.lpSockaddr.is_null() {
                return None;
            }
            let ip = (*(*u).Address.lpSockaddr.cast::<SOCKADDR_IN>()).sin_addr.S_un.S_addr.to_ne_bytes();
            return Some(Red {
                dev: texto(a.Description),
                conexion: texto(a.FriendlyName),
                wifi: a.IfType == 71,
                mac,
                ip: std::net::Ipv4Addr::from(ip).to_string(),
                broadcast: difusion(ip.into(), (*u).OnLinkPrefixLength).to_string(),
            });
        }
    }
    None
}

fn difusion(ip: std::net::Ipv4Addr, prefijo: u8) -> std::net::Ipv4Addr {
    (u32::from(ip) | u32::MAX.checked_shr(prefijo as u32).unwrap_or(0)).into()
}

/// ¿El adaptador de red puede despertar la PC? (WiFi o cable)
pub fn wowlan(r: &Red) -> Option<bool> {
    if r.dev.is_empty() {
        return None;
    }
    let puede = salida("powercfg", &["/devicequery", "wake_programmable"])?;
    if !puede.lines().any(|l| l.trim() == r.dev) {
        return None;
    }
    Some(salida("powercfg", &["/devicequery", "wake_armed"])?.lines().any(|l| l.trim() == r.dev))
}

pub fn wowlan_activar(r: &Red, si: bool) -> Result<String, String> {
    if r.dev.is_empty() {
        return Err("No hay una conexión de red activa".into());
    }
    como_admin("powercfg.exe", &format!("{} \"{}\"", if si { "/deviceenablewake" } else { "/devicedisablewake" }, r.dev.replace('"', "")))?;
    Ok("Listo si aceptaste el aviso de Windows".into())
}

pub fn cortafuegos() -> Option<bool> {
    // El código de salida no depende del idioma de Windows.
    Some(orden("netsh").args(["advfirewall", "firewall", "show", "rule", &format!("name={REGLA}")]).output().ok()?.status.success())
}

pub fn cortafuegos_abrir() -> Result<String, String> {
    como_admin(
        "netsh.exe",
        &format!("advfirewall firewall add rule name={REGLA} dir=in action=allow protocol=TCP localport={} remoteip=localsubnet profile=any", crate::ayudante::PUERTO),
    )?;
    Ok("Listo si aceptaste el aviso de Windows".into())
}

// ───────────────────────── Steam y Modo Switch ─────────────────────────

pub fn steam_abierto() -> bool {
    // SAFETY: dwSize se llena antes de usar la estructura y el handle se cierra siempre.
    unsafe {
        let h = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if h == INVALID_HANDLE_VALUE {
            return false;
        }
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut hay = false;
        let mut sigue = Process32FirstW(h, &mut e) != 0;
        while sigue && !hay {
            hay = de_w(&e.szExeFile).eq_ignore_ascii_case("steam.exe");
            sigue = Process32NextW(h, &mut e) != 0;
        }
        CloseHandle(h);
        hay
    }
}

fn steam_exe(args: &[&str]) -> Result<(), String> {
    let exe = dir_steam().ok_or("No encuentro Steam en esta PC")?.join("steam.exe");
    orden(&exe.to_string_lossy()).args(args).spawn().map(|_| ()).map_err(|e| format!("Steam: {e}"))
}

fn esperar(segundos: u64, listo: impl Fn() -> bool) -> bool {
    let fin = Instant::now() + Duration::from_secs(segundos);
    while Instant::now() < fin {
        if listo() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    listo()
}

pub fn modo_activo() -> bool {
    MODO.load(Ordering::SeqCst) && steam_abierto()
}

pub fn modo_listo() -> bool {
    modo_activo() && steam::en_big_picture()
}

pub fn modo_iniciar() -> Result<(), String> {
    let _ = super::activar_cdp();
    if Ajustes::cargar().pantalla.monitor_virtual
        && let Err(e) = monitor_virtual_principal()
    {
        decir!("monitor virtual: {e}");
    }
    let responde = || steam::puerto_abierto(steam::PUERTO_CDP);
    if steam_abierto() && esperar(30, responde) {
        steam_exe(&["steam://open/bigpicture"])?;
    } else {
        if steam_abierto() {
            // Se abrió antes de activar el canal de órdenes: hay que reiniciarlo una vez.
            steam_exe(&["-shutdown"])?;
            if !esperar(60, || !steam_abierto()) {
                return Err("Steam no se cerró".into());
            }
        }
        steam_exe(&["-gamepadui"])?;
        esperar(30, steam_abierto);
    }
    MODO.store(true, Ordering::SeqCst);
    Ok(())
}

/// Cuando ya no se usa Caldera: sale de Big Picture y devuelve el monitor.
pub fn modo_descansar() {
    if MODO.swap(false, Ordering::SeqCst) && steam_abierto() {
        let _ = steam_exe(&["steam://close/bigpicture"]);
    }
    restaurar_monitores();
}

pub fn modo_normal() -> Result<String, String> {
    modo_descansar();
    Ok("Steam volvió al escritorio".into())
}

/// Si la vez pasada se cortó a medias, devuelve los monitores a su lugar.
pub fn al_arrancar() {
    restaurar_monitores();
    quitar_cortina_vieja();
    super::cortina::arrancar();
}

/// Antes la cortina era un programa aparte (cortina.exe) que arrancaba con Windows.
fn quitar_cortina_vieja() {
    let _ = escribir_registro(ARRANQUE, "CalderaCortina", None);
    let vieja = dir_datos().join("cortina.exe");
    if vieja.is_file() {
        let _ = correr("taskkill", &["/IM", "cortina.exe", "/F"]);
        std::thread::sleep(Duration::from_millis(500)); // que Windows suelte el .exe
        let _ = std::fs::remove_file(vieja);
    }
}

pub fn hay_nvidia() -> bool {
    monitores().iter().any(|m| m.tarjeta.to_uppercase().contains("NVIDIA"))
}

// ───────────────────────── monitor virtual (experimental) ─────────────────────────

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct Monitor {
    nombre: String,
    tarjeta: String,
    x: i32,
    y: i32,
}

fn monitores() -> Vec<Monitor> {
    let mut l = Vec::new();
    for i in 0.. {
        // SAFETY: `cb` y `dmSize` llevan el tamaño real de cada estructura.
        unsafe {
            let mut d: DISPLAY_DEVICEW = std::mem::zeroed();
            d.cb = std::mem::size_of::<DISPLAY_DEVICEW>() as u32;
            if EnumDisplayDevicesW(std::ptr::null(), i, &mut d, 0) == 0 {
                break;
            }
            if d.StateFlags & DISPLAY_DEVICE_ATTACHED_TO_DESKTOP == 0 {
                continue;
            }
            let mut m: DEVMODEW = std::mem::zeroed();
            m.dmSize = std::mem::size_of::<DEVMODEW>() as u16;
            if EnumDisplaySettingsW(d.DeviceName.as_ptr(), ENUM_CURRENT_SETTINGS, &mut m) != 0 {
                let p = m.Anonymous1.Anonymous2.dmPosition;
                l.push(Monitor { nombre: de_w(&d.DeviceName), tarjeta: de_w(&d.DeviceString), x: p.x, y: p.y });
            }
        }
    }
    l
}

fn es_virtual(m: &Monitor) -> bool {
    let t = m.tarjeta.to_lowercase();
    ["virtual display", "mttvdd", "iddsample", "indirect display", "parsec virtual"].iter().any(|n| t.contains(n))
}

pub fn hay_monitor_virtual() -> bool {
    monitores().iter().any(es_virtual)
}

fn archivo_monitores() -> PathBuf {
    dir_estado().join("monitores.json")
}

/// Coloca los monitores; el que queda en (0,0) es el principal.
fn colocar(l: &[Monitor], medida: Option<(u32, u32, u32)>) -> Result<(), String> {
    for m in l {
        let principal = m.x == 0 && m.y == 0;
        // SAFETY: estructuras con su tamaño real; los nombres terminan en cero.
        let r = unsafe {
            let mut d: DEVMODEW = std::mem::zeroed();
            d.dmSize = std::mem::size_of::<DEVMODEW>() as u16;
            d.dmFields = DM_POSITION;
            d.Anonymous1.Anonymous2.dmPosition.x = m.x;
            d.Anonymous1.Anonymous2.dmPosition.y = m.y;
            if let (Some((ancho, alto, hz)), true) = (medida, es_virtual(m)) {
                d.dmFields |= DM_PELSWIDTH | DM_PELSHEIGHT | DM_DISPLAYFREQUENCY;
                (d.dmPelsWidth, d.dmPelsHeight, d.dmDisplayFrequency) = (ancho, alto, hz);
            }
            let mut b = CDS_UPDATEREGISTRY | CDS_NORESET;
            if principal {
                b |= CDS_SET_PRIMARY;
            }
            let mut r = ChangeDisplaySettingsExW(w(&m.nombre).as_ptr(), &d, std::ptr::null_mut(), b, std::ptr::null());
            if r != DISP_CHANGE_SUCCESSFUL && d.dmFields != DM_POSITION {
                d.dmFields = DM_POSITION; // ese tamaño no existe en el monitor: se deja el que tiene
                r = ChangeDisplaySettingsExW(w(&m.nombre).as_ptr(), &d, std::ptr::null_mut(), b, std::ptr::null());
            }
            r
        };
        if r != DISP_CHANGE_SUCCESSFUL {
            return Err(format!("no pude mover {} (error {r})", m.nombre));
        }
    }
    // SAFETY: con todo nulo aplica lo que quedó anotado arriba.
    unsafe { ChangeDisplaySettingsExW(std::ptr::null(), std::ptr::null(), std::ptr::null_mut(), 0, std::ptr::null()) };
    Ok(())
}

/// Mueve todo para que el monitor virtual quede en (0,0).
fn con_virtual_principal(l: &[Monitor]) -> Option<Vec<Monitor>> {
    let v = l.iter().find(|m| es_virtual(m))?.clone();
    Some(l.iter().cloned().map(|m| Monitor { x: m.x - v.x, y: m.y - v.y, ..m }).collect())
}

fn monitor_virtual_principal() -> Result<(), String> {
    let antes = monitores();
    let despues = con_virtual_principal(&antes).ok_or("no hay ninguno instalado")?;
    if !archivo_monitores().exists() {
        std::fs::create_dir_all(dir_estado()).map_err(|e| e.to_string())?;
        std::fs::write(archivo_monitores(), serde_json::to_string(&antes).unwrap_or_default()).map_err(|e| e.to_string())?;
    }
    let p = Ajustes::cargar().pantalla;
    let r = colocar(&despues, Some((p.ancho, p.alto, p.hz)));
    if r.is_err() {
        restaurar_monitores();
    }
    r
}

fn restaurar_monitores() {
    let Ok(t) = std::fs::read_to_string(archivo_monitores()) else { return };
    let guardados: Vec<Monitor> = serde_json::from_str(&t).unwrap_or_default();
    let hay = monitores();
    let l: Vec<Monitor> = guardados.into_iter().filter(|g| hay.iter().any(|h| h.nombre == g.nombre)).collect();
    // Sin principal (monitor desconectado) es mejor no tocar nada.
    if l.iter().any(|m| m.x == 0 && m.y == 0)
        && let Err(e) = colocar(&l, None)
    {
        decir!("monitores: {e}");
        return;
    }
    let _ = std::fs::remove_file(archivo_monitores());
}

// ───────────────────────── energía ─────────────────────────

/// Frena la suspensión mientras existe. Es por hilo: se crea y suelta en el mismo.
pub struct Despierta(());

impl Despierta {
    pub fn nueva() -> Self {
        // SAFETY: solo cambia el estado de energía de este hilo.
        unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED) };
        Self(())
    }
    pub fn vive(&mut self) -> bool {
        true
    }
}

impl Drop for Despierta {
    fn drop(&mut self) {
        // SAFETY: igual que arriba.
        unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
    }
}

pub fn suspender() -> Result<(), String> {
    // SAFETY: el token se cierra siempre; las estructuras viven durante las llamadas.
    unsafe {
        let mut token: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut token) != 0 {
            let mut id: LUID = std::mem::zeroed();
            if LookupPrivilegeValueW(std::ptr::null(), w("SeShutdownPrivilege").as_ptr(), &mut id) != 0 {
                let p = TOKEN_PRIVILEGES { PrivilegeCount: 1, Privileges: [LUID_AND_ATTRIBUTES { Luid: id, Attributes: SE_PRIVILEGE_ENABLED }] };
                AdjustTokenPrivileges(token, 0, &p, 0, std::ptr::null_mut(), std::ptr::null_mut());
            }
            CloseHandle(token);
        }
        if SetSuspendState(false, false, false) { Ok(()) } else { Err(std::io::Error::last_os_error().to_string()) }
    }
}

// ───────────────────────── discos ─────────────────────────
// Windows los monta solo.

pub fn discos_de_steam() -> HashSet<String> {
    HashSet::new()
}

pub fn montar_discos(_: Option<&HashSet<String>>) -> bool {
    false
}

// ───────────────────────── instalación ─────────────────────────

pub fn exe_instalado() -> PathBuf {
    dir_datos().join("caldera.exe")
}

pub fn ayudante_instalado() -> bool {
    exe_instalado().is_file()
}

pub fn ayudante_auto() -> bool {
    leer_registro(ARRANQUE, "Caldera").is_some()
}

pub fn ayudante_al_iniciar(si: bool) -> Result<String, String> {
    let o = format!("\"{}\" ayudante", exe_instalado().display());
    escribir_registro(ARRANQUE, "Caldera", si.then_some(o.as_str()))?;
    Ok("El ayudante arranca solo".into())
}

fn parar_ayudante() {
    if crate::sistema::ayudante("POST", "/api/salir").is_ok() {
        esperar(5, || !steam::puerto_abierto(crate::ayudante::PUERTO));
        std::thread::sleep(Duration::from_millis(500)); // que Windows suelte el .exe
    }
}

pub fn reiniciar_ayudante() -> Result<String, String> {
    parar_ayudante();
    orden(&exe_instalado().to_string_lossy()).arg("ayudante").spawn().map_err(|e| e.to_string())?;
    Ok("Ayudante encendido".into())
}

fn acceso_directo() -> PathBuf {
    carpeta("APPDATA").join(r"Microsoft\Windows\Start Menu\Programs\Caldera.lnk")
}

pub fn instalar() -> Result<String, String> {
    parar_ayudante();
    super::copiar_programa(&exe_instalado())?;
    let _ = super::activar_cdp();
    ayudante_al_iniciar(true)?;
    let c = |p: PathBuf| p.to_string_lossy().replace('\'', "''");
    let _ = correr(
        "powershell",
        &[
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            &format!("$s=(New-Object -ComObject WScript.Shell).CreateShortcut('{}');$s.TargetPath='{}';$s.Save()", c(acceso_directo()), c(exe_instalado())),
        ],
    );
    if cortafuegos() == Some(false) {
        let _ = cortafuegos_abrir();
    }
    reiniciar_ayudante()?;
    Ok("Ayudante instalado y encendido".into())
}

pub fn desinstalar() -> Result<String, String> {
    parar_ayudante();
    ayudante_al_iniciar(false)?;
    let _ = std::fs::remove_file(acceso_directo());
    let resto = match std::fs::remove_file(exe_instalado()) {
        Ok(()) => String::new(),
        Err(_) => format!(" Borrá {} cuando cierres esta ventana.", exe_instalado().display()),
    };
    Ok(format!("Caldera desinstalada. Tus ajustes siguen en {}.{resto}", dir_config().display()))
}

/// Con ventanas no hay consola; si se abrió desde una, se escribe en ella.
pub fn usar_consola() {
    use windows_sys::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
    // SAFETY: si no hay consola que adoptar, falla sin más.
    unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
}

/// Unidades donde puede estar la microSD de la Switch.
pub fn unidades() -> Vec<PathBuf> {
    use windows_sys::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
    // SAFETY: consultas sin punteros, salvo la cadena terminada en cero.
    let bits = unsafe { GetLogicalDrives() };
    (2..26u8)
        .filter(|i| bits & (1 << i) != 0)
        .map(|i| format!("{}:\\", (b'A' + i) as char))
        .filter(|r| unsafe { GetDriveTypeW(w(r).as_ptr()) } == 2) // DRIVE_REMOVABLE
        .map(PathBuf::from)
        .collect()
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn difusion_de_la_red() {
        assert_eq!(difusion([192, 168, 1, 5].into(), 24).to_string(), "192.168.1.255");
        assert_eq!(difusion([10, 4, 5, 6].into(), 22).to_string(), "10.4.7.255");
        assert_eq!(difusion([10, 4, 5, 6].into(), 32).to_string(), "10.4.5.6");
    }

    #[test]
    fn el_virtual_pasa_a_principal() {
        let m = |n: &str, t: &str, x| Monitor { nombre: n.into(), tarjeta: t.into(), x, y: 0 };
        let l = [m("A", "NVIDIA GeForce", 0), m("B", "Virtual Display Driver", 1920)];
        let r = con_virtual_principal(&l).unwrap();
        assert_eq!((r[0].x, r[1].x), (-1920, 0));
        assert!(con_virtual_principal(&l[..1]).is_none());
    }

    #[test]
    fn registro_ida_y_vuelta() {
        let k = r"Software\CalderaPrueba";
        escribir_registro(k, "x", Some("hola ñ")).unwrap();
        assert_eq!(leer_registro(k, "x").as_deref(), Some("hola ñ"));
        escribir_registro(k, "x", None).unwrap();
        assert_eq!(leer_registro(k, "x"), None);
    }

    #[test]
    fn consultas_no_fallan() {
        println!("{:?} {:?} steam={} {:?}", red(), monitores(), steam_abierto(), unidades());
    }
}
