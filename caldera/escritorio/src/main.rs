//! Caldera para PC: configura y repara lo que Caldera necesita en la PC.
//! Es opcional: el ayudante y la Switch funcionan sin esta app.

mod ajustes;
mod app;
mod sistema;
mod switch;
mod tema;

use std::path::PathBuf;

const AYUDA: &str = "Caldera para PC

Uso: caldera [opciones]

  --tarjeta N           Abre en la sección N (0 Inicio … 8 Registro)
  --enviar              Manda Caldera a la Switch conectada (MTP) sin abrir la ventana
  --captura f.png:MS    Guarda una captura de la ventana a los MS ms (varias: repetir) y cierra
  --ayuda               Esta ayuda";

fn icono() -> egui::IconData {
    let n = 128u32;
    let mut px = vec![0u8; (n * n * 4) as usize];
    let f = |x: f32, y: f32| -> f32 {
        // Gota: círculo abajo + punta arriba.
        let (cx, cy, r) = (64.0, 76.0, 36.0);
        let d = ((x - cx).powi(2) + (y - cy).powi(2)).sqrt();
        if d <= r {
            return 1.0;
        }
        let t = (y - 14.0) / (cy - 14.0);
        if (0.0..=1.0).contains(&t) {
            let ancho = r * t.powf(1.3);
            if (x - cx).abs() <= ancho {
                return 1.0;
            }
        }
        0.0
    };
    for y in 0..n {
        for x in 0..n {
            // Fondo redondeado azul noche.
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let dx = (fx - 64.0).abs() - 40.0;
            let dy = (fy - 64.0).abs() - 40.0;
            let fuera = (dx.max(0.0).powi(2) + dy.max(0.0).powi(2)).sqrt() - 22.0;
            let i = ((y * n + x) * 4) as usize;
            if fuera > 1.0 {
                continue;
            }
            let a = (1.0 - fuera.max(0.0)).clamp(0.0, 1.0);
            let (r, g, b) = if f(fx, fy) > 0.5 {
                let brillo = ((fx - 52.0).powi(2) + (fy - 82.0).powi(2)).sqrt() < 10.0;
                if brillo { (200, 232, 255) } else { (26, 159, 255) }
            } else {
                (16, 26, 41)
            };
            px[i..i + 4].copy_from_slice(&[r, g, b, (a * 255.0) as u8]);
        }
    }
    egui::IconData { rgba: px, width: n, height: n }
}

fn main() -> eframe::Result<()> {
    let mut arranque = app::Arranque::default();
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--ayuda" | "--help" | "-h" => {
                println!("{AYUDA}");
                return Ok(());
            }
            "--tarjeta" => arranque.tarjeta = args.next().and_then(|v| v.parse().ok()),
            "--captura" => {
                if let Some((f, ms)) = args.next().as_deref().and_then(|v| v.rsplit_once(':')) {
                    arranque.capturas.push((PathBuf::from(f), ms.parse().unwrap_or(1500)));
                }
            }
            "--enviar" => {
                let sw = switch::buscar();
                let (Some(sd), Some(l)) = (sw.sd, switch::local()) else {
                    eprintln!("No hay Switch conectada por MTP o no encuentro el .nro");
                    std::process::exit(1);
                };
                match switch::enviar(&sd, &l) {
                    Ok(t) => println!("{t}"),
                    Err(e) => {
                        eprintln!("{e}");
                        std::process::exit(1);
                    }
                }
                return Ok(());
            }
            otro => eprintln!("Opción desconocida: {otro} (usa --ayuda)"),
        }
    }
    let opciones = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Caldera")
            .with_app_id("caldera-pc")
            .with_inner_size([1240.0, 820.0])
            .with_min_inner_size([1000.0, 680.0])
            .with_icon(icono()),
        ..Default::default()
    };
    eframe::run_native("Caldera", opciones, Box::new(|cc| Ok(Box::new(app::App::new(cc, arranque)))))
}
