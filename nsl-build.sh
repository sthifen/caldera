#!/bin/bash
# Compila el NRO de Switch dentro de la imagen podman nsteamlink-dev.
# Usa los certificados del sistema: el contenedor no trae la raíz nueva de Let's Encrypt.
cd "$(dirname "$0")"
mkdir -p build && cp /etc/pki/ca-trust/extracted/pem/tls-ca-bundle.pem build/host-ca.crt
podman run --rm -v "$PWD":/src:Z -w /src \
  -e SSL_CERT_FILE=/src/build/host-ca.crt -e CURL_CA_BUNDLE=/src/build/host-ca.crt \
  localhost/nsteamlink-dev:latest bash -c \
  'git config --global --add safe.directory "*"; NSL_BUILD_TARGET=nsteamlink_nro ./scripts/build-switch.sh -DNSL_DIAGNOSTICS=OFF -DNSL_BUILD_TOOLS=OFF -DNSL_DEFAULT_DUALSENSE=OFF'
