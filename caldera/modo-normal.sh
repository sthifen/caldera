#!/bin/bash
# Sale del Modo Switch y abre Steam normal en el escritorio.
systemctl --user stop modo-switch 2>/dev/null
for _ in $(seq 1 30); do pgrep -f steamrt64/steam >/dev/null || break; sleep 1; done
setsid steam >/dev/null 2>&1 &
