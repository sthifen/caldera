//! El ayudante: corre siempre en la PC y atiende a la Switch por HTTP (puerto 8796).
//!
//!   GET  /api/library            biblioteca en TSV: appid, instalado, última vez, minutos, nombre
//!   GET  /art/<appid>/cover.jpg  portada vertical reducida (240x360)
//!   GET  /art/<appid>/hero.jpg   fondo reducido (640x360)
//!   GET  /api/info               MAC e IP de la PC (para despertarla)
//!   GET  /api/settings           ajustes de transmisión para la Switch (rev=0: no sincronizar)
//!   GET  /api/config             ajustes de la PC para la pantalla de Ajustes de la Switch
//!   POST /api/config?k=v&…       los cambia y devuelve /api/config
//!   POST /api/install/<appid>    pide a Steam que instale el juego
//!   POST /api/ir/<destino>       lleva Big Picture a inicio, biblioteca, descargas o ajustes
//!   POST /api/stop               cierra los juegos abiertos
//!   POST /api/fps                prende o apaga el contador de FPS
//!   POST /api/modo-switch        reinicia el Modo Switch
//!   POST /api/suspend            suspende la PC
//!   GET  /api/status             estado para la ventana de la PC
//! Solo desde la propia PC: POST /api/reload, /api/modo-normal y /api/salir.
//!
//! Además: prepara Steam al abrir Caldera, cierra el juego si la Switch se va y no vuelve,
//! monta los discos con bibliotecas y no deja que la PC se duerma mientras se juega.
//!
//! Solo contesta a la red local, y nunca a páginas web (pedidos con Origin o Sec-Fetch-*).

use crate::ajustes::Ajustes;
use crate::{decir, fps, plataforma, steam};
use std::collections::{HashMap, HashSet};
use std::io::{Read, Seek, SeekFrom, Write};
use std::net::{IpAddr, Ipv4Addr, TcpListener, TcpStream};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const PUERTO: u16 = 8796;
const TOPE_PREPARAR: Duration = Duration::from_secs(240);

static PREPARANDO: AtomicBool = AtomicBool::new(false);
static FALLO: AtomicU64 = AtomicU64::new(0);
static SESION: AtomicBool = AtomicBool::new(false);
static CONTACTO: AtomicU64 = AtomicU64::new(0);
/// Último pedido de la biblioteca desde la Switch, y desde qué dirección llegó.
static VISTA: AtomicU64 = AtomicU64::new(0);
static SWITCH: Mutex<Option<Ipv4Addr>> = Mutex::new(None);
static AJUSTES: Mutex<()> = Mutex::new(());
static LISTA: Mutex<(u64, Vec<steam::Juego>)> = Mutex::new((0, Vec::new()));

fn ahora() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn dormir(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

fn preparando() -> bool {
    PREPARANDO.load(Ordering::SeqCst)
}

// ───────────────────────── biblioteca ─────────────────────────

fn biblioteca() -> Result<String, String> {
    let guardada = plataforma::dir_cache().join("biblioteca.json");
    let mut g = LISTA.lock().unwrap_or_else(|e| e.into_inner());
    if ahora().saturating_sub(g.0) > 10 {
        let l = if preparando() { Vec::new() } else { steam::biblioteca().unwrap_or_default() };
        if !l.is_empty() {
            let _ = std::fs::create_dir_all(plataforma::dir_cache());
            let _ = std::fs::write(&guardada, serde_json::to_string(&l).unwrap_or_default());
            *g = (ahora(), l);
        } else if g.1.is_empty() {
            // Steam está arrancando: la última lista conocida.
            g.1 = std::fs::read_to_string(&guardada).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        }
    }
    if g.1.is_empty() {
        return Err("Steam todavía no está listo".into());
    }
    Ok(g.1.iter().map(|j| format!("{}\t{}\t{}\t{}\t{}\n", j.0, j.1, j.2, j.3, j.4.replace(['\t', '\n', '\r'], " "))).collect())
}

fn olvidar_lista() {
    LISTA.lock().unwrap_or_else(|e| e.into_inner()).0 = 0;
}

// ───────────────────────── Modo Switch ─────────────────────────

/// Arranca (o reinicia) el Modo Switch y espera a que Steam responda.
fn preparar(motivo: &str) {
    if PREPARANDO.swap(true, Ordering::SeqCst) {
        return;
    }
    decir!("preparando el Modo Switch: {motivo}");
    std::thread::spawn(|| {
        let inicio = Instant::now();
        let mut listo = false;
        montar_discos(None);
        match plataforma::modo_iniciar() {
            Ok(()) => {
                dormir(5000); // que el Steam anterior alcance a cerrar
                let va = || plataforma::modo_listo() && steam::biblioteca().is_ok_and(|l| !l.is_empty());
                while inicio.elapsed() < TOPE_PREPARAR && plataforma::modo_activo() {
                    if va() {
                        dormir(3000); // que termine de entrar y acepte Remote Play
                        listo = va();
                        if listo {
                            break;
                        }
                    }
                    dormir(1500);
                }
            }
            Err(e) => decir!("no pude preparar el Modo Switch: {e}"),
        }
        if listo {
            steam::saltar_shaders();
        }
        decir!("{}", if listo { "Modo Switch listo" } else { "el Modo Switch no terminó de arrancar" });
        olvidar_lista();
        FALLO.store(if listo { 0 } else { ahora() }, Ordering::SeqCst);
        PREPARANDO.store(false, Ordering::SeqCst);
    });
}

/// Al abrir Caldera en la Switch. No toca nada si hay un juego abierto o un stream.
fn asegurar_modo_switch() {
    if preparando() {
        return;
    }
    if plataforma::modo_activo() {
        steam::saltar_shaders();
        return;
    }
    if !Ajustes::cargar().auto_modo_switch || SESION.load(Ordering::SeqCst) || ahora().saturating_sub(FALLO.load(Ordering::SeqCst)) < 120 {
        return;
    }
    if plataforma::steam_abierto() && steam::juegos_abiertos().is_ok_and(|l| !l.is_empty()) {
        return; // alguien está jugando en la PC
    }
    preparar("la Switch abrió Caldera");
}

/// Mientras haya stream, o Caldera esté abierta en la Switch, la PC no se duerme.
fn vigia_sueno() {
    let mut despierta = None;
    loop {
        let quiere = SESION.load(Ordering::SeqCst) || preparando() || ahora() < CONTACTO.load(Ordering::SeqCst);
        if quiere && despierta.as_mut().is_none_or(|d: &mut plataforma::Despierta| !d.vive()) {
            despierta = Some(plataforma::Despierta::nueva());
            decir!("la PC no se dormirá mientras juegas");
        } else if !quiere && despierta.take().is_some() {
            decir!("la PC ya puede dormirse");
            plataforma::modo_descansar();
        }
        dormir(2000);
    }
}

// ───────────────────────── discos ─────────────────────────

fn montar_discos(solo: Option<&HashSet<String>>) {
    if Ajustes::cargar().montar_discos && plataforma::montar_discos(solo) && plataforma::steam_abierto() {
        steam::refrescar_discos(); // Steam ve la biblioteca sin reiniciarlo
        olvidar_lista();
    }
}

/// Monta cada disco cuando aparece; si alguien lo desmonta, no insiste.
fn vigia_discos() {
    let mut vistos = HashSet::new();
    loop {
        let hay = plataforma::discos_de_steam();
        let nuevos: HashSet<String> = hay.difference(&vistos).cloned().collect();
        if !nuevos.is_empty() {
            montar_discos(Some(&nuevos));
        }
        vistos = hay;
        dormir(5000);
    }
}

// ───────────────────────── sesión de Remote Play ─────────────────────────

// "Session state A -> B" de console_log.txt. OJO: ">>> Stopped desktop stream" de
// streaming_log.txt NO es una desconexión: también sale al pasar del escritorio al juego.
fn estado_de(linea: &str) -> Option<&str> {
    let (_, r) = linea.split_once("Session state ")?;
    r.split_once(" -> ")?.1.split_whitespace().next()
}

/// Si el ayudante arranca con un stream ya abierto, lo sabe por el final del registro.
fn sesion_inicial(log: &std::path::Path) -> bool {
    let leer = || -> std::io::Result<Vec<u8>> {
        let mut f = std::fs::File::open(log)?;
        let n = f.metadata()?.len();
        f.seek(SeekFrom::Start(n.saturating_sub(2_000_000)))?;
        let mut b = Vec::new();
        f.read_to_end(&mut b)?;
        Ok(b)
    };
    plataforma::steam_abierto()
        && leer().is_ok_and(|b| String::from_utf8_lossy(&b).lines().rev().find_map(estado_de) == Some("Streaming"))
}

/// Lee lo nuevo de un archivo que crece, aunque Steam lo reemplace. No lo deja abierto:
/// en Windows eso le impediría a Steam rotarlo.
struct Cola {
    ruta: std::path::PathBuf,
    id: u64,
    pos: u64,
    resto: Vec<u8>,
}

impl Cola {
    fn nueva(ruta: std::path::PathBuf) -> Self {
        let m = ruta.metadata().ok();
        Self { id: m.as_ref().map_or(0, plataforma::identidad), pos: m.map_or(0, |m| m.len()), ruta, resto: Vec::new() }
    }

    fn lineas(&mut self) -> Vec<String> {
        let Ok(mut f) = std::fs::File::open(&self.ruta) else { return Vec::new() };
        let Ok(m) = f.metadata() else { return Vec::new() };
        let id = plataforma::identidad(&m);
        if id != self.id || m.len() < self.pos {
            (self.id, self.pos) = (id, 0);
            self.resto.clear();
        }
        if m.len() == self.pos || f.seek(SeekFrom::Start(self.pos)).is_err() {
            return Vec::new();
        }
        self.pos += f.read_to_end(&mut self.resto).unwrap_or(0) as u64;
        let Some(fin) = self.resto.iter().rposition(|&b| b == b'\n') else { return Vec::new() };
        let cola = self.resto.split_off(fin + 1);
        let listo = std::mem::replace(&mut self.resto, cola);
        String::from_utf8_lossy(&listo).lines().map(str::to_string).collect()
    }
}

/// La red que comparte la PC con la Switch.
fn red() -> plataforma::Red {
    plataforma::red_hacia(*SWITCH.lock().unwrap_or_else(|e| e.into_inner()))
}

/// Windows: tapar el monitor mientras se juega, o mientras Caldera está abierta en la Switch
/// con Steam en Big Picture (pregunta cada 20 s). Con un monitor virtual no hace falta.
#[cfg(windows)]
fn tapar() -> bool {
    let sesion = SESION.load(Ordering::SeqCst);
    let vista = ahora().saturating_sub(VISTA.load(Ordering::SeqCst)) < 45;
    if !(sesion || vista && (preparando() || plataforma::modo_activo())) {
        return false;
    }
    let p = Ajustes::cargar().pantalla;
    p.cortina && !(p.monitor_virtual && plataforma::hay_monitor_virtual())
}
/// En Linux el juego nunca sale en el monitor.
#[cfg(not(windows))]
fn tapar() -> bool {
    false
}

fn vigia_sesion(mut cola: Cola) {
    let mut cerrar_en: Option<Instant> = None;
    loop {
        for l in cola.lineas() {
            match estado_de(&l) {
                Some("Streaming") => {
                    SESION.store(true, Ordering::SeqCst);
                    decir!("{}", if cerrar_en.take().is_some() { "la Switch volvió, no cierro nada" } else { "la Switch se conectó" });
                }
                Some("Idle") if SESION.swap(false, Ordering::SeqCst) => {
                    let a = Ajustes::cargar();
                    if a.cerrar_al_salir {
                        let g = a.gracia.max(5);
                        decir!("la Switch se desconectó; cierro el juego en {g}s si no vuelve");
                        cerrar_en = Some(Instant::now() + Duration::from_secs(g as u64));
                    } else {
                        decir!("la Switch se desconectó (cerrar al salir está apagado)");
                    }
                }
                _ => {}
            }
        }
        plataforma::cortina(tapar());
        if cerrar_en.is_some_and(|t| Instant::now() >= t) {
            cerrar_en = None;
            match steam::cerrar_juegos() {
                Ok(0) => decir!("no había juegos abiertos"),
                Ok(_) => {}
                Err(e) => decir!("no pude cerrar: {e}"),
            }
        }
        dormir(500);
    }
}

// ───────────────────────── ajustes ─────────────────────────

fn texto_ajustes() -> String {
    let a = Ajustes::cargar();
    if !a.sincronizar {
        return "rev=0\n".into();
    }
    format!("rev={}\nquality={}\nbitrate={}\nfec={}\nresolution={}\n", a.rev, a.calidad, a.bitrate, a.fec as u8, a.resolucion)
}

fn texto_config() -> String {
    let a = Ajustes::cargar();
    let w = plataforma::wowlan(&red()).map_or(-1, |w| w as i32);
    format!(
        "close={}\ngrace={}\nwidth={}\nheight={}\nhz={}\nfps={}\nwowlan={w}\npreparing={}\n",
        a.cerrar_al_salir as u8, a.gracia, a.pantalla.ancho, a.pantalla.alto, a.pantalla.hz, fps::encendido() as u8, preparando() as u8
    )
}

fn decodificar(s: &str) -> String {
    let b = s.as_bytes();
    let (mut o, mut i) = (Vec::new(), 0);
    while i < b.len() {
        let hex = (b[i] == b'%').then(|| b.get(i + 1..i + 3)).flatten().and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok());
        o.push(hex.unwrap_or(if b[i] == b'+' { b' ' } else { b[i] }));
        i += if hex.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&o).into_owned()
}

fn entero(q: &HashMap<String, String>, k: &str, min: i64, max: i64) -> Result<Option<i64>, String> {
    q.get(k).map(|v| v.parse::<i64>().map(|n| n.clamp(min, max)).map_err(|_| format!("{k} no es un número"))).transpose()
}

fn aplicar(a: &mut Ajustes, q: &HashMap<String, String>) -> Result<(), String> {
    if let Some(v) = q.get("cerrar") {
        a.cerrar_al_salir = v == "1";
    }
    if let Some(v) = entero(q, "gracia", 5, 600)? {
        a.gracia = v as u32;
    }
    if let (Some(w), Some(h)) = (entero(q, "ancho", 640, 3840)?, entero(q, "alto", 360, 2160)?) {
        (a.pantalla.ancho, a.pantalla.alto) = (w as u32, h as u32);
    }
    if let Some(v) = q.get("hz") {
        a.pantalla.hz = if v == "30" { 30 } else { 60 };
    }
    if let Some(v) = entero(q, "calidad", 0, 2)? {
        a.calidad = v as u32;
    }
    if let Some(v) = entero(q, "bitrate", -1, 500_000)? {
        a.bitrate = v as i32;
    }
    if let Some(v) = q.get("fec") {
        a.fec = v == "1";
    }
    if let Some(v) = entero(q, "resolucion", 0, 2)? {
        a.resolucion = v as u32;
    }
    if let Some(v) = q.get("perfil") {
        a.perfil = v.chars().take(20).collect();
    }
    Ok(())
}

fn cambiar_config(consulta: &str) -> Result<(), String> {
    let q: HashMap<String, String> =
        consulta.split('&').filter_map(|p| p.split_once('=')).map(|(k, v)| (decodificar(k), decodificar(v))).collect();
    {
        let _g = AJUSTES.lock().unwrap_or_else(|e| e.into_inner());
        let antes = Ajustes::cargar();
        let mut a = antes.clone();
        aplicar(&mut a, &q)?;
        if a != antes {
            a.guardar(&antes).map_err(|e| e.to_string())?;
        }
    }
    if let Some(v) = q.get("fps") {
        fps::poner(v == "1")?;
    }
    if let Some(v) = q.get("wowlan") {
        plataforma::wowlan_activar(&red(), v == "1")?;
    }
    let mut cosas: Vec<String> = q.iter().map(|(k, v)| format!("{k}={v}")).collect();
    cosas.sort();
    decir!("ajustes desde la Switch: {}", cosas.join(", "));
    Ok(())
}

// ───────────────────────── HTTP ─────────────────────────

/// Red local: privada, enlace local, la propia PC o una VPN tipo Tailscale (100.64/10).
fn es_local(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(i) => i.is_private() || i.is_loopback() || i.is_link_local() || (i.octets()[0] == 100 && i.octets()[1] & 0xc0 == 64),
        IpAddr::V6(i) => i.is_loopback(),
    }
}

struct Pedido {
    metodo: String,
    ruta: String,
    de_web: bool,
}

fn leer_pedido(s: &mut TcpStream) -> Option<Pedido> {
    let fin = Instant::now() + Duration::from_secs(5);
    let mut b = Vec::new();
    let mut t = [0u8; 2048];
    while !b.windows(4).any(|w| w == b"\r\n\r\n") {
        let n = s.read(&mut t).ok()?;
        if n == 0 || b.len() > 16 * 1024 || Instant::now() > fin {
            return None;
        }
        b.extend_from_slice(&t[..n]);
    }
    let texto = String::from_utf8_lossy(&b);
    let mut l = texto.split("\r\n");
    let mut p = l.next()?.split_whitespace();
    let (metodo, ruta) = (p.next()?.to_string(), p.next()?.to_string());
    let de_web = l.take_while(|c| !c.is_empty()).any(|c| {
        let c = c.to_ascii_lowercase();
        c.starts_with("origin:") || c.starts_with("sec-fetch-") || c.starts_with("referer:")
    });
    Some(Pedido { metodo, ruta, de_web })
}

type Respuesta = (u16, &'static str, Vec<u8>);

fn texto(t: impl Into<String>) -> Respuesta {
    (200, "text/plain; charset=utf-8", t.into().into_bytes())
}

fn nada() -> Respuesta {
    (404, "text/plain; charset=utf-8", Vec::new())
}

fn atender(p: &Pedido, propio: bool) -> Result<Respuesta, String> {
    let (ruta, consulta) = p.ruta.split_once('?').unwrap_or((&p.ruta, ""));
    if p.metodo == "GET" {
        if let Some(r) = ruta.strip_prefix("/art/") {
            let datos = r.strip_suffix(".jpg").and_then(|r| r.split_once('/')).and_then(|(id, tipo)| crate::arte::arte(id.parse().ok()?, tipo));
            return Ok(datos.map_or_else(nada, |d| (200, "image/jpeg", d)));
        }
        return Ok(match ruta {
            "/api/library" => {
                if !propio {
                    VISTA.store(ahora(), Ordering::SeqCst);
                    CONTACTO.store(ahora() + 180, Ordering::SeqCst); // Caldera pregunta cada 20 s
                    asegurar_modo_switch();
                }
                texto(biblioteca()?)
            }
            "/api/settings" => texto(texto_ajustes()),
            "/api/config" => texto(texto_config()),
            "/api/status" => texto(format!(
                "fps={}\nport={PUERTO}\nmodo={}\nstream={}\npreparing={}\nversion={}\n",
                fps::encendido() as u8,
                plataforma::modo_activo() as u8,
                SESION.load(Ordering::SeqCst) as u8,
                preparando() as u8,
                env!("CARGO_PKG_VERSION")
            )),
            "/api/info" => {
                let r = red();
                texto(format!("dev={}\nmac={}\nip={}\nbroadcast={}\n", r.dev, r.mac, r.ip, r.broadcast))
            }
            "/api/ping" => texto("caldera\n"),
            _ => nada(),
        });
    }
    if p.metodo != "POST" {
        return Ok(nada());
    }
    if let Some(id) = ruta.strip_prefix("/api/install/").and_then(|i| i.parse().ok()) {
        return steam::instalar(id).map(|_| texto("ok\n"));
    }
    if let Some(d) = ruta.strip_prefix("/api/ir/").and_then(steam::destino) {
        return steam::ir_a(d).map(|_| texto("ok\n"));
    }
    Ok(match ruta {
        "/api/stop" => texto(format!("{}\n", steam::cerrar_juegos()?)),
        "/api/config" => {
            cambiar_config(consulta)?;
            texto(texto_config())
        }
        "/api/modo-switch" => {
            if propio {
                // Da tiempo a ir por la Switch antes de descansar.
                CONTACTO.fetch_max(ahora() + 600, Ordering::SeqCst);
            }
            preparar(if propio { "pedido desde la PC" } else { "reinicio pedido por la Switch" });
            texto("ok\n")
        }
        "/api/fps" => {
            let on = !fps::encendido();
            fps::poner(on)?;
            decir!("contador FPS {}", if on { "on" } else { "off" });
            texto(if on { "on\n" } else { "off\n" })
        }
        "/api/suspend" => {
            decir!("suspendiendo la PC");
            CONTACTO.store(0, Ordering::SeqCst);
            std::thread::spawn(|| {
                dormir(1500);
                if let Err(e) = plataforma::suspender() {
                    decir!("no pude suspender: {e}");
                }
            });
            texto("ok\n")
        }
        "/api/reload" if propio => {
            fps::poner(fps::encendido())?;
            texto("ok\n")
        }
        "/api/modo-normal" if propio => texto(plataforma::modo_normal()?),
        "/api/salir" if propio => {
            std::thread::spawn(|| {
                dormir(300);
                plataforma::modo_descansar();
                std::process::exit(0);
            });
            texto("ok\n")
        }
        _ => nada(),
    })
}

fn conexion(mut s: TcpStream) {
    let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = s.set_write_timeout(Some(Duration::from_secs(15)));
    let Ok(ip) = s.peer_addr().map(|a| a.ip()) else { return };
    let Some(p) = leer_pedido(&mut s) else { return };
    if let IpAddr::V4(v4) = ip.to_canonical()
        && !v4.is_loopback()
        && es_local(ip)
        && !p.de_web
    {
        *SWITCH.lock().unwrap_or_else(|e| e.into_inner()) = Some(v4);
    }
    let (codigo, tipo, cuerpo) = if !es_local(ip) || p.de_web {
        (403, "text/plain; charset=utf-8", Vec::new())
    } else {
        atender(&p, ip.to_canonical().is_loopback()).unwrap_or_else(|e| {
            decir!("error {} {}: {e}", p.metodo, p.ruta);
            (503, "text/plain; charset=utf-8", e.into_bytes())
        })
    };
    let razon = match codigo {
        200 => "OK",
        403 => "Forbidden",
        404 => "Not Found",
        _ => "Service Unavailable",
    };
    let cabeza = format!("HTTP/1.0 {codigo} {razon}\r\nServer: Caldera\r\nContent-Type: {tipo}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", cuerpo.len());
    let _ = s.write_all(cabeza.as_bytes()).and_then(|_| s.write_all(&cuerpo));
}

pub fn correr() -> Result<(), String> {
    let puerto = std::env::var("CALDERA_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(PUERTO);
    let escucha = TcpListener::bind(("0.0.0.0", puerto)).map_err(|e| format!("no pude usar el puerto {puerto} (¿ya hay un ayudante?): {e}"))?;
    decir!("Caldera {} en el puerto {puerto}", env!("CARGO_PKG_VERSION"));
    plataforma::al_arrancar();
    std::thread::spawn(|| {
        let log = loop {
            if let Some(l) = plataforma::dir_steam().map(|s| s.join("logs/console_log.txt")).filter(|l| l.exists()) {
                break l;
            }
            dormir(2000);
        };
        let cola = Cola::nueva(log.clone());
        SESION.store(sesion_inicial(&log), Ordering::SeqCst);
        vigia_sesion(cola);
    });
    std::thread::spawn(vigia_discos);
    std::thread::spawn(vigia_sueno);
    for s in escucha.incoming() {
        match s {
            Ok(s) => drop(std::thread::Builder::new().spawn(move || conexion(s))),
            Err(_) => dormir(100),
        }
    }
    Ok(())
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn estados() {
        assert_eq!(estado_de("[2026-12-18 15:09:35] Session state StreamStarting -> Streaming"), Some("Streaming"));
        assert_eq!(estado_de("[x] Session state StreamStopping -> Idle\r"), Some("Idle"));
        assert_eq!(estado_de(">>> Stopped desktop stream"), None);
    }

    #[test]
    fn red_local() {
        for (ip, si) in [("192.168.1.5", true), ("10.0.0.2", true), ("127.0.0.1", true), ("100.100.1.1", true), ("8.8.8.8", false), ("::ffff:192.168.0.9", true), ("100.1.1.1", false)] {
            assert_eq!(es_local(ip.parse().unwrap()), si, "{ip}");
        }
    }

    #[test]
    fn config_de_la_switch() {
        let mut a = Ajustes::default();
        let q = |t: &str| t.split('&').map(|p| p.split_once('=').unwrap()).map(|(k, v)| (k.to_string(), v.to_string())).collect();
        aplicar(&mut a, &q("gracia=1&ancho=1920&alto=1080&hz=30&bitrate=-1&fec=0&cerrar=0")).unwrap();
        assert!(a.gracia == 5 && a.pantalla.ancho == 1920 && a.pantalla.hz == 30 && a.bitrate == -1 && !a.fec && !a.cerrar_al_salir);
        assert!(aplicar(&mut a, &q("calidad=x")).is_err());
        assert_eq!(decodificar("a%20b+c%C3%B1%"), "a b cñ%");
    }

    #[test]
    fn cola_sigue_y_rota() {
        let r = std::env::temp_dir().join(format!("caldera-cola-{}", std::process::id()));
        std::fs::write(&r, "viejo\n").unwrap();
        let mut c = Cola::nueva(r.clone());
        let poner = |t: &str| std::fs::OpenOptions::new().append(true).open(&r).unwrap().write_all(t.as_bytes()).unwrap();
        assert!(c.lineas().is_empty());
        poner("uno\ndo");
        assert_eq!(c.lineas(), ["uno"]);
        poner("s\n");
        assert_eq!(c.lineas(), ["dos"]);
        std::fs::write(&r, "n\n").unwrap();
        assert_eq!(c.lineas(), ["n"]);
        let _ = std::fs::remove_file(r);
    }
}
