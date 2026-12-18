//! Azul de Caldera (el mismo de la Switch), fuentes del sistema y controles animados.

use egui::{
    Align2, Color32, CornerRadius, FontFamily, FontId, Rect, Response, Sense, Stroke, StrokeKind, Ui, pos2, vec2,
};

const fn hex(rgb: u32) -> Color32 {
    Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

pub const FONDO: Color32 = hex(0x0C121C);
pub const FONDO_2: Color32 = hex(0x101A29);
pub const PANEL: Color32 = hex(0x162131);
pub const TARJETA: Color32 = hex(0x1B283B);
pub const TARJETA_2: Color32 = hex(0x22324A);
pub const LINEA: Color32 = hex(0x26364E);
pub const AZUL: Color32 = hex(0x1A9FFF);
pub const AZUL_SUAVE: Color32 = hex(0x82C4FF);
pub const TEXTO: Color32 = hex(0xEFF2F6);
pub const TENUE: Color32 = hex(0xAAB8CA);
pub const APAGADO: Color32 = hex(0x6B7A90);
pub const VERDE: Color32 = hex(0x5FD38D);
pub const AMBAR: Color32 = hex(0xF1BE68);
pub const ROJO: Color32 = hex(0xEF8282);

pub fn fuerte(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("fuerte".into()))
}
pub fn normal(size: f32) -> FontId {
    FontId::proportional(size)
}

fn fuente(ctx: &egui::Context, nombre: &str, archivos: &[&str], familia: FontFamily, primero: bool) {
    use egui::epaint::text::{FontInsert, FontPriority, InsertFontFamily};
    for a in archivos {
        if let Ok(bytes) = std::fs::read(a) {
            ctx.add_font(FontInsert {
                name: nombre.into(),
                data: egui::FontData::from_owned(bytes),
                families: vec![InsertFontFamily {
                    family: familia,
                    priority: if primero { FontPriority::Highest } else { FontPriority::Lowest },
                }],
            });
            return;
        }
    }
}

pub fn aplicar(ctx: &egui::Context) {
    // Fuente fuerte: familia propia (con respaldo a la normal para que nunca falte).
    let mut defs = egui::FontDefinitions::default();
    let base = defs.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    defs.families.insert(FontFamily::Name("fuerte".into()), base);
    ctx.set_fonts(defs);
    fuente(
        ctx,
        "texto",
        &["/usr/share/fonts/adwaita-sans-fonts/AdwaitaSans-Regular.ttf", "/usr/share/fonts/google-noto/NotoSans-Regular.ttf", "/usr/share/fonts/noto/NotoSans-Regular.ttf", "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf", r"C:\Windows\Fonts\segoeui.ttf"],
        FontFamily::Proportional,
        true,
    );
    fuente(
        ctx,
        "fuerte",
        &["/usr/share/fonts/google-noto/NotoSans-SemiBold.ttf", "/usr/share/fonts/google-noto/NotoSans-Bold.ttf", "/usr/share/fonts/noto/NotoSans-Bold.ttf", "/usr/share/fonts/truetype/noto/NotoSans-Bold.ttf", "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf", r"C:\Windows\Fonts\seguisb.ttf"],
        FontFamily::Name("fuerte".into()),
        true,
    );
    let mut v = egui::Visuals::dark();
    v.panel_fill = FONDO;
    v.window_fill = PANEL;
    v.extreme_bg_color = hex(0x0A0F18);
    v.faint_bg_color = TARJETA;
    v.override_text_color = Some(TEXTO);
    v.selection.bg_fill = AZUL.gamma_multiply(0.45);
    v.selection.stroke = Stroke::new(1.0, TEXTO);
    v.hyperlink_color = AZUL_SUAVE;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, LINEA);
    v.widgets.inactive.weak_bg_fill = TARJETA_2;
    v.widgets.inactive.bg_fill = TARJETA_2;
    v.widgets.hovered.weak_bg_fill = hex(0x2A3D59);
    v.widgets.hovered.bg_fill = hex(0x2A3D59);
    v.widgets.active.weak_bg_fill = AZUL;
    v.widgets.active.bg_fill = AZUL;
    v.slider_trailing_fill = true;
    for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.corner_radius = CornerRadius::same(10);
        w.bg_stroke = Stroke::NONE;
    }
    ctx.set_visuals(v);
    ctx.global_style_mut(|s| {
        use egui::TextStyle::*;
        s.text_styles.insert(Body, normal(15.0));
        s.text_styles.insert(Button, normal(15.0));
        s.text_styles.insert(Small, normal(12.5));
        s.text_styles.insert(Heading, fuerte(24.0));
        s.text_styles.insert(Monospace, FontId::monospace(12.5));
        s.spacing.item_spacing = vec2(8.0, 6.0);
        s.spacing.button_padding = vec2(14.0, 7.0);
        s.spacing.slider_width = 220.0;
        s.spacing.scroll.floating = true;
        s.animation_time = 0.18;
    });
}

/// Curva suave tipo macOS (sale rápido, se asienta sin rebote).
pub fn suave(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

/// Interruptor tipo iOS.
pub fn interruptor(ui: &mut Ui, on: &mut bool) -> Response {
    let (rect, mut resp) = ui.allocate_exact_size(vec2(46.0, 26.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let t = ui.ctx().animate_bool_with_time(resp.id, *on, 0.16);
    let fondo = TARJETA_2.lerp_to_gamma(AZUL, t);
    let p = ui.painter();
    p.rect_filled(rect, 13.0, fondo);
    let x = egui::lerp(rect.left() + 13.0..=rect.right() - 13.0, t);
    let r = if resp.is_pointer_button_down_on() { 10.0 } else { 11.0 };
    p.circle_filled(pos2(x, rect.center().y + 1.0), r, Color32::from_black_alpha(60));
    p.circle_filled(pos2(x, rect.center().y), r, Color32::WHITE);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Control segmentado con la pastilla que se desliza.
pub fn segmentos(ui: &mut Ui, id: &str, opciones: &[&str], elegido: &mut usize) -> Response {
    let id = ui.id().with(id);
    let fuente = normal(14.0);
    let anchos: Vec<f32> = opciones
        .iter()
        .map(|o| ui.painter().layout_no_wrap(o.to_string(), fuente.clone(), TEXTO).size().x + 26.0)
        .collect();
    let total: f32 = anchos.iter().sum::<f32>() + 6.0;
    let (rect, mut resp) = ui.allocate_exact_size(vec2(total, 34.0), Sense::hover());
    let p = ui.painter().clone();
    p.rect_filled(rect, 17.0, FONDO_2);
    p.rect_stroke(rect, 17.0, Stroke::new(1.0, LINEA), StrokeKind::Inside);
    let mut x = rect.left() + 3.0;
    let mut cajas = Vec::new();
    for w in &anchos {
        cajas.push(Rect::from_min_size(pos2(x, rect.top() + 3.0), vec2(*w, 28.0)));
        x += w;
    }
    for (i, caja) in cajas.iter().enumerate() {
        let r = ui.interact(*caja, id.with(i), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        if r.clicked() && *elegido != i {
            *elegido = i;
            resp.mark_changed();
        }
        if r.hovered() && *elegido != i {
            p.rect_filled(*caja, 14.0, Color32::from_white_alpha(8));
        }
    }
    let sel = (*elegido).min(cajas.len().saturating_sub(1));
    let ax = ui.ctx().animate_value_with_time(id.with("x"), cajas[sel].left(), 0.2);
    let aw = ui.ctx().animate_value_with_time(id.with("w"), cajas[sel].width(), 0.2);
    let pastilla = Rect::from_min_size(pos2(ax, rect.top() + 3.0), vec2(aw, 28.0));
    p.rect_filled(pastilla.translate(vec2(0.0, 1.0)), 14.0, Color32::from_black_alpha(50));
    p.rect_filled(pastilla, 14.0, AZUL);
    for (i, (caja, o)) in cajas.iter().zip(opciones).enumerate() {
        let c = if i == sel { Color32::WHITE } else { TENUE };
        p.text(caja.center(), Align2::CENTER_CENTER, *o, fuente.clone(), c);
    }
    resp
}

pub fn boton(ui: &mut Ui, texto: &str, primario: bool) -> Response {
    let fuente = fuerte(14.5);
    let ancho = ui.painter().layout_no_wrap(texto.to_string(), fuente.clone(), TEXTO).size().x + 32.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(ancho, 36.0), Sense::click());
    let h = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), 0.12);
    let abajo = resp.is_pointer_button_down_on();
    let r = if abajo { rect.shrink(1.0) } else { rect };
    let (fondo, tinta) = if primario {
        (AZUL.lerp_to_gamma(AZUL_SUAVE, h * 0.25), Color32::WHITE)
    } else {
        (TARJETA_2.lerp_to_gamma(hex(0x2E4463), h), TEXTO)
    };
    if primario {
        ui.painter().rect_filled(r.translate(vec2(0.0, 3.0)).expand(1.0), 12.0, AZUL.gamma_multiply(0.18 + 0.2 * h));
    }
    ui.painter().rect_filled(r, 11.0, fondo);
    ui.painter().text(r.center(), Align2::CENTER_CENTER, texto, fuente, tinta);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Punto de estado + texto.
pub fn estado(ui: &mut Ui, ok: Option<bool>, texto: &str) {
    let c = match ok {
        Some(true) => VERDE,
        Some(false) => AMBAR,
        None => APAGADO,
    };
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(10.0, 18.0), Sense::hover());
        ui.painter().circle_filled(r.center(), 4.5, c);
        ui.label(egui::RichText::new(texto).color(TENUE));
    });
}
