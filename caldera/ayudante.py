#!/usr/bin/env python3
"""Ayudante de Caldera para la PC.

Corre junto a Steam (Modo Switch) y le da a la app de la Switch:
  GET  /api/library            biblioteca en TSV: appid, instalado, última vez, minutos, nombre
  GET  /art/<appid>/cover.jpg  portada vertical reducida (240x360)
  GET  /art/<appid>/hero.jpg   fondo reducido (640x360)
  GET  /api/info               MAC e IP de la red por donde sale la PC (para despertarla)
  POST /api/install/<appid>    pide a Steam que instale el juego en la PC
  POST /api/suspend            suspende la PC
  POST /api/fps                prende/apaga el contador de FPS (MangoHud en el juego)
  POST /api/reload             vuelve a leer ajustes.json (contador de FPS)
  GET  /api/settings           ajustes de transmisión para la Switch (rev=0: no sincronizar)
  GET  /api/config             ajustes de la PC para la pantalla de Ajustes de la Switch
  POST /api/config?k=v&…       cambia ajustes desde la Switch (devuelve /api/config)
  POST /api/modo-switch        reinicia el Modo Switch (aplica la pantalla virtual)
  POST /api/stop               cierra los juegos abiertos

  POST /api/ir/<destino>       lleva Big Picture a inicio, biblioteca, descargas o ajustes

Además vigila la sesión de Remote Play: si la Switch se desconecta y no vuelve en
CALDERA_GRACIA segundos (45 por defecto), cierra el juego que quedó abierto.
Al abrir Caldera en la Switch arranca solo el Modo Switch (si "auto_modo_switch"), y
monta los discos que tienen bibliotecas de Steam (Fedora no monta solo los ext4).

Habla con Steam por su depurador CEF local (127.0.0.1:8080, SharedJSContext).
"""
import asyncio
import io
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import threading
import time
import urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

import websockets
from PIL import Image

PORT = int(os.environ.get("CALDERA_PORT", "8796"))
GRACIA = int(os.environ.get("CALDERA_GRACIA", "45"))

# --- Ajustes (los escribe la app de escritorio; todos son opcionales) -----------
AJUSTES = Path.home() / ".config/caldera/ajustes.json"
DEFECTO = {
    "sincronizar": True, "rev": 1, "perfil": "auto",
    "calidad": 0, "bitrate": -1, "fec": True, "resolucion": 0,
    "cerrar_al_salir": True, "gracia": GRACIA,
    "pantalla": {"ancho": 1280, "alto": 720, "hz": 60, "gpu": "nvidia"},
    "fps": {"fps": True, "frametime": False, "gpu": True, "cpu": True, "temp": False,
            "ram": False, "posicion": "top-left", "tamano": 22},
    "auto_enviar": True,
    "auto_modo_switch": True,
    "montar_discos": True,
    "saltar_shaders": True,
}


def ajustes():
    cfg = json.loads(json.dumps(DEFECTO))
    try:
        leido = json.loads(AJUSTES.read_text())
        for k, v in leido.items():
            if isinstance(v, dict) and isinstance(cfg.get(k), dict):
                cfg[k].update(v)
            else:
                cfg[k] = v
    except FileNotFoundError:
        pass
    except Exception as e:
        say("ajustes.json dañado, uso los de fábrica:", e)
    return cfg
STEAM = os.path.expanduser("~/.local/share/Steam")
LOG = os.path.join(STEAM, "logs/console_log.txt")
LISTA = os.path.expanduser("~/.cache/caldera/biblioteca.json")
CACHE = os.path.expanduser("~/.cache/caldera")
CDN = "https://shared.steamstatic.com/store_item_assets/steam/apps/{}/{}"
SIZES = {"cover": ("library_600x900.jpg", (240, 360)), "hero": ("library_hero.jpg", (640, 360))}


def say(*a):
    print(time.strftime("%H:%M:%S"), *a, flush=True)


# --- Steam (CDP) -------------------------------------------------------------

async def _steam_js(expr):
    tabs = json.load(urllib.request.urlopen("http://127.0.0.1:8080/json", timeout=5))
    tab = next(t for t in tabs if t["title"] == "SharedJSContext")
    async with websockets.connect(tab["webSocketDebuggerUrl"], max_size=None) as ws:
        await ws.send(json.dumps({"id": 1, "method": "Runtime.evaluate",
                                  "params": {"expression": expr, "returnByValue": True,
                                             "awaitPromise": True}}))
        while True:
            r = json.loads(await ws.recv())
            if r.get("id") == 1:
                res = r["result"]
                if "exceptionDetails" in res:
                    raise RuntimeError(res["exceptionDetails"].get("text", "error JS"))
                return res.get("result", {}).get("value")


def steam_js(expr):
    return asyncio.run(_steam_js(expr))


LIBRARY_JS = """JSON.stringify(appStore.allApps.filter(a => a.app_type == 1 && a.visible_in_game_list)
  .map(a => [a.appid, a.installed ? 1 : 0, a.rt_last_time_played || 0,
             a.minutes_playtime_forever || 0, a.display_name]))"""

_lib = {"at": 0.0, "rows": []}
_lib_lock = threading.Lock()


def leer_biblioteca():
    rows = json.loads(steam_js(LIBRARY_JS))
    # Instalados primero, por última vez jugado; después el resto por nombre.
    rows.sort(key=lambda r: (-r[1], -r[2], r[4].lower()))
    return rows


def library():
    with _lib_lock:
        if time.time() - _lib["at"] > 10:
            try:
                rows = [] if preparando() else leer_biblioteca()
            except Exception:
                rows = []
            if rows:
                _lib["rows"], _lib["at"] = rows, time.time()
                os.makedirs(CACHE, exist_ok=True)
                with open(LISTA + ".tmp", "w") as f:
                    json.dump(rows, f)
                os.replace(LISTA + ".tmp", LISTA)
            elif not _lib["rows"] and os.path.exists(LISTA):
                # Steam está arrancando: la última lista conocida.
                _lib["rows"] = json.load(open(LISTA))
        if not _lib["rows"]:
            raise RuntimeError("Steam todavía no está listo")
        return _lib["rows"]


# --- Modo Switch automático ------------------------------------------------------
# Sin Modo Switch, Steam corre en el escritorio: el juego sale también en el monitor y
# los menús de Big Picture no se transmiten bien. Al abrir Caldera se arranca solo.
TOPE_PREPARAR = 240
_prep = {"desde": 0.0}
_prep_lock = threading.Lock()


def preparando():
    return bool(_prep["desde"])


def modo_switch_activo():
    r = subprocess.run(["systemctl", "--user", "is-active", "modo-switch.service"],
                       capture_output=True, text=True)
    return r.stdout.strip() in ("active", "activating")


def steam_abierto():
    return subprocess.run(["pgrep", "-f", "steamrt64/steam"], capture_output=True).returncode == 0


def preparar(motivo):
    """Arranca (o reinicia) el Modo Switch y espera a que Steam responda."""
    with _prep_lock:
        if _prep["desde"]:
            return
        _prep["desde"] = time.time()
    say("preparando el Modo Switch:", motivo)

    def tarea():
        listo = False
        try:
            montar_discos()
            reiniciar_modo_switch()
            time.sleep(5)  # que el Steam anterior alcance a cerrar
            while time.time() - _prep["desde"] < TOPE_PREPARAR and modo_switch_activo():
                try:
                    if steam_en_gamescope() and leer_biblioteca():
                        time.sleep(3)  # que termine de entrar y acepte Remote Play
                        listo = steam_en_gamescope() and bool(leer_biblioteca())
                        if listo:
                            break
                except Exception:
                    pass
                time.sleep(1.5)
        except Exception as e:
            say("no pude preparar el Modo Switch:", e)
        finally:
            if listo:
                saltar_shaders()
            say("Modo Switch listo" if listo else "el Modo Switch no terminó de arrancar")
            _lib["at"] = 0.0
            _prep["fallo"] = 0.0 if listo else time.time()
            _prep["desde"] = 0.0
    threading.Thread(target=tarea, daemon=True).start()


# Antes de abrir un juego Steam puede quedarse bajando o compilando shaders (varios GB).
# Desde la Switch eso parece un cuelgue: a los 6 s se pulsa "Omitir" solo. La descarga
# de shaders sigue luego en segundo plano; una actualización del juego no se toca.
SALTAR_JS = """(() => {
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
})()"""


def saltar_shaders():
    if not ajustes().get("saltar_shaders", True):
        return
    try:
        if steam_js(SALTAR_JS) == "puesto":
            say("los juegos no esperarán por los shaders")
    except Exception as e:
        say("no pude poner el salto de shaders:", e)


def steam_en_gamescope():
    """True si el Steam abierto es hijo del Modo Switch (no el del escritorio)."""
    r = subprocess.run(["systemctl", "--user", "show", "-p", "ControlGroup", "--value",
                        "modo-switch.service"], capture_output=True, text=True).stdout.strip()
    if not r:
        return False
    for procs in Path("/sys/fs/cgroup" + r).rglob("cgroup.procs"):
        for pid in procs.read_text().split():
            try:
                cmd = Path(f"/proc/{pid}/cmdline").read_bytes()
                if cmd.split(b"\0")[0].endswith(b"steamrt64/steam") and b"-gamepadui" in cmd:
                    return True
            except OSError:
                pass
    return False


def asegurar_modo_switch():
    """Lo llama la Switch al abrir Caldera. No toca nada si hay un juego abierto o un stream."""
    if preparando():
        return
    if modo_switch_activo():
        saltar_shaders()
        return
    if not ajustes().get("auto_modo_switch", True):
        return
    if _sesion["activa"] or time.time() - _prep.get("fallo", 0.0) < 120:
        return
    if steam_abierto():
        try:
            if running_apps():
                return  # alguien está jugando en la PC
        except Exception:
            pass
    preparar("la Switch abrió Caldera")


# --- Mantener la PC despierta ------------------------------------------------------
# GNOME suspende la PC si nadie toca teclado ni ratón, y el control de la Switch no
# cuenta. Mientras haya stream, o Caldera esté abierta, no se duerme (ni al bajar
# la tapa). La pantalla sí se apaga.
_contacto = {"hasta": 0.0}


def despierta():
    """Órdenes que frenan la suspensión por inactividad (GNOME) y por la tapa (logind)."""
    quien = "Caldera"
    return [["gnome-session-inhibit", "--app-id", quien, "--reason", "Jugando desde la Switch",
             "--inhibit", "suspend", "--inhibit-only"],
            ["systemd-inhibit", "--what=handle-lid-switch", f"--who={quien}",
             "--why=Jugando desde la Switch", "sleep", "infinity"]]


def vigia_sueno():
    procesos = []
    while True:
        quiere = _sesion["activa"] or preparando() or time.time() < _contacto["hasta"]
        vivos = [p for p in procesos if p.poll() is None]
        if quiere and not vivos:
            for orden in despierta():
                try:
                    vivos.append(subprocess.Popen(orden, stdout=subprocess.DEVNULL,
                                                  stderr=subprocess.DEVNULL))
                except OSError as e:
                    say("no pude mantener despierta la PC:", e)
            say("la PC no se dormirá mientras juegas")
        elif not quiere and vivos:
            for p in vivos:
                p.terminate()
                p.wait()
            vivos = []
            say("la PC ya puede dormirse")
        procesos = vivos
        time.sleep(2)


# --- Discos con bibliotecas de Steam ---------------------------------------------

def discos_de_steam():
    """Dispositivos de las bibliotecas que viven en /run/media/<usuario>/<nombre>."""
    try:
        texto = open(os.path.join(STEAM, "steamapps/libraryfolders.vdf")).read()
    except OSError:
        return {}
    base = f"/run/media/{os.environ.get('USER') or Path.home().name}/"
    discos = {}
    for ruta in re.findall(r'"path"\s+"([^"]+)"', texto):
        if not ruta.startswith(base):
            continue
        nombre = ruta[len(base):].split("/")[0]
        etiqueta = nombre.replace(" ", "\\x20")
        for dev in (f"/dev/disk/by-uuid/{nombre}", f"/dev/disk/by-label/{etiqueta}"):
            if os.path.exists(dev):
                discos[dev] = base + nombre
                break
    return discos


def montar_discos(solo=None):
    if not ajustes().get("montar_discos", True):
        return False
    montado = False
    for dev, punto in discos_de_steam().items():
        if (solo is not None and dev not in solo) or os.path.ismount(punto):
            continue
        r = subprocess.run(["udisksctl", "mount", "--no-user-interaction", "-b", dev],
                           capture_output=True, text=True)
        say("disco de Steam:", (r.stdout or r.stderr).strip())
        montado |= r.returncode == 0
    if montado and steam_abierto():
        try:  # Steam ve la biblioteca sin reiniciarlo.
            steam_js("SteamClient.InstallFolder.RefreshFolders()")
            _lib["at"] = 0.0
        except Exception:
            pass
    return montado


def vigia_discos():
    """Monta cada disco cuando aparece; si el usuario lo desmonta, no insiste."""
    vistos = set()
    while True:
        try:
            ahora = set(discos_de_steam())
            if ahora - vistos:
                montar_discos(ahora - vistos)
            vistos = ahora
        except Exception as e:
            say("discos:", e)
        time.sleep(5)


# --- Big Picture ------------------------------------------------------------------
DESTINOS = {"inicio": "/library/home", "biblioteca": "/library", "descargas": "/downloads",
            "ajustes": "/settings"}


def ir_a(destino):
    steam_js("(()=>{SteamUIStore.CloseSideMenus&&SteamUIStore.CloseSideMenus();"
             f"SteamUIStore.Navigate({json.dumps(DESTINOS[destino])});}})()")


def running_apps():
    return json.loads(steam_js(
        "JSON.stringify(SteamUIStore.RunningApps.map(a=>[String(a.appid),a.display_name]))"))


def stop_games():
    apps = running_apps()
    for appid, name in apps:
        say(f"cerrando {name} ({appid})")
        steam_js(f'SteamClient.Apps.TerminateApp("{appid}", false)')
    return len(apps)


def install(appid):
    # Abre el asistente de instalación; Steam lo muestra en Big Picture.
    steam_js(f"SteamClient.Installs.OpenInstallWizard([{int(appid)}])")


def net_info():
    """Interfaz de la ruta por defecto: su MAC (la que mira el paquete mágico), IP y broadcast."""
    route = subprocess.run(["ip", "-4", "route", "show", "default"], capture_output=True, text=True).stdout
    m = re.search(r"dev (\S+)", route)
    if not m:
        return {}
    dev = m.group(1)
    mac = open(f"/sys/class/net/{dev}/address").read().strip()
    addr = subprocess.run(["ip", "-4", "-o", "addr", "show", dev], capture_output=True, text=True).stdout
    ip = re.search(r"inet (\S+)/", addr)
    brd = re.search(r"brd (\S+)", addr)
    return {"dev": dev, "mac": mac, "ip": ip.group(1) if ip else "", "broadcast": brd.group(1) if brd else ""}


# --- Arte ----------------------------------------------------------------------

def _source(appid, kind):
    name = SIZES[kind][0]
    base = os.path.join(STEAM, "appcache/librarycache", str(appid))
    if os.path.isdir(base):
        for root, _, files in os.walk(base):
            if name in files:
                return open(os.path.join(root, name), "rb").read()
    try:
        return urllib.request.urlopen(CDN.format(appid, name), timeout=8).read()
    except Exception:
        return None


def art(appid, kind):
    os.makedirs(CACHE, exist_ok=True)
    path = os.path.join(CACHE, f"{appid}.{kind}.jpg")
    if os.path.exists(path):
        return open(path, "rb").read()
    raw = _source(appid, kind)
    if not raw:
        return None
    img = Image.open(io.BytesIO(raw)).convert("RGB")
    w, h = SIZES[kind][1]
    # Recorta al centro para llenar exactamente w x h.
    scale = max(w / img.width, h / img.height)
    img = img.resize((max(w, round(img.width * scale)), max(h, round(img.height * scale))),
                     Image.LANCZOS)
    left, top = (img.width - w) // 2, (img.height - h) // 2
    img = img.crop((left, top, left + w, top + h))
    out = io.BytesIO()
    img.save(out, "JPEG", quality=85)
    data = out.getvalue()
    with open(path + ".tmp", "wb") as f:
        f.write(data)
    os.replace(path + ".tmp", path)
    return data


# --- HTTP --------------------------------------------------------------------

class Handler(BaseHTTPRequestHandler):
    server_version = "Caldera/0.1"

    def log_message(self, fmt, *args):
        pass

    def _send(self, code, body=b"", ctype="text/plain; charset=utf-8"):
        self.send_response(code)
        self.send_header("Content-Type", ctype)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        try:
            if self.path == "/api/library":
                if not self.client_address[0].startswith("127."):
                    _contacto["hasta"] = time.time() + 180  # Caldera pregunta cada 20 s
                    asegurar_modo_switch()
                lines = [f"{a}\t{i}\t{t}\t{m}\t{n.replace(chr(9), ' ').replace(chr(10), ' ')}"
                         for a, i, t, m, n in library()]
                return self._send(200, ("\n".join(lines) + "\n").encode())
            m = re.fullmatch(r"/art/(\d+)/(cover|hero)\.jpg", self.path)
            if m:
                data = art(int(m.group(1)), m.group(2))
                return self._send(200, data, "image/jpeg") if data else self._send(404)
            if self.path == "/api/settings":
                return self._send(200, self.settings_text().encode())
            if self.path == "/api/config":
                return self._send(200, config_text().encode())
            if self.path == "/api/status":
                body = f"fps={1 if fps_on() else 0}\nport={PORT}\n"
                return self._send(200, body.encode())
            if self.path == "/api/info":
                info = net_info()
                body = "".join(f"{k}={v}\n" for k, v in info.items())
                return self._send(200, body.encode())
            if self.path == "/api/ping":
                return self._send(200, b"caldera\n")
            self._send(404)
        except (BrokenPipeError, ConnectionResetError):
            pass  # la Switch cerró la conexión (cambió de pantalla)
        except Exception as e:
            say("error GET", self.path, e)
            self._send(503, str(e).encode())

    def settings_text(self):
        c = ajustes()
        if not c.get("sincronizar", True):
            return "rev=0\n"
        return (f"rev={int(c.get('rev', 1))}\nquality={int(c['calidad'])}\n"
                f"bitrate={int(c['bitrate'])}\nfec={1 if c['fec'] else 0}\n"
                f"resolution={int(c['resolucion'])}\n")

    def do_POST(self):
        try:
            m = re.fullmatch(r"/api/install/(\d+)", self.path)
            if m:
                install(m.group(1))
                return self._send(200, b"ok\n")
            m = re.fullmatch(r"/api/ir/(\w+)", self.path)
            if m and m.group(1) in DESTINOS:
                ir_a(m.group(1))
                return self._send(200, b"ok\n")
            if self.path == "/api/stop":
                return self._send(200, f"{stop_games()}\n".encode())
            if self.path.startswith("/api/config?"):
                cambiar_config(self.path.split("?", 1)[1])
                return self._send(200, config_text().encode())
            if self.path == "/api/modo-switch":
                self._send(200, b"ok\n")
                preparar("reinicio pedido por la Switch")
                return
            if self.path == "/api/reload":
                write_fps(fps_on())
                return self._send(200, b"ok\n")
            if self.path == "/api/fps":
                on = toggle_fps()
                say("contador FPS", "on" if on else "off")
                return self._send(200, b"on\n" if on else b"off\n")
            if self.path == "/api/suspend":
                say("suspendiendo la PC")
                _contacto["hasta"] = 0.0
                self._send(200, b"ok\n")
                threading.Timer(1.5, lambda: subprocess.run(["systemctl", "suspend"])).start()
                return
            self._send(404)
        except Exception as e:
            say("error POST", self.path, e)
            self._send(503, str(e).encode())


# --- Contador de FPS ----------------------------------------------------------
# modo-switch lanza Steam con MANGOHUD=1 y este archivo; MangoHud lo vigila con
# inotify y aplica los cambios en vivo, dibujando dentro del juego (sale en el stream).
FPS_CONF = Path.home() / ".config/MangoHud/caldera.conf"
POSICIONES = {"top-left", "top-right", "bottom-left", "bottom-right", "top-center"}


def fps_text(on):
    f = ajustes()["fps"]
    lines = ["fps" if f.get("fps", True) else "fps=0",
             "frametime=1" if f.get("frametime") else "frametime=0",
             "gpu_stats" if f.get("gpu") else "gpu_stats=0",
             "cpu_stats" if f.get("cpu") else "cpu_stats=0"]
    if f.get("temp"):
        lines += ["gpu_temp", "cpu_temp"]
    if f.get("ram"):
        lines += ["ram", "vram"]
    pos = f.get("posicion", "top-left")
    lines += ["horizontal", "hud_compact", f"position={pos if pos in POSICIONES else 'top-left'}",
              f"font_size={max(12, min(48, int(f.get('tamano', 22))))}", "background_alpha=0.35"]
    if not on:
        lines.append("no_display")
    return "\n".join(lines) + "\n"


def fps_on():
    return FPS_CONF.exists() and "no_display" not in FPS_CONF.read_text()


def write_fps(on):
    FPS_CONF.parent.mkdir(parents=True, exist_ok=True)
    FPS_CONF.write_text(fps_text(on))


def toggle_fps():
    on = not fps_on()
    write_fps(on)
    return on


# --- Ajustes desde la Switch --------------------------------------------------

def guardar_ajustes(cfg):
    AJUSTES.parent.mkdir(parents=True, exist_ok=True)
    tmp = AJUSTES.with_suffix(".json.tmp")
    tmp.write_text(json.dumps(cfg, indent=2, ensure_ascii=False))
    tmp.replace(AJUSTES)


def wowlan():
    """None si no es WiFi; si no, True/False según la conexión activa."""
    dev = net_info().get("dev", "")
    if not dev or not os.path.exists(f"/sys/class/net/{dev}/wireless"):
        return None, dev, ""
    con = subprocess.run(["nmcli", "-t", "-g", "GENERAL.CONNECTION", "device", "show", dev],
                         capture_output=True, text=True).stdout.strip()
    v = subprocess.run(["nmcli", "-t", "-g", "802-11-wireless.wake-on-wlan", "connection", "show", con],
                       capture_output=True, text=True).stdout.strip()
    try:
        n = int(v.split()[0], 16) if v else 0
    except ValueError:
        n = 0
    return ("magic" in v or bool(n & 0x8)), dev, con


def config_text():
    c = ajustes()
    w, _, _ = wowlan()
    p = c["pantalla"]
    return (f"close={1 if c['cerrar_al_salir'] else 0}\ngrace={int(c['gracia'])}\n"
            f"width={int(p['ancho'])}\nheight={int(p['alto'])}\nhz={int(p['hz'])}\n"
            f"fps={1 if fps_on() else 0}\nwowlan={-1 if w is None else int(w)}\n"
            f"preparing={1 if preparando() else 0}\n")


def cambiar_config(query):
    from urllib.parse import parse_qs
    q = {k: v[-1] for k, v in parse_qs(query).items()}
    c = ajustes()
    antes = (c["calidad"], c["bitrate"], c["fec"], c["resolucion"])
    entero = lambda k, lo, hi: max(lo, min(hi, int(q[k])))
    if "cerrar" in q:
        c["cerrar_al_salir"] = q["cerrar"] == "1"
    if "gracia" in q:
        c["gracia"] = entero("gracia", 5, 600)
    if "ancho" in q and "alto" in q:
        c["pantalla"]["ancho"] = entero("ancho", 640, 3840)
        c["pantalla"]["alto"] = entero("alto", 360, 2160)
    if "hz" in q:
        c["pantalla"]["hz"] = 30 if q["hz"] == "30" else 60
    if "calidad" in q:
        c["calidad"] = entero("calidad", 0, 2)
    if "bitrate" in q:
        c["bitrate"] = int(q["bitrate"])
    if "fec" in q:
        c["fec"] = q["fec"] == "1"
    if "resolucion" in q:
        c["resolucion"] = entero("resolucion", 0, 2)
    if "perfil" in q:
        c["perfil"] = q["perfil"][:20]
    if (c["calidad"], c["bitrate"], c["fec"], c["resolucion"]) != antes:
        c["rev"] = int(c.get("rev", 1)) + 1
    guardar_ajustes(c)
    if "fps" in q:
        write_fps(q["fps"] == "1")
    if "wowlan" in q:
        _, dev, con = wowlan()
        if con:
            subprocess.run(["nmcli", "connection", "modify", con, "802-11-wireless.wake-on-wlan",
                            "magic" if q["wowlan"] == "1" else "default"], capture_output=True)
            subprocess.run(["nmcli", "device", "reapply", dev], capture_output=True)
    say("ajustes desde la Switch:", ", ".join(f"{k}={v}" for k, v in q.items()))


def reiniciar_modo_switch():
    script = str(Path.home() / ".local/bin/modo-switch")
    subprocess.run(["systemctl", "--user", "stop", "modo-switch.service"], capture_output=True)
    subprocess.run(["systemd-run", "--user", "--unit=modo-switch", "--collect", script], capture_output=True)


# --- Vigía -------------------------------------------------------------------

# "Session state A -> B" de console_log.txt. OJO: ">>> Stopped desktop stream" de
# streaming_log.txt NO es una desconexión: también sale al pasar del escritorio al juego.
_sesion = {"activa": False}
ESTADO = re.compile(r"Session state (\w+) -> (\w+)")


def sesion_inicial():
    """Si el ayudante arranca con un stream ya abierto, lo sabe por el final del log."""
    if not steam_abierto():
        return False
    try:
        with open(LOG, "rb") as f:
            f.seek(max(0, os.path.getsize(LOG) - 2_000_000))
            estados = ESTADO.findall(f.read().decode(errors="replace"))
        return bool(estados) and estados[-1][1] == "Streaming"
    except OSError:
        return False


def vigia():
    timer = None
    while not os.path.exists(LOG):
        time.sleep(2)
    f = open(LOG, errors="replace")
    f.seek(0, os.SEEK_END)
    ino = os.fstat(f.fileno()).st_ino
    while True:
        line = f.readline()
        if not line:
            time.sleep(0.5)
            try:
                if os.stat(LOG).st_ino != ino:
                    f = open(LOG, errors="replace")
                    ino = os.fstat(f.fileno()).st_ino
                elif os.path.getsize(LOG) < f.tell():
                    f.seek(0)
            except FileNotFoundError:
                pass
            continue
        m = ESTADO.search(line)
        if not m:
            continue
        estado = m.group(2)
        if estado == "Streaming":
            _sesion["activa"] = True
            if timer:
                timer.cancel()
                timer = None
                say("la Switch volvió, no cierro nada")
            else:
                say("la Switch se conectó")
        elif estado == "Idle" and _sesion["activa"]:
            _sesion["activa"] = False
            cfg = ajustes()
            if not cfg.get("cerrar_al_salir", True):
                say("la Switch se desconectó (cerrar al salir está apagado)")
                continue
            gracia = max(5, int(cfg.get("gracia", GRACIA)))
            say(f"la Switch se desconectó; cierro el juego en {gracia}s si no vuelve")
            if timer:
                timer.cancel()

            def cerrar():
                if _sesion["activa"]:
                    return
                try:
                    if not stop_games():
                        say("no había juegos abiertos")
                except Exception as e:
                    say("no pude cerrar:", e)
            timer = threading.Timer(gracia, cerrar)
            timer.start()


def main():
    if "--montar" in sys.argv:
        montar_discos()
        return
    _sesion["activa"] = sesion_inicial()
    threading.Thread(target=vigia, daemon=True).start()
    threading.Thread(target=vigia_discos, daemon=True).start()
    threading.Thread(target=vigia_sueno, daemon=True).start()
    say(f"Caldera ayudante en el puerto {PORT}, gracia {GRACIA}s")
    ThreadingHTTPServer(("0.0.0.0", PORT), Handler).serve_forever()


if __name__ == "__main__":
    main()
