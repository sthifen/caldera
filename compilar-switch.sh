#!/bin/bash
# Compila la app de la Switch en un contenedor (podman o docker). Resultado: build/caldera.nro
set -euo pipefail
cd "$(dirname "$0")"
IMAGEN="${CALDERA_IMAGEN:-docker.io/devkitpro/devkita64:20260219}"
MOTOR=$(command -v podman || command -v docker) || { echo "Hace falta podman o docker" >&2; exit 1; }
git submodule update --init --recursive
mkdir -p build
EXTRA=()
# El contenedor puede no traer las autoridades de certificados más nuevas: usa las de la PC.
for ca in /etc/pki/ca-trust/extracted/pem/tls-ca-bundle.pem /etc/ssl/certs/ca-certificates.crt; do
  [ -f "$ca" ] || continue
  install -m 644 "$ca" build/host-ca.crt
  EXTRA=(-e SSL_CERT_FILE=/src/build/host-ca.crt -e CURL_CA_BUNDLE=/src/build/host-ca.crt)
  break
done
"$MOTOR" run --rm -v "$PWD":/src:Z -w /src "${EXTRA[@]}" "$IMAGEN" bash -c '
  set -e
  git config --global --add safe.directory "*"
  if ! command -v cmake >/dev/null || ! python3 -c "import cryptography" 2>/dev/null; then
    apt-get update -q && apt-get install -yq cmake python3 python3-cryptography build-essential git
  fi
  [ -x build/deps/hacBrewPack/hacbrewpack ] || scripts/setup-switch-deps.sh
  NSL_BUILD_TARGET=nsteamlink_nro scripts/build-switch.sh -DNSL_DIAGNOSTICS=OFF -DNSL_BUILD_TOOLS=OFF -DNSL_DEFAULT_DUALSENSE=OFF
  cp build/switch/app/nsteamlink.nro build/caldera.nro'
ls -l build/caldera.nro
