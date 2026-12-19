//! ajustes.json: lo comparten la ventana, el ayudante y el Modo Switch; por
//! /api/settings y /api/config también la Switch. Sin archivo, valores de fábrica.
//! Las claves que no conocemos se conservan al guardar.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::path::PathBuf;

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Pantalla {
    pub ancho: u32,
    pub alto: u32,
    pub hz: u32,
    pub gpu: String,
    /// Linux: la pantalla del Modo Switch en una ventana del monitor, para ver qué pasa.
    pub visible: bool,
    /// Windows: usar un monitor virtual como principal mientras se juega (experimental).
    pub monitor_virtual: bool,
    /// Windows: poner el monitor en negro mientras se juega en la Switch.
    pub cortina: bool,
    #[serde(flatten)]
    pub otros: Map<String, Value>,
}

impl Default for Pantalla {
    fn default() -> Self {
        Self { ancho: 1280, alto: 720, hz: 60, gpu: "nvidia".into(), visible: false, monitor_virtual: false, cortina: true, otros: Map::new() }
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Fps {
    pub fps: bool,
    pub frametime: bool,
    pub gpu: bool,
    pub cpu: bool,
    pub temp: bool,
    pub ram: bool,
    pub posicion: String,
    pub tamano: u32,
}

impl Default for Fps {
    fn default() -> Self {
        Self {
            fps: true,
            frametime: false,
            gpu: true,
            cpu: true,
            temp: false,
            ram: false,
            posicion: "top-left".into(),
            tamano: 22,
        }
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ajustes {
    /// La Switch toma calidad/bitrate/FEC/resolución de aquí.
    pub sincronizar: bool,
    /// Sube cada vez que cambia algo de la transmisión (la Switch lo compara).
    pub rev: u32,
    pub perfil: String,
    /// 0 equilibrada, 1 rápida, 2 nítida (como NSteamLink).
    pub calidad: u32,
    /// kbps; -1 automático, 0 sin límite.
    pub bitrate: i32,
    pub fec: bool,
    /// 0 automática, 1 720p, 2 1080p.
    pub resolucion: u32,
    pub cerrar_al_salir: bool,
    pub gracia: u32,
    pub pantalla: Pantalla,
    pub fps: Fps,
    pub auto_enviar: bool,
    /// Preparar Steam solo cuando se abre Caldera en la Switch.
    pub auto_modo_switch: bool,
    pub montar_discos: bool,
    pub saltar_shaders: bool,
    #[serde(flatten)]
    pub otros: Map<String, Value>,
}

impl Default for Ajustes {
    fn default() -> Self {
        Self {
            sincronizar: true,
            rev: 1,
            perfil: "auto".into(),
            calidad: 0,
            bitrate: -1,
            fec: true,
            resolucion: 0,
            cerrar_al_salir: true,
            gracia: 45,
            pantalla: Pantalla::default(),
            fps: Fps::default(),
            auto_enviar: true,
            auto_modo_switch: true,
            montar_discos: true,
            saltar_shaders: true,
            otros: Map::new(),
        }
    }
}

pub struct Perfil {
    pub id: &'static str,
    pub nombre: &'static str,
    pub detalle: &'static str,
    pub calidad: u32,
    pub bitrate: i32,
    pub fec: bool,
    pub resolucion: u32,
}

pub const PERFILES: [Perfil; 4] = [
    Perfil {
        id: "auto",
        nombre: "Automático",
        detalle: "Recomendado. Steam mide tu WiFi y ajusta solo: si la red se pone mala baja la nitidez en vez de trabarse.",
        calidad: 0,
        bitrate: -1,
        fec: true,
        resolucion: 0,
    },
    Perfil {
        id: "nitido",
        nombre: "Máxima nitidez",
        detalle: "Para la tele con buen WiFi (5 GHz cerca del router). Más bitrate y la calidad más alta.",
        calidad: 2,
        bitrate: 30000,
        fec: false,
        resolucion: 0,
    },
    Perfil {
        id: "rapido",
        nombre: "Menos retraso",
        detalle: "Para juegos de reflejos: prioriza la respuesta sobre la imagen, a 720p.",
        calidad: 1,
        bitrate: 15000,
        fec: false,
        resolucion: 1,
    },
    Perfil {
        id: "red_mala",
        nombre: "Red mala",
        detalle: "Lejos del router o WiFi saturado: poco bitrate, 720p y corrección de errores para que no se corte.",
        calidad: 1,
        bitrate: 6000,
        fec: true,
        resolucion: 1,
    },
];

impl Ajustes {
    pub fn ruta() -> PathBuf {
        crate::plataforma::dir_config().join("ajustes.json")
    }

    pub fn cargar() -> Self {
        std::fs::read_to_string(Self::ruta())
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    fn transmision(&self) -> (bool, u32, i32, bool, u32) {
        (self.sincronizar, self.calidad, self.bitrate, self.fec, self.resolucion)
    }

    /// Guarda; si cambió algo que mira la Switch, sube `rev`.
    pub fn guardar(&mut self, antes: &Ajustes) -> std::io::Result<()> {
        if self.transmision() != antes.transmision() {
            self.rev = antes.rev.max(self.rev) + 1;
        }
        let ruta = Self::ruta();
        if let Some(dir) = ruta.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = ruta.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(self).unwrap_or_default())?;
        std::fs::rename(tmp, ruta)
    }

    pub fn aplicar_perfil(&mut self, p: &Perfil) {
        self.perfil = p.id.into();
        self.calidad = p.calidad;
        self.bitrate = p.bitrate;
        self.fec = p.fec;
        self.resolucion = p.resolucion;
    }

    /// El perfil que coincide con los valores actuales (o "personal").
    pub fn perfil_actual(&self) -> &'static str {
        PERFILES
            .iter()
            .find(|p| {
                p.calidad == self.calidad
                    && p.bitrate == self.bitrate
                    && p.fec == self.fec
                    && p.resolucion == self.resolucion
            })
            .map(|p| p.id)
            .unwrap_or("personal")
    }
}
