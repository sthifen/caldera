#!/bin/bash
# Modo Switch: Steam corre en una pantalla virtual (gamescope headless).
# Se ve solo por Remote Play (NSteamLink/Caldera), no en el monitor, y sin aviso de compartir pantalla.
# Uso: modo-switch [ancho alto]   (si no, lo que diga ~/.config/caldera/ajustes.json; 1280x720 de fábrica)
LOG=~/.local/state/modo-switch.log
read -r CW CH HZ GPU VIS < <(python3 - <<'P' 2>/dev/null || echo "1280 720 60 nvidia 0"
import json, pathlib
p = {"ancho": 1280, "alto": 720, "hz": 60, "gpu": "nvidia", "visible": False}
try:
    p.update(json.loads((pathlib.Path.home() / ".config/caldera/ajustes.json").read_text()).get("pantalla", {}))
except Exception:
    pass
print(int(p["ancho"]), int(p["alto"]), int(p["hz"]), p["gpu"], 1 if p.get("visible") else 0)
P
)
W=${1:-$CW}; H=${2:-$CH}
VIS=${CALDERA_VISIBLE:-$VIS}

abierto() { pgrep -f 'steamrt64/steam( |$)' >/dev/null; }
cerrar_steam() {
  # Steam puede reabrirse solo si tenía una actualización pendiente: por eso se insiste.
  for intento in 1 2 3; do
    abierto || return 0
    timeout 20 steam -shutdown >/dev/null 2>&1 &
    for _ in $(seq 1 25); do sleep 1; abierto || { sleep 2; abierto || return 0; }; done
  done
  pkill -f 'steamrt64/steam( |$)'; sleep 5
  pkill -KILL -f 'steamrt64/steam( |$)'; sleep 1
}

cerrar_steam
# Discos con bibliotecas de Steam: tienen que estar montados antes de abrir Steam.
~/.local/bin/caldera-ayudante --montar 2>/dev/null
VK=()
if [ "$GPU" = nvidia ] && lspci -nn 2>/dev/null | grep -q '\[10de:'; then
  # Juegos en la NVIDIA (PRIME offload); gamescope también.
  export __NV_PRIME_RENDER_OFFLOAD=1 __GLX_VENDOR_LIBRARY_NAME=nvidia __VK_LAYER_NV_optimus=NVIDIA_only DRI_PRIME=1
  ID=$(lspci -nn | grep -E 'VGA|3D' | grep -o -m1 '10de:[0-9a-f]\{4\}')
  VK=(--prefer-vk-device "$ID")
fi
# Invisible: pantalla virtual sin ventana. Visible: la misma pantalla de gamescope en una
# ventana a pantalla completa en el monitor (Steam sigue transmitiendo de gamescope).
if [ "$VIS" = 1 ]; then
  SALIDA=(--backend wayland -f -w "$W" -h "$H")
else
  SALIDA=(--backend headless -W "$W" -H "$H")
fi
echo "== $(date) modo-switch ${W}x${H}@${HZ} gpu=${GPU} visible=${VIS}" >> "$LOG"
# MangoHud dentro del juego (sale en el stream); el ayudante lo prende/apaga con − + desde la Switch.
# Si Steam se sale apenas abre (se actualizó y se reinició por fuera), se intenta otra vez.
for intento in 1 2 3; do
  inicio=$SECONDS
  gamescope "${SALIDA[@]}" -r "$HZ" "${VK[@]}" -e \
    -- env MANGOHUD=1 MANGOHUD_CONFIGFILE="$HOME/.config/MangoHud/caldera.conf" steam -gamepadui >> "$LOG" 2>&1
  [ $((SECONDS - inicio)) -ge 45 ] && break
  echo "== Steam se salió a los $((SECONDS - inicio)) s (intento $intento)" >> "$LOG"
  cerrar_steam
done
