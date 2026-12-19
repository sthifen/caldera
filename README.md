<p align="center"><img src="assets/branding/icon.jpg" alt="Caldera" width="112"></p>

# Caldera

**Tus juegos de Steam de la PC, en la Switch, sin levantarte.**

Abrís Caldera en la Switch, ves tu biblioteca con portadas, tocás un juego y la PC hace el resto.
Está basada en [NSteamLink](https://github.com/kxn/nsteamlink). [English](README.en.md)

![Caldera para PC](docs/images/caldera-pc.png)

Son dos partes:

- **La app de la Switch** (`caldera.nro`): biblioteca, transmisión y menús.
- **Caldera para PC** (Linux y Windows): un ayudante que abre Steam solo y atiende a la Switch, y una ventana para configurar y arreglar.

## Qué hace

- Toda la biblioteca en la Switch, con portadas; también instala juegos.
- Prepara Steam solo cuando abrís Caldera.
- **−** en la portada: la lista de tus PCs, para conectarte a otra (Windows, Linux). Recuerda la última, y si esa está apagada va sola a la que esté encendida.
- **− y + juntos** durante el juego: menú con FPS, ajustes y Big Picture.
- Si cerrás la app o se apaga la Switch, cierra el juego en la PC. Si solo se cortó el WiFi, espera.
- La PC no se duerme mientras jugás. Desde la Switch podés suspenderla y despertarla.
- No te deja esperando por los shaders.

## Linux y Windows

| | Linux | Windows |
|---|---|---|
| Biblioteca, instalar, cerrar juegos, suspender, menús | ✔ | ✔ |
| Preparar Steam solo | ✔ | ✔ |
| El juego no sale en el monitor de la PC | ✔ (gamescope) | ✔ El monitor queda en negro |
| Usar la PC mientras alguien juega en la Switch | ✔ | No |
| Contador de FPS | MangoHud, o el de Steam | El de Steam |
| No dormirse con la tapa cerrada | ✔ | Se cambia en las opciones de energía |
| Enviar la app a la Switch | USB (MTP) | microSD en la PC, o copiar a mano |

Windows no tiene algo como la pantalla virtual de gamescope: el juego corre en tu escritorio y Steam transmite
la ventana que esté al frente. Por eso, mientras jugás, Caldera minimiza lo demás y tapa el monitor con una
cortina negra que no sale en la transmisión. **Ctrl + Alt + C** la quita y la vuelve a poner; se apaga en **Pantalla**.
También hay soporte experimental para [Virtual Display Driver](https://github.com/VirtualDrivers/Virtual-Display-Driver).

> Se usa a diario en Fedora con GNOME y NVIDIA. En Windows 11 ya funcionaron la biblioteca, el Modo Switch y
> la transmisión; la cortina integrada (0.2) solo se probó con Wine. Tampoco se probó Steam en Flatpak.

## Instalar

Necesitás una Switch con homebrew, y en la PC Steam con **Remote Play** activado. Las dos en la misma red.

**1. PC.** Bajá el paquete de tu sistema y descomprimilo.

- **Linux:** instalá `gamescope` (y `mangohud` si querés) y corré `./caldera instalar`. Hace falta systemd.
- **Windows:** abrí `caldera.exe` → **Problemas** → **Instalar**. Windows puede avisar que no conoce el programa, y pide permiso para el cortafuegos.

La primera vez reiniciá Steam, para que acepte órdenes de Caldera.

**2. Switch.** Copiá `caldera.nro` a `switch/caldera/caldera.nro` en la microSD.

**3. Primera vez.** Abrí Caldera desde hbmenu y aceptá agregarla al menú HOME: desde el álbum no puede
transmitir. Tocá **−**, elegí tu PC y escribí en Steam el código que muestra la Switch: al vincularla se abre tu biblioteca. Si ya usabas NSteamLink,
se trae tus PCs y ajustes sola, y las dos apps pueden convivir.

## Seguridad

- El ayudante escucha en el puerto **8796** y solo contesta a la red local. **No tiene contraseña**: cualquiera en tu
  red puede ver tu biblioteca, cerrar juegos o suspender la PC. Usalo en redes de confianza.
- Para hablar con Steam activa su canal de depuración (`.cef-enable-remote-debugging`), que solo escucha en la
  propia PC. Cualquier programa que corra en tu PC podría usarlo. Para quitarlo, borrá ese archivo de la carpeta de Steam.
- Las portadas que no están en la PC se bajan de los servidores de Steam. Caldera no manda datos a ningún otro lado.

`caldera desinstalar` quita todo menos tus ajustes.

## Compilar

```sh
git clone --recursive <este repo> && cd caldera
./compilar-switch.sh               # build/caldera.nro (usa podman o docker)
cd pc && cargo build --release     # target/release/caldera
```

`pc/` es la parte de la PC; lo propio de cada sistema está en `pc/src/plataforma/`. `app/` es la de la Switch.
La documentación técnica de NSteamLink está en [`docs/`](docs/nsteamlink/README.md) (en chino).

Para publicar una versión: cambiar el número en `CMakeLists.txt` y `pc/Cargo.toml`, y subir una etiqueta `vX.Y.Z`.

## Créditos y licencia

Caldera sale de [NSteamLink](https://github.com/kxn/nsteamlink), de kxn y colaboradores: todo el cliente de Remote
Play es su trabajo, y su historial está en este repo. Usa también IHSlib, FFmpeg, SDL, libnx, devkitPro, nx-hbloader, egui y otros.

[GPLv3](LICENSE); cada componente de terceros conserva su licencia.
Proyecto no oficial, sin relación con Valve ni Nintendo.
