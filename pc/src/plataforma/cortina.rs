//! Cortina de Windows: mientras se juega en la Switch, los monitores quedan en negro.
//!
//! Son ventanas por encima de todo que Windows deja fuera de las capturas
//! (WDA_EXCLUDEFROMCAPTURE): tapan el monitor pero la Switch sigue viendo lo de atrás.
//! Steam manda la ventana que esté al frente, así que al empezar también se minimizan las
//! que no son de Steam; al terminar vuelven. Ctrl+Alt+C la quita y la vuelve a poner.

use super::{de_w, w};
use crate::decir;
use std::sync::atomic::{AtomicBool, Ordering};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::HiDpi::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::BOOL;

const CLASE: &str = "CalderaCortina";
const TEXTO: &str = "Jugando en la Switch\r\n\r\nCtrl + Alt + C para ver la pantalla";

static QUIERE: AtomicBool = AtomicBool::new(false);

/// Pide taparla o no; el hilo de la cortina lo aplica en menos de medio segundo.
pub fn cortina(si: bool) {
    QUIERE.store(si, Ordering::SeqCst);
}

pub fn arrancar() {
    // SAFETY: todas las ventanas se crean, usan y destruyen en este hilo.
    std::thread::spawn(|| unsafe { hilo() });
}

#[derive(Default)]
struct Cortina {
    activa: bool,
    /// La persona la quitó con Ctrl+Alt+C: no vuelve hasta la próxima partida.
    quitada: bool,
    falla: bool,
    ventanas: Vec<HWND>,
    minimizadas: Vec<HWND>,
}

unsafe fn hilo() {
    unsafe {
        // Medidas reales de cada monitor, aunque tengan escalas distintas.
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let clase = w(CLASE);
        let c = WNDCLASSW {
            lpfnWndProc: Some(ventana),
            hInstance: GetModuleHandleW(std::ptr::null()),
            lpszClassName: clase.as_ptr(),
            ..std::mem::zeroed()
        };
        if RegisterClassW(&c) == 0 {
            decir!("cortina: no pude prepararla (error {})", GetLastError());
            return;
        }
        SetTimer(std::ptr::null_mut(), 0, 400, None);
        let mut estado = Cortina::default();
        let mut m: MSG = std::mem::zeroed();
        while GetMessageW(&mut m, std::ptr::null_mut(), 0, 0) > 0 {
            if m.hwnd.is_null() && m.message == WM_TIMER {
                estado.revisar();
            } else if m.message == WM_HOTKEY {
                estado.quitada = !estado.quitada;
                estado.revisar();
            } else {
                DispatchMessageW(&m);
            }
        }
    }
}

impl Cortina {
    unsafe fn revisar(&mut self) {
        unsafe {
            let quiere = QUIERE.load(Ordering::SeqCst);
            if quiere && !self.activa {
                self.activa = true;
                // Solo mientras hace falta, para no quitarle el atajo a otros programas.
                RegisterHotKey(std::ptr::null_mut(), 1, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, b'C' as u32);
                self.minimizadas = ajenas();
                for &h in &self.minimizadas {
                    ShowWindowAsync(h, SW_SHOWMINNOACTIVE);
                }
            } else if !quiere && self.activa {
                UnregisterHotKey(std::ptr::null_mut(), 1);
                self.quitar();
                // Al revés, para que la que estaba al frente quede al frente.
                for &h in self.minimizadas.iter().rev() {
                    if IsWindow(h) != 0 && IsIconic(h) != 0 {
                        ShowWindowAsync(h, SW_SHOWNOACTIVATE);
                    }
                }
                *self = Self::default();
            }
            if !quiere || self.quitada || self.falla {
                self.quitar();
                return;
            }
            let zonas = monitores();
            if self.ventanas.len() != zonas.len() {
                self.quitar();
                for z in &zonas {
                    match crear(z) {
                        Ok(h) => self.ventanas.push(h),
                        Err(e) => {
                            // Sin excluirla de la captura, la Switch vería negro.
                            decir!("cortina: Windows no me dejó ponerla (error {e})");
                            self.falla = true;
                            self.quitar();
                            return;
                        }
                    }
                }
                decir!("monitor tapado; Ctrl+Alt+C lo muestra");
            }
            // Un juego cambia la resolución varias veces al abrir: se acomoda sin destapar.
            for (&h, z) in self.ventanas.iter().zip(&zonas) {
                SetWindowPos(h, HWND_TOPMOST, z.left, z.top, z.right - z.left, z.bottom - z.top, SWP_NOACTIVATE);
            }
        }
    }

    unsafe fn quitar(&mut self) {
        if self.ventanas.is_empty() {
            return;
        }
        for h in self.ventanas.drain(..) {
            unsafe { DestroyWindow(h) };
        }
        decir!("monitor destapado");
    }
}

unsafe fn crear(z: &RECT) -> Result<HWND, u32> {
    unsafe {
        let h = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_LAYERED | WS_EX_NOACTIVATE,
            w(CLASE).as_ptr(),
            w("Cortina de Caldera").as_ptr(),
            WS_POPUP,
            z.left,
            z.top,
            z.right - z.left,
            z.bottom - z.top,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            GetModuleHandleW(std::ptr::null()),
            std::ptr::null(),
        );
        if h.is_null() {
            return Err(GetLastError());
        }
        // Una ventana por capas no se ve hasta que se le da opacidad.
        let fuera_de_la_captura = SetWindowDisplayAffinity(h, WDA_EXCLUDEFROMCAPTURE) != 0 || cfg!(test); // Wine no lo tiene
        if SetLayeredWindowAttributes(h, 0, 255, LWA_ALPHA) == 0 || !fuera_de_la_captura {
            let e = GetLastError();
            DestroyWindow(h);
            return Err(e);
        }
        ShowWindow(h, SW_SHOWNOACTIVATE);
        Ok(h)
    }
}

unsafe extern "system" fn ventana(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match m {
            WM_ERASEBKGND => 1,
            WM_PAINT => {
                let mut p: PAINTSTRUCT = std::mem::zeroed();
                let dc = BeginPaint(h, &mut p);
                let mut r: RECT = std::mem::zeroed();
                GetClientRect(h, &mut r);
                FillRect(dc, &r, GetStockObject(BLACK_BRUSH) as HBRUSH);
                let alto = r.bottom - r.top;
                let letra = CreateFontW(-(alto / 45).max(14), 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET as _, 0, 0, CLEARTYPE_QUALITY as _, 0, w("Segoe UI").as_ptr());
                let antes = SelectObject(dc, letra as _);
                SetBkMode(dc, TRANSPARENT as _);
                SetTextColor(dc, 0x005F5046); // 0x00BBGGRR
                r.top += alto * 45 / 100;
                let t = w(TEXTO);
                DrawTextW(dc, t.as_ptr(), -1, &mut r, DT_CENTER | DT_NOPREFIX);
                SelectObject(dc, antes);
                DeleteObject(letra as _);
                EndPaint(h, &p);
                0
            }
            WM_SIZE => {
                InvalidateRect(h, std::ptr::null(), 0);
                0
            }
            _ => DefWindowProcW(h, m, wp, lp),
        }
    }
}

unsafe fn monitores() -> Vec<RECT> {
    unsafe extern "system" fn uno(_: HMONITOR, _: HDC, r: *mut RECT, l: LPARAM) -> BOOL {
        // SAFETY: `l` es el Vec de abajo, vivo durante toda la enumeración.
        unsafe { (*(l as *mut Vec<RECT>)).push(*r) };
        1
    }
    let mut l: Vec<RECT> = Vec::new();
    unsafe { EnumDisplayMonitors(std::ptr::null_mut(), std::ptr::null(), Some(uno), &mut l as *mut _ as LPARAM) };
    l
}

/// Ventanas abiertas que no son de Steam ni de un juego de Steam, de adelante hacia atrás.
unsafe fn ajenas() -> Vec<HWND> {
    unsafe extern "system" fn una(h: HWND, l: LPARAM) -> BOOL {
        // SAFETY: `l` es el Vec de abajo, vivo durante toda la enumeración.
        unsafe {
            if es_ajena(h) {
                (*(l as *mut Vec<HWND>)).push(h);
            }
        }
        1
    }
    let mut l: Vec<HWND> = Vec::new();
    unsafe { EnumWindows(Some(una), &mut l as *mut _ as LPARAM) };
    l
}

unsafe fn es_ajena(h: HWND) -> bool {
    unsafe {
        if IsWindowVisible(h) == 0 || IsIconic(h) != 0 || GetWindowTextLengthW(h) == 0 || !GetWindow(h, GW_OWNER).is_null() {
            return false;
        }
        if GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW != 0 {
            return false;
        }
        let mut oculta = 0u32; // las de otros escritorios y las suspendidas de la Tienda
        DwmGetWindowAttribute(h, DWMWA_CLOAKED as u32, (&mut oculta as *mut u32).cast(), 4);
        let mut b = [0u16; 64];
        GetClassNameW(h, b.as_mut_ptr(), b.len() as i32);
        if oculta != 0 || ["Progman", "WorkerW", "Shell_TrayWnd", CLASE].contains(&de_w(&b).as_str()) {
            return false;
        }
        let mut pid = 0;
        GetWindowThreadProcessId(h, &mut pid);
        // Si no se puede saber de quién es, no se toca.
        programa(pid).is_some_and(|p| !es_de_steam(&p))
    }
}

unsafe fn programa(pid: u32) -> Option<String> {
    unsafe {
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if p.is_null() {
            return None;
        }
        let mut b = [0u16; 1024];
        let mut n = b.len() as u32;
        let ok = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, b.as_mut_ptr(), &mut n);
        CloseHandle(p);
        (ok != 0).then(|| de_w(&b))
    }
}

fn es_de_steam(ruta: &str) -> bool {
    let r = ruta.to_lowercase();
    ["\\steam\\", "\\steamapps\\", "\\steamlibrary\\"].iter().any(|p| r.contains(p))
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn distingue_steam() {
        assert!(es_de_steam(r"C:\Program Files (x86)\Steam\bin\cef\cef.win7x64\steamwebhelper.exe"));
        assert!(es_de_steam(r"D:\SteamLibrary\steamapps\common\OneShot\oneshot.exe"));
        assert!(!es_de_steam(r"C:\Program Files\Mozilla Firefox\firefox.exe"));
    }

    #[test]
    fn tapa_minimiza_y_devuelve() {
        // SAFETY: todo en este hilo.
        unsafe {
            let (clase, otra) = (w(CLASE), w("OtroPrograma"));
            let c = WNDCLASSW { lpfnWndProc: Some(ventana), hInstance: GetModuleHandleW(std::ptr::null()), lpszClassName: clase.as_ptr(), ..std::mem::zeroed() };
            RegisterClassW(&c);
            RegisterClassW(&WNDCLASSW { lpszClassName: otra.as_ptr(), ..c });
            let titulo = w("Otro programa");
            let ajena = CreateWindowExW(0, otra.as_ptr(), titulo.as_ptr(), WS_OVERLAPPEDWINDOW | WS_VISIBLE, 10, 10, 300, 200, std::ptr::null_mut(), std::ptr::null_mut(), c.hInstance, std::ptr::null());
            let atender = |ms: u64| {
                let fin = std::time::Instant::now() + std::time::Duration::from_millis(ms);
                let mut m: MSG = std::mem::zeroed();
                while std::time::Instant::now() < fin {
                    while PeekMessageW(&mut m, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                        DispatchMessageW(&m);
                    }
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
            };
            atender(300);
            let mut e = Cortina::default();
            cortina(true);
            e.revisar();
            atender(1500);
            assert!(!e.falla, "Windows no dejó poner la cortina");
            assert_eq!(e.ventanas.len(), monitores().len());
            // Puede haber otras ventanas abiertas (en GitHub las hay).
            assert!(e.minimizadas.contains(&ajena), "no minimizó la ajena: {:?}", e.minimizadas);
            assert!(IsIconic(ajena) != 0 && e.ventanas.iter().all(|&h| IsWindowVisible(h) != 0));
            e.quitada = true; // Ctrl+Alt+C
            e.revisar();
            assert!(e.ventanas.is_empty() && e.activa);
            cortina(false);
            e.revisar();
            atender(300);
            assert!(!e.activa && !e.quitada && IsIconic(ajena) == 0);
        }
    }
}
