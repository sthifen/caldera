<p align="center"><img src="assets/branding/icon.jpg" alt="Caldera" width="112"></p>

# Caldera

**Your PC's Steam games on your Switch, without getting up.**

Open Caldera on the Switch, browse your library, tap a game, and the PC does the rest.
Based on [NSteamLink](https://github.com/kxn/nsteamlink). The apps are in Spanish for now. [Español](README.md)

It has two parts: the **Switch app** (`caldera.nro`) and **Caldera for PC** (Linux and Windows), a helper
that opens Steam by itself plus a window to configure and repair things.

## Linux and Windows

| | Linux | Windows |
|---|---|---|
| Library, install, close games, suspend, menus | ✔ | ✔ |
| Gets Steam ready by itself | ✔ | ✔ |
| Game stays off the PC monitor | ✔ (gamescope) | ✔ The monitor goes black |
| Use the PC while someone plays on the Switch | ✔ | No |
| FPS counter | MangoHud, or Steam's | Steam's |
| Stays awake with the lid closed | ✔ | Change it in power options |
| Send the app to the Switch | USB (MTP) | microSD in the PC, or copy it by hand |

> Used daily on Fedora with GNOME and NVIDIA. On Windows 11 the library, Big Picture and streaming
> have worked; the built-in black curtain (0.2) has only been tested under Wine. Steam as a Flatpak is untested too.

## Install

You need a homebrew-capable Switch, and Steam with **Remote Play** enabled on a PC on the same network.

1. **PC.** Download and extract the package for your system.
   - **Linux:** install `gamescope` (and optionally `mangohud`), then run `./caldera instalar`. Requires systemd.
   - **Windows:** open `caldera.exe` → **Problemas** → **Instalar**.

   Restart Steam once afterwards.
2. **Switch.** Copy `caldera.nro` to `switch/caldera/caldera.nro` on the microSD card.
3. **First run.** Open Caldera from hbmenu and accept adding it to the HOME Menu (it cannot stream from the Album).
   Press **−**, pick your PC and type the code shown on the Switch into Steam. PCs paired with NSteamLink are imported.

## Security

- The helper listens on port **8796** and only answers the local network. **It has no password**: anyone on your
  network can see your library, close games or suspend the PC. Use it on networks you trust.
- It enables Steam's debugging channel (`.cef-enable-remote-debugging`), which only listens on the PC itself but is
  open to any program running there. Delete that file from the Steam folder to turn it off.

`caldera desinstalar` removes everything except your settings.

## Build

```sh
./compilar-switch.sh               # build/caldera.nro (podman or docker)
cd pc && cargo build --release     # target/release/caldera
```

## Credits and license

Caldera is derived from [NSteamLink](https://github.com/kxn/nsteamlink) by kxn and contributors: the whole Remote
Play client is their work, and their history is in this repo. [GPLv3](LICENSE); third-party components keep their
own licenses. Unofficial project, not affiliated with Valve or Nintendo.
