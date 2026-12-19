//! Ventana: tarjetas arriba (estilo CardsNX) y un panel animado abajo con la sección elegida.

use crate::ajustes::{Ajustes, PERFILES};
use crate::plataforma;
use crate::sistema::{self, Estado};
use crate::switch::{self, EnSd, Local, Switch};
use crate::tema::{self, *};
use egui::{Align, Align2, Color32, Key, Layout, Pos2, Rect, RichText, Sense, Shape, Stroke, StrokeKind, Ui, pos2, vec2};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const SECCIONES: [(&str, &str); 9] = [
    ("Inicio", "Todo de un vistazo"),
    ("Transmisión", "Calidad y red"),
    ("Pantalla", "La pantalla virtual"),
    ("FPS", "Contador en el juego"),
    ("Al salir", "Cerrar el juego"),
    ("Despertar", "Suspender la PC"),
    ("Switch", "Enviar la app"),
    ("Problemas", "Revisar y arreglar"),
    ("Registro", "Qué pasó"),
];

#[derive(Default)]
pub struct Arranque {
    pub capturas: Vec<(PathBuf, u64)>,
    pub tarjeta: Option<usize>,
}

#[derive(Clone, Copy, PartialEq)]
enum Confirmar {
    ReiniciarModo,
    ModoNormal,
    Suspender,
}

struct Aviso {
    texto: String,
    ok: bool,
    desde: Instant,
}

#[derive(Default)]
struct Compartido {
    estado: Estado,
    switch: Switch,
    local: Option<Local>,
    ocupado: Option<String>,
    aviso: Option<Aviso>,
}

pub struct App {
    aj: Ajustes,
    guardado: Ajustes,
    cambio: Option<Instant>,
    /// Fecha del ajustes.json que tenemos cargado (la Switch también lo cambia).
    leido: Option<std::time::SystemTime>,
    c: Arc<Mutex<Compartido>>,
    refrescar: Arc<AtomicBool>,
    sel: usize,
    antes: usize,
    sel_en: f64,
    confirmar: Option<Confirmar>,
    registro: usize,
    auto_enviado: Option<String>,
    arranque: Arranque,
    inicio: Instant,
    captura_pedida: bool,
}

impl App {
    pub fn new(cc: &eframe::CreationContext, arranque: Arranque) -> Self {
        tema::aplicar(&cc.egui_ctx);
        let aj = Ajustes::cargar();
        let c = Arc::new(Mutex::new(Compartido::default()));
        let refrescar = Arc::new(AtomicBool::new(true));
        vigilar(cc.egui_ctx.clone(), c.clone(), refrescar.clone());
        let sel = arranque.tarjeta.unwrap_or(0).min(SECCIONES.len() - 1);
        Self {
            guardado: aj.clone(),
            aj,
            cambio: None,
            leido: fecha_ajustes(),
            c,
            refrescar,
            sel,
            antes: sel,
            sel_en: -10.0,
            confirmar: None,
            registro: 0,
            auto_enviado: None,
            arranque,
            inicio: Instant::now(),
            captura_pedida: false,
        }
    }

    fn avisar(&self, texto: impl Into<String>, ok: bool) {
        self.c.lock().unwrap().aviso = Some(Aviso { texto: texto.into(), ok, desde: Instant::now() });
    }

    /// Corre algo lento sin trabar la ventana; avisa el resultado.
    fn hacer(&self, ctx: &egui::Context, que: &str, f: impl FnOnce() -> Result<String, String> + Send + 'static) {
        let c = self.c.clone();
        {
            let mut g = c.lock().unwrap();
            if g.ocupado.is_some() {
                return;
            }
            g.ocupado = Some(que.to_string());
        }
        let ctx = ctx.clone();
        let refrescar = self.refrescar.clone();
        std::thread::spawn(move || {
            let r = f();
            let mut g = c.lock().unwrap();
            g.ocupado = None;
            g.aviso = Some(match r {
                Ok(t) => Aviso { texto: t, ok: true, desde: Instant::now() },
                Err(e) => Aviso { texto: e, ok: false, desde: Instant::now() },
            });
            refrescar.store(true, Ordering::Relaxed);
            ctx.request_repaint();
        });
    }

    fn guardar_si_hace_falta(&mut self, ctx: &egui::Context) {
        if self.aj != self.guardado && self.cambio.is_none() {
            self.cambio = Some(Instant::now());
        }
        let Some(t) = self.cambio else {
            // Sin cambios nuestros: si el archivo cambió (desde la Switch), recargar.
            let f = fecha_ajustes();
            if f != self.leido {
                self.leido = f;
                self.aj = Ajustes::cargar();
                self.guardado = self.aj.clone();
            }
            return;
        };
        if t.elapsed() < Duration::from_millis(350) {
            ctx.request_repaint_after(Duration::from_millis(60));
            return;
        }
        self.cambio = None;
        let fps_cambio = self.aj.fps != self.guardado.fps;
        match self.aj.guardar(&self.guardado) {
            Ok(()) => {
                self.guardado = self.aj.clone();
                self.leido = fecha_ajustes();
                if fps_cambio {
                    std::thread::spawn(|| {
                        let _ = sistema::ayudante("POST", "/api/reload");
                    });
                }
                self.avisar("Guardado", true);
            }
            Err(e) => self.avisar(format!("No se pudo guardar: {e}"), false),
        }
    }

    fn problemas(&self, e: &Estado) -> usize {
        if !e.listo {
            return 0;
        }
        let mut n = 0;
        n += (!e.ayudante_instalado || !e.ayudante_responde || e.ayudante_viejo) as usize;
        n += (e.ayudante_instalado && !e.ayudante_auto) as usize;
        n += (!e.hay_steam) as usize;
        n += (e.hay_steam && !e.cdp_flag) as usize;
        n += (cfg!(not(windows)) && !e.gamescope) as usize;
        n += (e.wowlan == Some(false)) as usize;
        n += (e.cortafuegos_ok == Some(false)) as usize;
        n
    }

    fn auto_enviar(&mut self, ctx: &egui::Context) {
        if !self.aj.auto_enviar {
            return;
        }
        let (sd, local, en_sd, ocupado) = {
            let g = self.c.lock().unwrap();
            (g.switch.sd.clone(), g.local.clone(), g.switch.en_sd.clone(), g.ocupado.is_some())
        };
        let (Some(sd), Some(local)) = (sd, local) else { return };
        if ocupado || en_sd == EnSd::Desconocido || en_sd == EnSd::Version(local.sha.clone()) {
            return;
        }
        let clave = format!("{sd}|{}", local.sha);
        if self.auto_enviado.as_deref() == Some(&clave) {
            return;
        }
        self.auto_enviado = Some(clave);
        self.hacer(ctx, "Enviando Caldera a la Switch…", move || switch::enviar(&sd, &local));
    }

    fn pruebas(&mut self, ctx: &egui::Context) {
        if self.arranque.capturas.is_empty() {
            return;
        }
        let shot = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        if let Some(img) = shot {
            let (ruta, _) = self.arranque.capturas.remove(0);
            let rgba: Vec<u8> = img.pixels.iter().flat_map(|c| [c.r(), c.g(), c.b(), 255]).collect();
            if let Some(b) = image::RgbaImage::from_raw(img.size[0] as u32, img.size[1] as u32, rgba) {
                let _ = b.save(&ruta);
            }
            self.captura_pedida = false;
            if self.arranque.capturas.is_empty() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                return;
            }
        }
        let ms = self.inicio.elapsed().as_millis() as u64;
        if !self.captura_pedida && ms >= self.arranque.capturas[0].1 {
            self.captura_pedida = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
        }
        ctx.request_repaint_after(Duration::from_millis(16));
    }
}

fn fecha_ajustes() -> Option<std::time::SystemTime> {
    std::fs::metadata(Ajustes::ruta()).and_then(|m| m.modified()).ok()
}

/// Hilo que mira la PC y la Switch cada pocos segundos.
fn vigilar(ctx: egui::Context, c: Arc<Mutex<Compartido>>, refrescar: Arc<AtomicBool>) {
    std::thread::spawn(move || {
        let mut vuelta = 0u32;
        loop {
            let estado = sistema::leer_estado();
            let sw = if vuelta % 2 == 0 { Some(switch::buscar()) } else { None };
            let local = if vuelta % 5 == 0 { Some(switch::local()) } else { None };
            {
                let mut g = c.lock().unwrap();
                g.estado = estado;
                if let Some(s) = sw {
                    g.switch = s;
                }
                if let Some(l) = local {
                    g.local = l;
                }
            }
            ctx.request_repaint();
            vuelta += 1;
            for _ in 0..20 {
                if refrescar.swap(false, Ordering::Relaxed) {
                    vuelta = vuelta.next_multiple_of(10); // la próxima vuelta mira todo
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    });
}

// ───────────────────────── íconos ─────────────────────────

fn icono(p: &egui::Painter, c: Pos2, s: f32, i: usize, col: Color32, fondo: Color32) {
    let st = Stroke::new(s * 0.075, col);
    match i {
        0 => gota(p, c, s, col),
        1 => {
            // WiFi
            for (k, r) in [0.18f32, 0.33, 0.48].iter().enumerate() {
                let pts: Vec<Pos2> = (0..=16)
                    .map(|j| {
                        let a = std::f32::consts::PI * (1.25 + 0.5 * j as f32 / 16.0);
                        pos2(c.x + r * s * a.cos(), c.y + s * 0.25 + r * s * a.sin())
                    })
                    .collect();
                p.add(Shape::line(pts, Stroke::new(s * (0.07 + k as f32 * 0.004), col)));
            }
            p.circle_filled(pos2(c.x, c.y + s * 0.25), s * 0.06, col);
        }
        2 => {
            let r = Rect::from_center_size(pos2(c.x, c.y - s * 0.06), vec2(s * 0.8, s * 0.5));
            p.rect_stroke(r, s * 0.06, st, StrokeKind::Middle);
            p.line_segment([pos2(c.x, r.bottom()), pos2(c.x, r.bottom() + s * 0.13)], st);
            p.line_segment([pos2(c.x - s * 0.18, r.bottom() + s * 0.15), pos2(c.x + s * 0.18, r.bottom() + s * 0.15)], st);
        }
        3 => {
            // Velocímetro
            let pts: Vec<Pos2> = (0..=24)
                .map(|j| {
                    let a = std::f32::consts::PI * (0.85 + 1.3 * j as f32 / 24.0);
                    pos2(c.x + 0.38 * s * a.cos(), c.y + s * 0.12 + 0.38 * s * a.sin())
                })
                .collect();
            p.add(Shape::line(pts, st));
            let a = std::f32::consts::PI * 1.75;
            p.line_segment([pos2(c.x, c.y + s * 0.12), pos2(c.x + 0.28 * s * a.cos(), c.y + s * 0.12 + 0.28 * s * a.sin())], st);
            p.circle_filled(pos2(c.x, c.y + s * 0.12), s * 0.06, col);
        }
        4 => {
            // Encendido
            let pts: Vec<Pos2> = (0..=24)
                .map(|j| {
                    let a = std::f32::consts::PI * (-0.3 + 1.6 * j as f32 / 24.0);
                    pos2(c.x + 0.33 * s * a.sin(), c.y + s * 0.04 - 0.33 * s * a.cos())
                })
                .collect();
            p.add(Shape::line(pts, st));
            p.line_segment([pos2(c.x, c.y - s * 0.36), pos2(c.x, c.y - s * 0.02)], st);
        }
        5 => {
            // Luna
            p.circle_filled(c, s * 0.34, col);
            p.circle_filled(pos2(c.x + s * 0.16, c.y - s * 0.12), s * 0.3, fondo);
        }
        6 => {
            // Switch: dos controles y pantalla
            let alto = s * 0.56;
            let l = Rect::from_center_size(pos2(c.x - s * 0.33, c.y), vec2(s * 0.16, alto));
            let r = Rect::from_center_size(pos2(c.x + s * 0.33, c.y), vec2(s * 0.16, alto));
            p.rect_filled(l, s * 0.08, AZUL_SUAVE.lerp_to_gamma(col, 0.4));
            p.rect_filled(r, s * 0.08, ROJO.lerp_to_gamma(col, 0.5));
            p.rect_stroke(Rect::from_center_size(c, vec2(s * 0.44, alto)), s * 0.03, st, StrokeKind::Middle);
        }
        7 => {
            // Latido
            let pts = [(-0.4, 0.0), (-0.16, 0.0), (-0.08, -0.22), (0.02, 0.22), (0.12, -0.1), (0.18, 0.0), (0.4, 0.0)]
                .iter()
                .map(|(x, y)| pos2(c.x + x * s, c.y + y * s))
                .collect();
            p.add(Shape::line(pts, st));
        }
        _ => {
            // Documento
            let r = Rect::from_center_size(c, vec2(s * 0.5, s * 0.64));
            p.rect_stroke(r, s * 0.06, st, StrokeKind::Middle);
            for k in 0..3 {
                let y = r.top() + s * (0.18 + 0.14 * k as f32);
                p.line_segment([pos2(r.left() + s * 0.1, y), pos2(r.right() - s * if k == 2 { 0.2 } else { 0.1 }, y)], st);
            }
        }
    }
}

/// La gota de Caldera (logo).
pub fn gota(p: &egui::Painter, c: Pos2, s: f32, col: Color32) {
    let r = s * 0.27;
    let centro = pos2(c.x, c.y + s * 0.1);
    let mut pts = vec![pos2(c.x, c.y - s * 0.4)];
    for j in 0..=20 {
        let a = std::f32::consts::PI * (-0.17 + 1.34 * j as f32 / 20.0);
        pts.push(pos2(centro.x + r * a.cos(), centro.y + r * a.sin()));
    }
    p.add(Shape::convex_polygon(pts, col, Stroke::NONE));
    p.circle_filled(pos2(c.x - r * 0.3, centro.y + r * 0.1), r * 0.28, Color32::from_white_alpha(120));
}

// ───────────────────────── piezas ─────────────────────────

fn fila(ui: &mut Ui, titulo: &str, detalle: &str, derecha: impl FnOnce(&mut Ui)) {
    let ancho = ui.available_width();
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.set_width((ancho * 0.5).max(260.0));
            ui.label(RichText::new(titulo).font(fuerte(15.5)).color(TEXTO));
            if !detalle.is_empty() {
                ui.label(RichText::new(detalle).size(13.0).color(TENUE));
            }
        });
        ui.with_layout(Layout::right_to_left(Align::Center), derecha);
    });
    ui.add_space(4.0);
}

fn grupo(ui: &mut Ui, titulo: &str, cuerpo: impl FnOnce(&mut Ui)) {
    if !titulo.is_empty() {
        ui.label(RichText::new(titulo.to_uppercase()).font(fuerte(12.0)).color(AZUL_SUAVE));
        ui.add_space(2.0);
    }
    egui::Frame::new()
        .fill(TARJETA)
        .corner_radius(16)
        .inner_margin(egui::Margin::symmetric(18, 14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 10.0;
            cuerpo(ui);
        });
    ui.add_space(14.0);
}

fn titulo(ui: &mut Ui, t: &str, sub: &str) {
    ui.label(RichText::new(t).font(fuerte(26.0)).color(TEXTO));
    ui.label(RichText::new(sub).size(14.5).color(TENUE));
    ui.add_space(12.0);
}

fn nota(ui: &mut Ui, t: &str) {
    ui.label(RichText::new(t).size(13.0).color(APAGADO));
}

fn chequeo(ui: &mut Ui, ok: Option<bool>, t: &str, detalle: &str, arreglo: Option<&str>) -> bool {
    let mut pulsado = false;
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::hover());
        let (c, simb) = match ok {
            Some(true) => (VERDE, "✔"),
            Some(false) => (AMBAR, "!"),
            None => (APAGADO, "–"),
        };
        ui.painter().circle_filled(r.center(), 12.0, c.gamma_multiply(0.18));
        ui.painter().text(r.center(), Align2::CENTER_CENTER, simb, fuerte(14.0), c);
        ui.vertical(|ui| {
            ui.set_width((ui.available_width() - 150.0).max(200.0));
            ui.label(RichText::new(t).font(fuerte(15.0)));
            if !detalle.is_empty() {
                ui.label(RichText::new(detalle).size(13.0).color(TENUE));
            }
        });
        if let (Some(a), Some(false)) = (arreglo, ok) {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                pulsado = boton(ui, a, true).clicked();
            });
        }
    });
    pulsado
}

fn mbps(b: i32) -> String {
    match b {
        -1 => "Automático".into(),
        0 => "Sin límite".into(),
        k => format!("{} Mbps", k / 1000),
    }
}

// ───────────────────────── ventana ─────────────────────────

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.pruebas(&ctx);
        self.guardar_si_hace_falta(&ctx);
        self.auto_enviar(&ctx);
        let ahora = ctx.input(|i| i.time);
        if self.sel_en < -1.0 {
            self.sel_en = ahora - 1.0;
        }
        // Teclado: ← → entre tarjetas (si no se está escribiendo).
        if ctx.memory(|m| m.focused().is_none()) {
            let (izq, der) = ctx.input(|i| (i.key_pressed(Key::ArrowLeft), i.key_pressed(Key::ArrowRight)));
            if izq && self.sel > 0 {
                self.elegir(self.sel - 1, ahora);
            }
            if der && self.sel + 1 < SECCIONES.len() {
                self.elegir(self.sel + 1, ahora);
            }
        }
        let (estado, sw, local, ocupado) = {
            let g = self.c.lock().unwrap();
            (g.estado.clone(), g.switch.clone(), g.local.clone(), g.ocupado.clone())
        };
        let n_problemas = self.problemas(&estado);
        let desactualizada = sw.sd.is_some() && local.as_ref().is_some_and(|l| sw.en_sd != EnSd::Version(l.sha.clone()));

        egui::CentralPanel::default().frame(egui::Frame::new().fill(FONDO)).show(ui, |ui| {
            let todo = ui.max_rect();
            let p = ui.painter().clone();
            // Resplandor azul arriba, muy suave.
            for k in 0..14 {
                let a = (14 - k) as f32 / 14.0;
                p.rect_filled(
                    Rect::from_min_size(pos2(todo.left(), todo.top() + k as f32 * 22.0), vec2(todo.width(), 22.0)),
                    0.0,
                    Color32::from_rgba_unmultiplied(26, 90, 170, (a * a * 26.0) as u8),
                );
            }
            self.barra_superior(ui, todo, &estado, &sw);
            self.tarjetas(ui, todo, ahora, n_problemas, desactualizada);
            let panel = Rect::from_min_max(pos2(todo.left() + 28.0, todo.top() + 262.0), pos2(todo.right() - 28.0, todo.bottom() - 24.0));
            self.panel(ui, panel, ahora, &estado, &sw, local.as_ref(), ocupado.as_deref());
        });
        self.dialogo(&ctx, &estado);
        self.aviso(&ctx, ocupado.as_deref());
    }
}

impl App {
    fn elegir(&mut self, i: usize, ahora: f64) {
        if i != self.sel {
            self.antes = self.sel;
            self.sel = i;
            self.sel_en = ahora;
        }
    }

    fn barra_superior(&mut self, ui: &mut Ui, todo: Rect, e: &Estado, sw: &Switch) {
        let p = ui.painter();
        let y = todo.top() + 34.0;
        gota(p, pos2(todo.left() + 46.0, y), 34.0, AZUL);
        p.text(pos2(todo.left() + 70.0, y - 1.0), Align2::LEFT_CENTER, "Caldera", fuerte(22.0), TEXTO);
        p.text(pos2(todo.left() + 160.0, y + 1.0), Align2::LEFT_CENTER, "para PC", normal(15.0), TENUE);
        // Pastillas de estado, de derecha a izquierda.
        let mut x = todo.right() - 28.0;
        let items = [
            ("Switch", if sw.sd.is_some() { Some(true) } else { None }, if sw.sd.is_some() { "conectada" } else { "sin cable" }),
            (
                "Modo Switch",
                Some(e.modo_switch),
                if e.transmitiendo { "jugando" } else if e.modo_switch { "listo" } else { "apagado" },
            ),
            ("Ayudante", Some(e.ayudante_responde), if e.ayudante_responde { "activo" } else { "caído" }),
        ];
        for (nombre, ok, valor) in items {
            if !e.listo {
                break;
            }
            let texto = format!("{nombre} · {valor}");
            let g = p.layout_no_wrap(texto, normal(13.5), TENUE);
            let w = g.size().x + 34.0;
            let r = Rect::from_min_size(pos2(x - w, y - 15.0), vec2(w, 30.0));
            p.rect_filled(r, 15.0, Color32::from_white_alpha(10));
            let c = match ok {
                Some(true) => VERDE,
                Some(false) => AMBAR,
                None => APAGADO,
            };
            p.circle_filled(pos2(r.left() + 15.0, y), 4.5, c);
            p.galley(pos2(r.left() + 25.0, y - g.size().y / 2.0), g, TENUE);
            x -= w + 10.0;
        }
    }

    fn tarjetas(&mut self, ui: &mut Ui, todo: Rect, ahora: f64, n_problemas: usize, desactualizada: bool) {
        let (w, h, gap) = (112.0f32, 132.0f32, 16.0f32);
        let total = SECCIONES.len() as f32 * (w + gap) - gap;
        let x0 = todo.center().x - total / 2.0;
        let y0 = todo.top() + 92.0;
        for (i, (nombre, _)) in SECCIONES.iter().enumerate() {
            let base = Rect::from_min_size(pos2(x0 + i as f32 * (w + gap), y0), vec2(w, h));
            let id = ui.id().with(("tarjeta", i));
            let resp = ui.interact(base, id, Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            if resp.clicked() {
                self.elegir(i, ahora);
            }
            let ctx = ui.ctx();
            let on = ctx.animate_bool_with_time(id.with("on"), self.sel == i, 0.22);
            let hov = ctx.animate_bool_with_time(id.with("hov"), resp.hovered(), 0.14);
            let escala = 1.0 + 0.1 * tema::suave(on) + 0.03 * hov * (1.0 - on);
            let r = Rect::from_center_size(base.center() - vec2(0.0, 6.0 * on), base.size() * escala);
            let p = ui.painter();
            // Sombra y resplandor.
            let sombra = egui::epaint::Shadow { offset: [0, 8], blur: 22, spread: 0, color: Color32::from_black_alpha(90) };
            p.add(sombra.as_shape(r, 18));
            if on > 0.01 {
                let brillo = egui::epaint::Shadow {
                    offset: [0, 6],
                    blur: 30,
                    spread: 2,
                    color: Color32::from_rgba_unmultiplied(26, 159, 255, (90.0 * on) as u8),
                };
                p.add(brillo.as_shape(r, 18));
            }
            let fondo = TARJETA.lerp_to_gamma(TARJETA_2, hov.max(on));
            p.rect_filled(r, 18.0, fondo);
            if on > 0.01 {
                p.rect_stroke(r, 18.0, Stroke::new(2.5 * on, AZUL), StrokeKind::Outside);
            }
            let col = TENUE.lerp_to_gamma(Color32::WHITE, on.max(hov * 0.6));
            let col_icono = if i == 0 { AZUL } else { col.lerp_to_gamma(AZUL_SUAVE, on * 0.6) };
            icono(p, pos2(r.center().x, r.top() + r.height() * 0.40), 46.0 * escala, i, col_icono, fondo);
            p.text(pos2(r.center().x, r.bottom() - 22.0 * escala), Align2::CENTER_CENTER, *nombre, fuerte(14.0 * escala), col);
            // Insignias.
            let insignia = match i {
                7 if n_problemas > 0 => Some((n_problemas.to_string(), AMBAR)),
                6 if desactualizada => Some(("↑".into(), AZUL)),
                _ => None,
            };
            if let Some((t, c)) = insignia {
                let cpos = pos2(r.right() - 8.0, r.top() + 8.0);
                p.circle_filled(cpos, 12.0, c);
                p.text(cpos, Align2::CENTER_CENTER, t, fuerte(13.0), FONDO);
            }
        }
        // Subtítulo de la tarjeta elegida, con fundido.
        let t = tema::suave(((ahora - self.sel_en) / 0.3) as f32);
        let sub = SECCIONES[self.sel].1;
        ui.painter().text(
            pos2(todo.center().x, y0 + h + 30.0 + 6.0 * (1.0 - t)),
            Align2::CENTER_CENTER,
            sub,
            normal(14.0),
            TENUE.gamma_multiply(t),
        );
        if t < 1.0 {
            ui.ctx().request_repaint();
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn panel(&mut self, ui: &mut Ui, r: Rect, ahora: f64, e: &Estado, sw: &Switch, local: Option<&Local>, ocupado: Option<&str>) {
        let p = ui.painter();
        let sombra = egui::epaint::Shadow { offset: [0, 10], blur: 40, spread: 0, color: Color32::from_black_alpha(110) };
        p.add(sombra.as_shape(r, 24));
        p.rect_filled(r, 24.0, PANEL);
        p.rect_stroke(r, 24.0, Stroke::new(1.0, Color32::from_white_alpha(12)), StrokeKind::Inside);
        // Transición: el contenido entra desde el lado de donde vino.
        let t = tema::suave(((ahora - self.sel_en) / 0.32) as f32);
        if t < 1.0 {
            ui.ctx().request_repaint();
        }
        let dir = if self.sel >= self.antes { 1.0 } else { -1.0 };
        let dentro = r.shrink2(vec2(34.0, 26.0)).translate(vec2(dir * 36.0 * (1.0 - t), 0.0));
        let mut hijo = ui.new_child(egui::UiBuilder::new().max_rect(dentro).layout(Layout::top_down(Align::Min)));
        hijo.set_clip_rect(r.shrink(2.0));
        hijo.multiply_opacity(t);
        egui::ScrollArea::vertical().id_salt(("panel", self.sel)).auto_shrink([false, false]).show(&mut hijo, |ui| {
            ui.set_width(dentro.width() - 12.0);
            match self.sel {
                0 => self.s_inicio(ui, e, sw, local, ocupado),
                1 => self.s_transmision(ui),
                2 => self.s_pantalla(ui, e),
                3 => self.s_fps(ui, e),
                4 => self.s_salir(ui),
                5 => self.s_despertar(ui, e),
                6 => self.s_switch(ui, sw, local, ocupado),
                7 => self.s_problemas(ui, e, sw, local),
                _ => self.s_registro(ui),
            }
            ui.add_space(10.0);
        });
    }

    // ───────────── secciones ─────────────

    fn s_inicio(&mut self, ui: &mut Ui, e: &Estado, sw: &Switch, local: Option<&Local>, ocupado: Option<&str>) {
        let ctx = ui.ctx().clone();
        let n = self.problemas(e);
        let (titular, sub) = if !e.listo {
            ("Revisando…", "Un momento")
        } else if e.transmitiendo {
            ("Estás jugando en la Switch", "Todo funciona. Los cambios de transmisión se aplican la próxima vez que abras Caldera.")
        } else if n == 0 && e.modo_switch {
            ("Todo listo para jugar", "Abrí Caldera en la Switch y elegí un juego.")
        } else if n == 0 && self.aj.auto_modo_switch {
            ("Todo listo para jugar", "Abrí Caldera en la Switch: Steam se prepara solo.")
        } else if n == 0 {
            ("Casi listo", "Encendé el Modo Switch para jugar desde la Switch.")
        } else {
            ("Hay cosas por revisar", "Mirá la tarjeta Problemas: casi todo se arregla con un botón.")
        };
        titulo(ui, titular, sub);
        grupo(ui, "Estado", |ui| {
            egui::Grid::new("estado").num_columns(2).spacing([48.0, 8.0]).show(ui, |ui| {
                estado(ui, Some(e.ayudante_responde), if e.ayudante_responde { "Ayudante activo" } else { "Ayudante caído" });
                estado(ui, Some(e.steam), if e.steam { "Steam abierto" } else { "Steam cerrado" });
                ui.end_row();
                estado(ui, Some(e.modo_switch), if e.modo_switch { "Modo Switch encendido" } else { "Modo Switch apagado" });
                estado(
                    ui,
                    if e.transmitiendo { Some(true) } else { None },
                    if e.transmitiendo { "Transmitiendo a la Switch" } else { "Sin transmitir" },
                );
                ui.end_row();
                let sd = match (&sw.sd, local) {
                    (None, _) => (None, "Switch sin cable (normal)"),
                    (Some(_), Some(l)) if sw.en_sd == EnSd::Version(l.sha.clone()) => (Some(true), "Switch conectada: Caldera al día"),
                    (Some(_), _) => (Some(false), "Switch conectada: hay versión nueva"),
                };
                estado(ui, sd.0, sd.1);
                estado(
                    ui,
                    e.wowlan,
                    match e.wowlan {
                        Some(true) => "Se puede despertar desde la Switch",
                        Some(false) => "Despertar desde la Switch apagado",
                        None => "Despertar: no disponible",
                    },
                );
                ui.end_row();
            });
        });
        let donde = if cfg!(windows) { "en Big Picture" } else { "en la pantalla virtual" };
        grupo(ui, "Modo Switch", |ui| {
            fila(
                ui,
                &if e.modo_switch { format!("Steam está {donde}") } else { "Steam está en el escritorio".to_string() },
                if cfg!(windows) {
                    "Steam en Big Picture, listo para la Switch. Mientras jugás el monitor queda en negro; al terminar vuelve todo solo."
                } else {
                    "En Modo Switch el juego se ve solo en la Switch, no en el monitor, y Steam no pide permiso para compartir pantalla."
                },
                |ui| {
                    if e.modo_switch {
                        if boton(ui, "Volver a Steam normal", false).clicked() {
                            self.confirmar = Some(Confirmar::ModoNormal);
                        }
                        if boton(ui, "Reiniciar", false).clicked() {
                            self.confirmar = Some(Confirmar::ReiniciarModo);
                        }
                    } else if boton(ui, "Encender Modo Switch", true).clicked() {
                        if e.steam {
                            self.confirmar = Some(Confirmar::ReiniciarModo);
                        } else {
                            self.hacer(&ctx, "Encendiendo el Modo Switch…", sistema::modo_switch_iniciar);
                        }
                    }
                },
            );
        });
        grupo(ui, "Al abrir Caldera en la Switch", |ui| {
            let mut v = self.aj.auto_modo_switch;
            fila(ui, "Preparar Steam solo", "Abre Steam en Modo Switch si no lo está. No hace nada si alguien está jugando en la PC.", |ui| {
                interruptor(ui, &mut v);
            });
            self.aj.auto_modo_switch = v;
            let mut v = self.aj.saltar_shaders;
            fila(ui, "No esperar por los shaders", "Los juegos abren enseguida y los shaders se bajan después. Puede haber tirones la primera vez.", |ui| {
                interruptor(ui, &mut v);
            });
            self.aj.saltar_shaders = v;
            if cfg!(not(windows)) {
                let mut v = self.aj.montar_discos;
                fila(ui, "Montar los discos con juegos", "Los discos externos donde Steam tiene bibliotecas.", |ui| {
                    interruptor(ui, &mut v);
                });
                self.aj.montar_discos = v;
            }
        });
        let _ = ocupado;
        nota(ui, "Esta ventana es opcional: el ayudante funciona sin ella. Sirve para configurar y arreglar.");
    }

    fn s_transmision(&mut self, ui: &mut Ui) {
        titulo(ui, "Transmisión", "Cómo llega la imagen a la Switch. La Switch toma estos ajustes al abrir Caldera.");
        let actual = self.aj.perfil_actual();
        grupo(ui, "Perfil", |ui| {
            let ancho = ((ui.available_width() - 3.0 * 12.0) / 4.0).max(150.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                for p in &PERFILES {
                    let (r, resp) = ui.allocate_exact_size(vec2(ancho, 128.0), Sense::click());
                    let id = resp.id;
                    let on = ui.ctx().animate_bool_with_time(id.with("on"), actual == p.id, 0.2);
                    let hov = ui.ctx().animate_bool_with_time(id.with("h"), resp.hovered(), 0.12);
                    let pa = ui.painter();
                    pa.rect_filled(r, 14.0, TARJETA_2.lerp_to_gamma(hex_mezcla(on), on * 0.5 + hov * 0.15));
                    pa.rect_stroke(r, 14.0, Stroke::new(1.0 + 1.5 * on, LINEA.lerp_to_gamma(AZUL, on)), StrokeKind::Inside);
                    pa.text(pos2(r.left() + 14.0, r.top() + 20.0), Align2::LEFT_CENTER, p.nombre, fuerte(15.5), TEXTO);
                    let g = pa.layout(p.detalle.to_string(), normal(12.5), TENUE, r.width() - 28.0);
                    pa.galley(pos2(r.left() + 14.0, r.top() + 38.0), g, TENUE);
                    if on > 0.01 {
                        let c = pos2(r.right() - 18.0, r.top() + 20.0);
                        pa.circle_filled(c, 9.0 * on, AZUL);
                        pa.text(c, Align2::CENTER_CENTER, "✔", fuerte(11.0), Color32::WHITE.gamma_multiply(on));
                    }
                    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        self.aj.aplicar_perfil(p);
                    }
                }
            });
            if actual == "personal" {
                nota(ui, "Personalizado: cambiaste los ajustes finos de abajo.");
            }
        });
        grupo(ui, "Ajustes finos", |ui| {
            let mut q = [0usize, 1, 2].iter().position(|&v| v as u32 == self.aj.calidad).unwrap_or(0);
            fila(ui, "Calidad", "Rápida da menos retraso; Nítida, mejor imagen.", |ui| {
                segmentos(ui, "calidad", &["Equilibrada", "Rápida", "Nítida"], &mut q);
            });
            self.aj.calidad = q as u32;
            let tasas = [-1, 6000, 10000, 15000, 20000, 30000, 50000, 0];
            let mut i = tasas.iter().position(|&v| v == self.aj.bitrate).unwrap_or(0);
            fila(ui, "Bitrate máximo", "Automático deja que Steam lo ajuste según tu WiFi.", |ui| {
                let nombres: Vec<String> = tasas.iter().map(|&b| if b == -1 { "Auto".into() } else if b == 0 { "Sin límite".into() } else { format!("{}", b / 1000) }).collect();
                let refs: Vec<&str> = nombres.iter().map(String::as_str).collect();
                segmentos(ui, "bitrate", &refs, &mut i);
            });
            self.aj.bitrate = tasas[i];
            let mut res = self.aj.resolucion.min(2) as usize;
            fila(ui, "Resolución", "Automática: 720p en modo portátil y 1080p en el dock.", |ui| {
                segmentos(ui, "res", &["Automática", "720p", "1080p"], &mut res);
            });
            self.aj.resolucion = res as u32;
            let mut fec = self.aj.fec;
            fila(ui, "Corrección de errores", "Ayuda si el WiFi pierde paquetes (imagen con cuadros rotos). Usa un poco más de red.", |ui| {
                interruptor(ui, &mut fec);
            });
            self.aj.fec = fec;
        });
        grupo(ui, "", |ui| {
            let mut s = self.aj.sincronizar;
            fila(ui, "Mandar estos ajustes a la Switch", "Si lo apagás, la Switch usa lo que elijas en sus propios Ajustes.", |ui| {
                interruptor(ui, &mut s);
            });
            self.aj.sincronizar = s;
            nota(ui, &format!("Ahora: {} · {}", mbps(self.aj.bitrate), ["Equilibrada", "Rápida", "Nítida"][self.aj.calidad.min(2) as usize]));
        });
    }

    fn s_pantalla(&mut self, ui: &mut Ui, e: &Estado) {
        let ctx = ui.ctx().clone();
        titulo(ui, "Pantalla virtual", if cfg!(windows) { "Qué se ve en esta PC mientras jugás en la Switch." } else { "La pantalla invisible donde corre Steam en Modo Switch." });
        grupo(ui, "", |ui| {
            let modos = [(1280, 720), (1600, 900), (1920, 1080)];
            let mut i = modos.iter().position(|&(w, h)| w == self.aj.pantalla.ancho && h == self.aj.pantalla.alto).unwrap_or(0);
            fila(ui, "Resolución", "1080p se ve mejor en la tele, pero le pide más a la PC y a la red. 720p es la de la pantalla de la Switch.", |ui| {
                segmentos(ui, "pres", &["720p", "900p", "1080p"], &mut i);
            });
            (self.aj.pantalla.ancho, self.aj.pantalla.alto) = modos[i];
            let mut hz = if self.aj.pantalla.hz <= 30 { 0 } else { 1 };
            fila(ui, "Cuadros por segundo", "30 cuida la batería de la laptop y el calor; 60 es más fluido.", |ui| {
                segmentos(ui, "hz", &["30", "60"], &mut hz);
            });
            self.aj.pantalla.hz = if hz == 0 { 30 } else { 60 };
            if cfg!(windows) {
                let mut v = self.aj.pantalla.cortina;
                fila(ui, "Tapar el monitor mientras jugás", "Queda en negro y el juego se ve solo en la Switch. Ctrl + Alt + C lo muestra y lo vuelve a tapar.", |ui| {
                    interruptor(ui, &mut v);
                });
                self.aj.pantalla.cortina = v;
                let mut v = self.aj.pantalla.monitor_virtual;
                fila(
                    ui,
                    "Usar un monitor virtual (experimental)",
                    if e.monitor_virtual {
                        "Pasa a ser el principal mientras jugás, así el juego no sale en tu monitor. Al terminar vuelve todo a su lugar."
                    } else {
                        "No encontré ninguno. Con Virtual Display Driver instalado, el juego no sale en tu monitor."
                    },
                    |ui| {
                        ui.add_enabled_ui(e.monitor_virtual || v, |ui| {
                            interruptor(ui, &mut v);
                        });
                    },
                );
                self.aj.pantalla.monitor_virtual = v;
                return;
            }
            let mut gpu = if self.aj.pantalla.gpu == "nvidia" { 1 } else { 0 };
            fila(
                ui,
                "Tarjeta gráfica",
                if e.nvidia { "La NVIDIA rinde mucho más en juegos. La integrada gasta menos." } else { "No encontré una NVIDIA: se usa la integrada." },
                |ui| {
                    ui.add_enabled_ui(e.nvidia, |ui| {
                        segmentos(ui, "gpu", &["Integrada", "NVIDIA"], &mut gpu);
                    });
                },
            );
            self.aj.pantalla.gpu = if gpu == 1 { "nvidia".into() } else { "integrada".into() };
            let mut v = self.aj.pantalla.visible;
            fila(ui, "Verla también en el monitor", "Abre la pantalla virtual en una ventana, para ver qué está pasando.", |ui| {
                interruptor(ui, &mut v);
            });
            self.aj.pantalla.visible = v;
        });
        grupo(ui, "", |ui| {
            fila(ui, "Se aplica al reiniciar el Modo Switch", if cfg!(windows) { "Vuelve a abrir Big Picture con estos ajustes." } else { "Reiniciar cierra Steam y el juego abierto." }, |ui| {
                if boton(ui, "Reiniciar Modo Switch", true).clicked() {
                    if e.transmitiendo || e.steam {
                        self.confirmar = Some(Confirmar::ReiniciarModo);
                    } else {
                        self.hacer(&ctx, "Encendiendo el Modo Switch…", sistema::modo_switch_iniciar);
                    }
                }
            });
        });
    }

    fn s_fps(&mut self, ui: &mut Ui, e: &Estado) {
        let ctx = ui.ctx().clone();
        titulo(ui, "Contador de FPS", if e.mangohud { "Se dibuja dentro del juego, así que se ve en la Switch." } else { "Usa el monitor de rendimiento de Steam, dentro del juego: los datos son aproximados." });
        grupo(ui, "", |ui| {
            let mut on = e.fps_on;
            fila(ui, "Mostrar ahora", "En la Switch: − y + juntos, rápido, lo prenden y apagan.", |ui| {
                if interruptor(ui, &mut on).changed() {
                    self.hacer(&ctx, "Cambiando…", || sistema::ayudante("POST", "/api/fps").map(|r| if r.trim() == "on" { "Contador encendido".into() } else { "Contador apagado".into() }));
                }
            });
        });
        ui.horizontal_top(|ui| {
            let izq = (ui.available_width() - 380.0).max(300.0);
            ui.vertical(|ui| {
                ui.set_width(izq);
                grupo(ui, "Qué mostrar", |ui| {
                    let f = &mut self.aj.fps;
                    for (t, d, v) in [
                        ("FPS", "Cuadros por segundo", &mut f.fps),
                        ("Gráfica de tiempos", "Ver tirones", &mut f.frametime),
                        ("GPU", "Uso de la tarjeta gráfica", &mut f.gpu),
                        ("CPU", "Uso del procesador", &mut f.cpu),
                        ("Temperaturas", "GPU y CPU", &mut f.temp),
                        ("Memoria", "RAM y VRAM", &mut f.ram),
                    ] {
                        fila(ui, t, d, |ui| {
                            interruptor(ui, v);
                        });
                    }
                });
                grupo(ui, "Dónde y qué tan grande", |ui| {
                    let pos = ["top-left", "top-center", "top-right", "bottom-left", "bottom-right"];
                    let mut i = pos.iter().position(|p| *p == self.aj.fps.posicion).unwrap_or(0);
                    ui.horizontal(|ui| {
                        segmentos(ui, "pos", &["↖ Arriba", "↑ Centro", "↗ Arriba", "↙ Abajo", "↘ Abajo"], &mut i);
                    });
                    self.aj.fps.posicion = pos[i].into();
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Tamaño").color(TENUE));
                        ui.add(egui::Slider::new(&mut self.aj.fps.tamano, 14..=40).show_value(false));
                    });
                });
            });
            ui.add_space(16.0);
            ui.vertical(|ui| {
                ui.label(RichText::new("VISTA PREVIA").font(fuerte(12.0)).color(AZUL_SUAVE));
                let (r, _) = ui.allocate_exact_size(vec2(352.0, 198.0), Sense::hover());
                vista_fps(ui, r, &self.aj.fps, e.fps_on);
            });
        });
    }

    fn s_salir(&mut self, ui: &mut Ui) {
        titulo(ui, "Al desconectar la Switch", "Para que el juego no quede abierto en la PC sin que lo veas.");
        grupo(ui, "", |ui| {
            let mut on = self.aj.cerrar_al_salir;
            fila(ui, "Cerrar el juego si la Switch se desconecta", "Pasa al cerrar Caldera, al suspender la Switch o si se corta el WiFi.", |ui| {
                interruptor(ui, &mut on);
            });
            self.aj.cerrar_al_salir = on;
            let esperas = [15u32, 30, 45, 90, 180];
            let mut i = esperas.iter().position(|&v| v == self.aj.gracia).unwrap_or(2);
            ui.add_enabled_ui(on, |ui| {
                fila(ui, "Esperar antes de cerrar", "Si la Switch vuelve antes (WiFi que se cae un momento), no se cierra nada.", |ui| {
                    segmentos(ui, "gracia", &["15 s", "30 s", "45 s", "90 s", "3 min"], &mut i);
                });
            });
            self.aj.gracia = esperas[i];
        });
        nota(ui, "Steam guarda el juego como si lo cerraras vos: los juegos con guardado automático no pierden nada.");
    }

    fn s_despertar(&mut self, ui: &mut Ui, e: &Estado) {
        let ctx = ui.ctx().clone();
        titulo(ui, "Despertar y suspender", "Suspendé la PC desde la Switch (botón +) y despertala tocando un juego.");
        grupo(ui, "", |ui| {
            let mut on = e.wowlan == Some(true);
            fila(
                ui,
                "Despertar desde la Switch",
                match e.wowlan {
                    None => if cfg!(windows) { "Tu adaptador de red no puede despertar la PC, o hay que activarlo en la BIOS (Wake on LAN)." } else { "Tu conexión no es WiFi o no se pudo leer. Por cable, activalo en la BIOS (Wake on LAN)." },
                    _ => "La Switch manda un \"paquete mágico\" y la tarjeta de red despierta la PC. Funciona con la PC suspendida, no apagada.",
                },
                |ui| {
                    ui.add_enabled_ui(e.wowlan.is_some(), |ui| {
                        if interruptor(ui, &mut on).changed() {
                            let red = e.red.clone();
                            self.hacer(&ctx, "Cambiando…", move || plataforma::wowlan_activar(&red, on));
                        }
                    });
                },
            );
        });
        grupo(ui, "Tu PC en la red", |ui| {
            egui::Grid::new("red").num_columns(2).spacing([24.0, 6.0]).show(ui, |ui| {
                for (k, v) in [("Conexión", e.red.conexion.as_str()), ("Interfaz", e.red.dev.as_str()), ("IP", e.red.ip.as_str()), ("MAC", e.red.mac.as_str())] {
                    ui.label(RichText::new(k).color(TENUE));
                    ui.label(RichText::new(if v.is_empty() { "—" } else { v }).monospace());
                    ui.end_row();
                }
            });
            nota(ui, "La Switch aprende la MAC sola la primera vez que abre Caldera con la PC despierta.");
        });
        grupo(ui, "", |ui| {
            fila(ui, "Suspender la PC ahora", "Lo mismo que el botón + en Caldera.", |ui| {
                if boton(ui, "Suspender", false).clicked() {
                    self.confirmar = Some(Confirmar::Suspender);
                }
            });
        });
    }

    fn s_switch(&mut self, ui: &mut Ui, sw: &Switch, local: Option<&Local>, ocupado: Option<&str>) {
        let ctx = ui.ctx().clone();
        titulo(ui, "Caldera en la Switch", if cfg!(windows) { "Poné la microSD de la Switch en la PC: se detecta sola. Por USB, copiá el archivo a mano." } else { "Conectá la Switch por USB y abrí el modo MTP (en DBI). Se detecta sola." });
        grupo(ui, "", |ui| {
            let (ok, t, d) = match (&sw.sd, local) {
                (None, _) => (None, "Switch no conectada".to_string(), if cfg!(windows) { "Poné su microSD en un lector. O por USB con DBI: copiá el archivo a switch/caldera/.".to_string() } else { "Cable USB + DBI → \"Run MTP responder\".".to_string() }),
                (Some(_), None) => (Some(false), "Switch conectada".into(), "No encuentro el archivo de Caldera en la PC para mandar.".into()),
                (Some(_), Some(l)) => match &sw.en_sd {
                    EnSd::Version(s) if *s == l.sha => (Some(true), "Caldera al día".into(), "La Switch tiene la misma versión que la PC.".into()),
                    EnSd::NoInstalada => (Some(false), "Caldera no está instalada".into(), "Se instala en switch/caldera/.".into()),
                    EnSd::SinMarca => (Some(false), "Hay otra versión en la Switch".into(), "Se copió a mano: no sé cuál es.".into()),
                    _ => (Some(false), "Hay una versión nueva".into(), "La Switch tiene una versión anterior.".into()),
                },
            };
            chequeo(ui, ok, &t, &d, None);
            if let Some(l) = local {
                let fecha = l.fecha.duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
                let hace = std::time::SystemTime::now().duration_since(l.fecha).map(|d| d.as_secs()).unwrap_or(0);
                let cuando = if hace < 3600 { format!("hace {} min", hace / 60) } else if hace < 86400 { format!("hace {} h", hace / 3600) } else { format!("hace {} días", hace / 86400) };
                let _ = fecha;
                nota(ui, &format!("En la PC: {} · {:.1} MB · compilada {cuando}", l.ruta.display(), l.tamano as f64 / 1e6));
            }
            ui.horizontal(|ui| {
                let puede = sw.sd.is_some() && local.is_some() && ocupado.is_none();
                ui.add_enabled_ui(puede, |ui| {
                    if boton(ui, "Enviar a la Switch", true).clicked()
                        && let (Some(sd), Some(l)) = (sw.sd.clone(), local.cloned())
                    {
                        self.hacer(&ctx, "Enviando Caldera a la Switch…", move || switch::enviar(&sd, &l));
                    }
                });
                if let Some(d) = local.and_then(|l| l.ruta.parent())
                    && boton(ui, "Mostrar el archivo", false).clicked()
                {
                    plataforma::abrir(d);
                }
                if boton(ui, "Buscar de nuevo", false).clicked() {
                    self.refrescar.store(true, Ordering::Relaxed);
                }
            });
        });
        grupo(ui, "", |ui| {
            let mut a = self.aj.auto_enviar;
            fila(ui, "Enviar sola al conectar", "Con esta app abierta, cuando conectes la Switch y haya versión nueva, se copia sola.", |ui| {
                interruptor(ui, &mut a);
            });
            self.aj.auto_enviar = a;
        });
    }

    fn s_problemas(&mut self, ui: &mut Ui, e: &Estado, sw: &Switch, local: Option<&Local>) {
        let ctx = ui.ctx().clone();
        titulo(ui, "Problemas", "Revisa todo lo que Caldera necesita en la PC. Lo que tenga botón se arregla solo.");
        if !e.listo {
            ui.spinner();
            return;
        }
        grupo(ui, "Ayudante", |ui| {
            if chequeo(
                ui,
                Some(e.ayudante_instalado && e.ayudante_responde && !e.ayudante_viejo),
                "Ayudante de la PC",
                if !e.ayudante_instalado {
                    "No está instalado. Lo usa la Switch para ver tus juegos, abrir Steam, suspender y cerrar juegos."
                } else if !e.ayudante_responde {
                    "Está instalado pero no responde."
                } else if e.ayudante_viejo {
                    "Es de otra versión. Actualizalo con la de esta ventana."
                } else {
                    "Responde en el puerto 8796."
                },
                Some(if !e.ayudante_instalado { "Instalar" } else if e.ayudante_viejo { "Actualizar" } else { "Reiniciar" }),
            ) {
                if e.ayudante_instalado && !e.ayudante_viejo {
                    self.hacer(&ctx, "Reiniciando el ayudante…", plataforma::reiniciar_ayudante);
                } else {
                    self.hacer(&ctx, "Instalando el ayudante…", plataforma::instalar);
                }
            }
            if e.ayudante_instalado
                && chequeo(ui, Some(e.ayudante_auto), "Arranca solo al iniciar sesión", "Si no, la Switch no ve tus juegos hasta que lo enciendas.", Some("Activar"))
            {
                self.hacer(&ctx, "Activando…", || plataforma::ayudante_al_iniciar(true));
            }
        });
        grupo(ui, "Steam", |ui| {
            if !e.hay_steam {
                chequeo(ui, Some(false), "Steam", "No encuentro Steam en esta PC. Instalalo e iniciá sesión una vez.", None);
                return;
            }
            if chequeo(
                ui,
                Some(e.cdp_flag),
                "Steam acepta órdenes de Caldera",
                "Hace falta para ver la biblioteca, abrir instalaciones y cerrar juegos.",
                Some("Activar"),
            ) {
                self.hacer(&ctx, "Activando…", plataforma::activar_cdp);
            }
            if e.steam {
                chequeo(
                    ui,
                    Some(e.steam_cdp),
                    "Steam responde",
                    if e.steam_cdp { "Conectado." } else { "Steam está abierto pero no escucha: cerralo y abrilo de nuevo (o reiniciá el Modo Switch)." },
                    None,
                );
            }
            if cfg!(not(windows)) {
                chequeo(ui, Some(e.gamescope), "gamescope", if e.gamescope { "Crea la pantalla virtual del Modo Switch." } else { "Hace falta: instalá el paquete gamescope de tu distribución." }, None);
                chequeo(ui, if e.mangohud { Some(true) } else { None }, "MangoHud (opcional)", if e.mangohud { "Dibuja el contador de FPS." } else { "Sin él, el contador de FPS es el de Steam." }, None);
            }
        });
        grupo(ui, "Red", |ui| {
            if chequeo(
                ui,
                e.wowlan,
                "Despertar desde la Switch",
                match e.wowlan {
                    Some(true) => "Activado.",
                    Some(false) => "Apagado: la Switch no podrá despertar la PC suspendida.",
                    None => "No aplica con esta conexión.",
                },
                Some("Activar"),
            ) {
                let red = e.red.clone();
                self.hacer(&ctx, "Activando…", move || plataforma::wowlan_activar(&red, true));
            }
            if chequeo(
                ui,
                e.cortafuegos_ok,
                "Cortafuegos",
                match e.cortafuegos_ok {
                    Some(true) => "Deja pasar a la Switch.",
                    Some(false) => "Bloquea el puerto 8796: la Switch no ve la PC.",
                    None => "No pude revisarlo. Si la Switch no ve la PC, abrí el puerto 8796 TCP.",
                },
                Some("Abrir puerto"),
            ) {
                self.hacer(&ctx, "Abriendo el puerto…", plataforma::cortafuegos_abrir);
            }
        });
        if let (Some(_), Some(l)) = (&sw.sd, local) {
            grupo(ui, "Switch", |ui| {
                let ok = sw.en_sd == EnSd::Version(l.sha.clone());
                if chequeo(ui, Some(ok), "Caldera en la Switch", if ok { "Al día." } else { "Hay una versión nueva para mandar." }, Some("Enviar"))
                    && let Some(sd) = sw.sd.clone()
                {
                    let l = l.clone();
                    self.hacer(&ctx, "Enviando Caldera a la Switch…", move || switch::enviar(&sd, &l));
                }
            });
        }
        if boton(ui, "Revisar de nuevo", false).clicked() {
            self.refrescar.store(true, Ordering::Relaxed);
        }
    }

    fn s_registro(&mut self, ui: &mut Ui) {
        titulo(ui, "Registro", "Lo último que pasó, por si algo falla.");
        let mut i = self.registro;
        ui.horizontal(|ui| {
            segmentos(ui, "reg", &["Ayudante", if cfg!(windows) { "Steam" } else { "Modo Switch" }, "Transmisión"], &mut i);
            ui.add_space(8.0);
            if boton(ui, "Abrir carpeta", false).clicked() {
                plataforma::abrir(&plataforma::dir_estado());
            }
        });
        self.registro = i;
        let texto = sistema::registro(i);
        ui.add_space(8.0);
        egui::Frame::new().fill(hex_oscuro()).corner_radius(14).inner_margin(14).show(ui, |ui| {
            ui.set_width(ui.available_width());
            egui::ScrollArea::vertical().id_salt(("reg", i)).max_height(ui.available_height().max(200.0)).stick_to_bottom(true).show(ui, |ui| {
                ui.add(egui::Label::new(RichText::new(texto).monospace().color(TENUE)).wrap());
            });
        });
        ui.ctx().request_repaint_after(Duration::from_secs(2));
    }

    // ───────────── diálogo y avisos ─────────────

    fn dialogo(&mut self, ctx: &egui::Context, e: &Estado) {
        let Some(c) = self.confirmar else { return };
        let (t, d, b) = match c {
            Confirmar::ReiniciarModo => (
                "¿Reiniciar el Modo Switch?",
                if cfg!(windows) { "Se vuelve a abrir Big Picture en esta PC." } else if e.transmitiendo { "Estás jugando en la Switch: se cierra Steam y el juego." } else { "Se cierra Steam (y el juego si hay uno abierto) y se abre en la pantalla virtual." },
                "Reiniciar",
            ),
            Confirmar::ModoNormal => ("¿Volver a Steam normal?", if cfg!(windows) { "Sale de Big Picture." } else { "Se cierra el Modo Switch y Steam se abre en el escritorio." }, "Volver"),
            Confirmar::Suspender => ("¿Suspender la PC?", "Podés despertarla desde la Switch tocando un juego.", "Suspender"),
        };
        let mut cerrar = false;
        let r = egui::Modal::new(egui::Id::new("confirmar"))
            .backdrop_color(Color32::from_black_alpha(150))
            .frame(egui::Frame::new().fill(PANEL).corner_radius(20).inner_margin(24).stroke(Stroke::new(1.0, LINEA)))
            .show(ctx, |ui| {
                ui.set_width(420.0);
                ui.label(RichText::new(t).font(fuerte(19.0)));
                ui.add_space(4.0);
                ui.label(RichText::new(d).color(TENUE));
                ui.add_space(16.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if boton(ui, b, true).clicked() {
                        match c {
                            Confirmar::ReiniciarModo => self.hacer(ctx, "Reiniciando el Modo Switch…", sistema::modo_switch_iniciar),
                            Confirmar::ModoNormal => self.hacer(ctx, "Volviendo a Steam normal…", sistema::modo_normal),
                            Confirmar::Suspender => self.hacer(ctx, "Suspendiendo…", sistema::suspender),
                        }
                        cerrar = true;
                    }
                    if boton(ui, "Cancelar", false).clicked() {
                        cerrar = true;
                    }
                });
            });
        if cerrar || r.should_close() {
            self.confirmar = None;
        }
    }

    fn aviso(&mut self, ctx: &egui::Context, ocupado: Option<&str>) {
        let (texto, ok, t) = if let Some(o) = ocupado {
            (o.to_string(), None, 1.0)
        } else {
            let g = self.c.lock().unwrap();
            let Some(a) = &g.aviso else { return };
            let s = a.desde.elapsed().as_secs_f32();
            let dur = if a.ok { 2.4 } else { 6.0 };
            if s > dur + 0.3 {
                return;
            }
            let t = tema::suave((s / 0.25).min(1.0)) * if s > dur { 1.0 - (s - dur) / 0.3 } else { 1.0 };
            (a.texto.clone(), Some(a.ok), t)
        };
        ctx.request_repaint();
        let pantalla = ctx.content_rect();
        let capa = egui::LayerId::new(egui::Order::Foreground, egui::Id::new("aviso"));
        let p = ctx.layer_painter(capa);
        let g = p.layout(texto, normal(14.5), TEXTO, 560.0);
        let w = g.size().x + 56.0;
        let h = g.size().y + 22.0;
        let r = Rect::from_center_size(pos2(pantalla.center().x, pantalla.bottom() - 44.0 + 16.0 * (1.0 - t)), vec2(w, h));
        let sombra = egui::epaint::Shadow { offset: [0, 6], blur: 24, spread: 0, color: Color32::from_black_alpha((120.0 * t) as u8) };
        p.add(sombra.as_shape(r, 22));
        p.rect_filled(r, 22.0, TARJETA_2.gamma_multiply(t));
        let c = pos2(r.left() + 22.0, r.center().y);
        match ok {
            None => {
                let a = ctx.input(|i| i.time) as f32 * 6.0;
                p.add(Shape::line(
                    (0..=12).map(|j| {
                        let ang = a + j as f32 * 0.4;
                        pos2(c.x + 6.0 * ang.cos(), c.y + 6.0 * ang.sin())
                    }).collect(),
                    Stroke::new(2.0, AZUL.gamma_multiply(t)),
                ));
            }
            Some(true) => {
                p.circle_filled(c, 5.0, VERDE.gamma_multiply(t));
            }
            Some(false) => {
                p.circle_filled(c, 5.0, ROJO.gamma_multiply(t));
            }
        }
        p.galley(pos2(r.left() + 38.0, r.top() + 11.0), g, TEXTO.gamma_multiply(t));
    }
}

fn hex_mezcla(on: f32) -> Color32 {
    Color32::from_rgb(20, 60, 110).lerp_to_gamma(Color32::from_rgb(18, 70, 130), on)
}

fn hex_oscuro() -> Color32 {
    Color32::from_rgb(9, 13, 21)
}

/// Pantalla de juego falsa con el contador donde va a salir.
fn vista_fps(ui: &mut Ui, r: Rect, f: &crate::ajustes::Fps, on: bool) {
    let p = ui.painter();
    p.rect_filled(r, 12.0, Color32::from_rgb(28, 44, 70));
    // Cielo (degradado suave) y dos montañas.
    let p = p.with_clip_rect(r.shrink(1.0));
    let pasos = 48;
    for k in 0..pasos {
        let t = k as f32 / (pasos - 1) as f32;
        let c = Color32::from_rgb(30, 52, 92).lerp_to_gamma(Color32::from_rgb(214, 140, 98), t * t);
        let alto = r.height() / pasos as f32;
        p.rect_filled(Rect::from_min_size(pos2(r.left(), r.top() + k as f32 * alto), vec2(r.width(), alto + 1.0)), 0.0, c);
    }
    p.circle_filled(pos2(r.left() + r.width() * 0.72, r.top() + r.height() * 0.55), 16.0, Color32::from_rgb(255, 214, 160));
    let b = r.bottom() + 2.0;
    p.add(Shape::convex_polygon(
        vec![pos2(r.left() - 70.0, b), pos2(r.left() + 95.0, b - 118.0), pos2(r.left() + 250.0, b)],
        Color32::from_rgb(34, 34, 56),
        Stroke::NONE,
    ));
    p.add(Shape::convex_polygon(
        vec![pos2(r.left() + 120.0, b), pos2(r.left() + 262.0, b - 92.0), pos2(r.right() + 70.0, b)],
        Color32::from_rgb(20, 22, 38),
        Stroke::NONE,
    ));
    p.rect_stroke(r, 12.0, Stroke::new(1.0, LINEA), StrokeKind::Inside);
    // HUD
    let mut partes = Vec::new();
    if f.fps {
        partes.push("FPS 60".to_string());
    }
    if f.gpu {
        partes.push(if f.temp { "GPU 54% 61°".into() } else { "GPU 54%".into() });
    }
    if f.cpu {
        partes.push(if f.temp { "CPU 23% 58°".into() } else { "CPU 23%".into() });
    }
    if f.ram {
        partes.push("RAM 7.1G".into());
    }
    let escala = 352.0 / 1280.0 * 1.6;
    let tam = (f.tamano as f32 * escala).max(7.0);
    let texto = partes.join("  ");
    let g = p.layout_no_wrap(texto, FontId_mono(tam), Color32::WHITE);
    let alto = g.size().y + if f.frametime { tam * 1.4 } else { 0.0 } + 8.0;
    let ancho = g.size().x + 12.0;
    let m = 8.0;
    let destino = match f.posicion.as_str() {
        "top-right" => pos2(r.right() - m - ancho, r.top() + m),
        "top-center" => pos2(r.center().x - ancho / 2.0, r.top() + m),
        "bottom-left" => pos2(r.left() + m, r.bottom() - m - alto),
        "bottom-right" => pos2(r.right() - m - ancho, r.bottom() - m - alto),
        _ => pos2(r.left() + m, r.top() + m),
    };
    let id = ui.id().with("hud");
    let x = ui.ctx().animate_value_with_time(id.with("x"), destino.x, 0.25);
    let y = ui.ctx().animate_value_with_time(id.with("y"), destino.y, 0.25);
    if partes.is_empty() && !f.frametime {
        return;
    }
    let caja = Rect::from_min_size(pos2(x, y), vec2(ancho, alto));
    p.rect_filled(caja, 4.0, Color32::from_black_alpha(95));
    p.galley(pos2(x + 6.0, y + 4.0), g, Color32::WHITE);
    if f.frametime {
        let base = y + alto - 6.0;
        let pts: Vec<Pos2> = (0..24).map(|k| pos2(x + 6.0 + k as f32 * (ancho - 12.0) / 23.0, base - tam * 0.5 * (0.5 + 0.5 * ((k as f32 * 1.7).sin() * 0.5 + if k == 15 { 0.9 } else { 0.0 })))).collect();
        p.add(Shape::line(pts, Stroke::new(1.2, VERDE)));
    }
    let estado = if on { "Encendido ahora" } else { "Apagado ahora" };
    p.text(pos2(r.right() - 8.0, r.bottom() - 8.0), Align2::RIGHT_BOTTOM, estado, normal(11.0), Color32::from_white_alpha(140));
}

#[allow(non_snake_case)]
fn FontId_mono(s: f32) -> egui::FontId {
    egui::FontId::monospace(s)
}
