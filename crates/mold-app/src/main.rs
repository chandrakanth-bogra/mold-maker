//! Mold Maker desktop app.
//!
//!   mold-maker [MODEL.stl] [--script "sample pawn; build shell; shot a.png; quit"]
//!
//! Script steps: sample ID, open PATH, material ID, printer ID, print PLA|PETG|...,
//! build KIND, view check|mold, explode N, section N|off, cast on|off,
//! turn YAW PITCH, wait FRAMES, shot FILE.png, quit.

#[cfg(not(target_arch = "wasm32"))]
fn main() -> eframe::Result {
    use eframe::egui;
    use mold_app::app::{parse_script, MoldApp, Step};
    use mold_app::port::native::ThreadPort;

    let mut args = std::env::args().skip(1);
    let mut script = std::collections::VecDeque::new();
    let mut size = [1440.0, 900.0];
    while let Some(a) = args.next() {
        match a.as_str() {
            "--script" => match parse_script(&args.next().unwrap_or_default()) {
                Ok(s) => script.extend(s),
                Err(e) => {
                    eprintln!("{e}");
                    std::process::exit(2);
                }
            },
            "--size" => {
                let v = args.next().unwrap_or_default();
                if let Some((w, h)) = v.split_once('x') {
                    size = [w.parse().unwrap_or(1440.0), h.parse().unwrap_or(900.0)];
                }
            }
            path => script.push_front(Step::Open(path.into())),
        }
    }
    let save: mold_app::app::SaveFn = Box::new(|name: &str, bytes: Vec<u8>| {
        if let Some(path) = rfd::FileDialog::new().set_file_name(name).add_filter("STL", &["stl"]).save_file() {
            if let Err(e) = std::fs::write(&path, bytes) {
                eprintln!("saving {}: {e}", path.display());
            }
        }
    });
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        viewport: egui::ViewportBuilder::default().with_title("Mold Maker").with_inner_size(size),
        ..Default::default()
    };
    eframe::run_native(
        "mold-maker",
        options,
        Box::new(move |cc| {
            let port = ThreadPort::new(cc.egui_ctx.clone());
            Ok(Box::new(MoldApp::new(Box::new(port), save, "manifold · wgpu").with_script(script)))
        }),
    )
}

#[cfg(target_arch = "wasm32")]
fn main() {}
