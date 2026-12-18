//! Hablar con Steam por su depurador CEF local (127.0.0.1:8080, pestaña SharedJSContext).
//! Steam lo abre si existe el archivo `.cef-enable-remote-debugging` en su carpeta.

use serde_json::{Value, json};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

pub const PUERTO_CDP: u16 = 8080;
pub const BANDERA_CDP: &str = ".cef-enable-remote-debugging";

pub fn puerto_abierto(puerto: u16) -> bool {
    TcpStream::connect_timeout(&SocketAddr::from(([127, 0, 0, 1], puerto)), Duration::from_millis(250)).is_ok()
}

/// Ejecuta JavaScript en Steam y devuelve su valor.
pub fn js(expr: &str) -> Result<Value, String> {
    if !puerto_abierto(PUERTO_CDP) {
        return Err("Steam no responde".into());
    }
    let agente: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(5))).build().into();
    let texto = agente
        .get(format!("http://127.0.0.1:{PUERTO_CDP}/json"))
        .call()
        .and_then(|mut r| r.body_mut().read_to_string())
        .map_err(|e| format!("Steam: {e}"))?;
    let pestanas: Vec<Value> = serde_json::from_str(&texto).map_err(|e| format!("Steam: {e}"))?;
    let url = pestanas
        .iter()
        .find(|t| t["title"] == "SharedJSContext")
        .and_then(|t| t["webSocketDebuggerUrl"].as_str())
        .ok_or("Steam todavía está abriendo")?;
    let ruta = url.splitn(4, '/').nth(3).unwrap_or("");
    let tcp = TcpStream::connect_timeout(&SocketAddr::from(([127, 0, 0, 1], PUERTO_CDP)), Duration::from_secs(2))
        .map_err(|e| e.to_string())?;
    let _ = tcp.set_read_timeout(Some(Duration::from_secs(15)));
    let _ = tcp.set_write_timeout(Some(Duration::from_secs(5)));
    // Las bibliotecas grandes pasan de los límites de fábrica.
    let conf = tungstenite::protocol::WebSocketConfig::default()
        .max_message_size(Some(256 << 20))
        .max_frame_size(Some(256 << 20));
    let (mut ws, _) = tungstenite::client::client_with_config(format!("ws://127.0.0.1:{PUERTO_CDP}/{ruta}"), tcp, Some(conf))
        .map_err(|e| format!("Steam: {e}"))?;
    let orden = json!({"id": 1, "method": "Runtime.evaluate",
        "params": {"expression": expr, "returnByValue": true, "awaitPromise": true}});
    ws.send(orden.to_string().into()).map_err(|e| e.to_string())?;
    loop {
        let m = ws.read().map_err(|e| format!("Steam: {e}"))?;
        let Ok(t) = m.to_text() else { continue };
        let Ok(r) = serde_json::from_str::<Value>(t) else { continue };
        if r["id"] != 1 {
            continue;
        }
        let _ = ws.close(None);
        if let Some(e) = r["result"].get("exceptionDetails") {
            return Err(e["exception"]["description"].as_str().or(e["text"].as_str()).unwrap_or("error JS").lines().next().unwrap_or("").into());
        }
        return Ok(r["result"]["result"]["value"].clone());
    }
}

/// Igual, para expresiones que devuelven JSON.stringify(…).
pub fn js_json(expr: &str) -> Result<Value, String> {
    let v = js(expr)?;
    serde_json::from_str(v.as_str().ok_or("respuesta vacía de Steam")?).map_err(|e| e.to_string())
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Juego(pub u32, pub u8, pub u64, pub u64, pub String);

/// Instalados primero, por última vez jugado; después el resto por nombre.
pub fn biblioteca() -> Result<Vec<Juego>, String> {
    let v = js_json(
        "JSON.stringify(appStore.allApps.filter(a => a.app_type == 1 && a.visible_in_game_list)\
         .map(a => [a.appid, a.installed ? 1 : 0, a.rt_last_time_played || 0,\
         Math.round(a.minutes_playtime_forever || 0), a.display_name || '']))",
    )?;
    let mut l: Vec<Juego> = serde_json::from_value(v).map_err(|e| e.to_string())?;
    l.sort_by(|a, b| b.1.cmp(&a.1).then(b.2.cmp(&a.2)).then_with(|| a.4.to_lowercase().cmp(&b.4.to_lowercase())));
    Ok(l)
}

pub fn juegos_abiertos() -> Result<Vec<(String, String)>, String> {
    let v = js_json("JSON.stringify(SteamUIStore.RunningApps.map(a=>[String(a.appid),a.display_name||'']))")?;
    serde_json::from_value(v).map_err(|e| e.to_string())
}

pub fn cerrar_juegos() -> Result<usize, String> {
    let l = juegos_abiertos()?;
    for (id, nombre) in &l {
        crate::decir!("cerrando {nombre} ({id})");
        js(&format!("SteamClient.Apps.TerminateApp({}, false)", json!(id)))?;
    }
    Ok(l.len())
}

/// Abre el asistente de instalación; Steam lo muestra en Big Picture.
pub fn instalar(appid: u32) -> Result<(), String> {
    js(&format!("SteamClient.Installs.OpenInstallWizard([{appid}])")).map(|_| ())
}

pub fn destino(nombre: &str) -> Option<&'static str> {
    Some(match nombre {
        "inicio" => "/library/home",
        "biblioteca" => "/library",
        "descargas" => "/downloads",
        "ajustes" => "/settings",
        _ => return None,
    })
}

pub fn ir_a(ruta: &str) -> Result<(), String> {
    js(&format!(
        "(()=>{{SteamUIStore.CloseSideMenus&&SteamUIStore.CloseSideMenus();SteamUIStore.Navigate({});}})()",
        json!(ruta)
    ))
    .map(|_| ())
}

pub fn refrescar_discos() {
    let _ = js("SteamClient.InstallFolder.RefreshFolders()");
}

/// ¿La interfaz es Big Picture? (EUIMode 4)
#[cfg(windows)]
pub fn en_big_picture() -> bool {
    js("SteamClient.UI.GetUIMode()").is_ok_and(|v| v.as_i64() == Some(4))
}

// Antes de abrir un juego Steam puede quedarse bajando o compilando shaders (varios GB).
// Desde la Switch eso parece un cuelgue: a los 6 s se pulsa "Omitir" solo. La descarga
// de shaders sigue luego en segundo plano; una actualización del juego no se toca.
const SALTAR: &str = r#"(() => {
  if (window.__caldera_shaders) return 'ya';
  const antes = {}, tarea = {};
  window.__caldera_shaders = SteamClient.Apps.RegisterForGameActionTaskChange((id, app, accion, t) => {
    const shaders = t === 'ProcessingShaderCache' ||
      (t === 'DownloadingDepots' && (antes[id] === 'CheckShaderDepotManifest' || antes[id] === 'shaders'));
    tarea[id] = t;
    if (accion !== 'LaunchApp') return;
    const primera = shaders && antes[id] !== 'shaders';
    antes[id] = shaders ? 'shaders' : t;
    if (primera) setTimeout(() => {
      if (tarea[id] === 'ProcessingShaderCache' || tarea[id] === 'DownloadingDepots')
        SteamClient.Apps.ContinueGameAction(id, 'SkipShaders');
    }, 6000);
  });
  return 'puesto';
})()"#;

pub fn saltar_shaders() {
    if !crate::ajustes::Ajustes::cargar().saltar_shaders {
        return;
    }
    match js(SALTAR) {
        Ok(v) if v == "puesto" => crate::decir!("los juegos no esperarán por los shaders"),
        Ok(_) => {}
        Err(e) => crate::decir!("no pude poner el salto de shaders: {e}"),
    }
}

#[cfg_attr(windows, allow(dead_code))]
/// Rutas de las bibliotecas (`"path"  "…"`) de libraryfolders.vdf.
pub fn rutas_de_bibliotecas(vdf: &str) -> Vec<String> {
    vdf.lines()
        .filter_map(|l| {
            let mut p = l.split('"').skip(1);
            (p.next()? == "path").then(|| p.nth(1).map(|s| s.replace("\\\\", "\\")))?
        })
        .collect()
}

#[cfg(test)]
mod pruebas {
    #[test]
    fn bibliotecas_vdf() {
        let t = "\"libraryfolders\"\n{\n\t\"0\"\n\t{\n\t\t\"path\"\t\t\"/home/a b/Steam\"\n\t\t\"label\"\t\t\"\"\n\t}\n\t\"1\"\n\t{\n\t\t\"path\"\t\t\"D:\\\\Juegos\"\n\t}\n}";
        assert_eq!(super::rutas_de_bibliotecas(t), ["/home/a b/Steam", "D:\\Juegos"]);
    }
}
