#!/bin/bash
# Modo Switch: Steam corre en una pantalla virtual (gamescope headless).
# Se ve solo por Remote Play (NSteamLink/Caldera), no en el monitor, y sin aviso de compartir pantalla.
# Uso: modo-switch [ancho alto]   (si no, lo que diga ~/.config/caldera/ajustes.json; 1280x720 de fábrica)
LOG=~/.local/state/modo-switch.log
read -r CW CH HZ GPU < <(python3 - <<'P' 2>/dev/null || echo "1280 720 60 nvidia"
import json, pathlib
p = {"ancho": 1280, "alto": 720, "hz": 60, "gpu": "nvidia"}
try:
    p.update(json.loads((pathlib.Path.home() / ".config/caldera/ajustes.json").read_text()).get("pantalla", {}))
except Exception:
    pass
print(int(p["ancho"]), int(p["alto"]), int(p["hz"]), p["gpu"])
P
)
W=${1:-$CW}; H=${2:-$CH}

cerrar_steam() {
  pgrep -f steamrt64/steam >/dev/null || return 0
  steam -shutdown >/dev/null 2>&1 &
  for _ in $(seq 1 60); do pgrep -f steamrt64/steam >/dev/null || return 0; sleep 1; done
  pkill -f steamrt64/steam
}

cerrar_steam
VK=()
if [ "$GPU" = nvidia ] && lspci -nn 2>/dev/null | grep -q '\[10de:'; then
  # Juegos en la NVIDIA (PRIME offload); gamescope también.
  export __NV_PRIME_RENDER_OFFLOAD=1 __GLX_VENDOR_LIBRARY_NAME=nvidia __VK_LAYER_NV_optimus=NVIDIA_only DRI_PRIME=1
  ID=$(lspci -nn | grep -E 'VGA|3D' | grep -o -m1 '10de:[0-9a-f]\{4\}')
  VK=(--prefer-vk-device "$ID")
fi
echo "== $(date) modo-switch ${W}x${H}@${HZ} gpu=${GPU}" >> "$LOG"
# MangoHud dentro del juego (sale en el stream); el ayudante lo prende/apaga con − + desde la Switch.
exec gamescope --backend headless -W "$W" -H "$H" -r "$HZ" "${VK[@]}" -e \
  -- env MANGOHUD=1 MANGOHUD_CONFIGFILE="$HOME/.config/MangoHud/caldera.conf" steam -gamepadui >> "$LOG" 2>&1
