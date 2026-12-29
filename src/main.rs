// no console window behind the app
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod bench;
mod board;
mod calendar;
mod camera;
mod canvas;
mod chrome;
mod cursor;
mod doc;
mod draw;
mod dropper;
mod explorer;
mod export;
mod fence;
mod files;
mod folderview;
mod gpu;
mod handles;
mod import;
mod ink;
mod keymap;
mod letters;
mod media;
mod notes;
mod palette;
mod panel;
mod paths;
mod placing;
mod platform;
mod player;
mod prefs;
mod report;
mod seethrough;
mod share;
mod store;
mod tasks;
mod theme;
mod thumbnail;
mod transform;
mod update;

use eframe::egui_wgpu::wgpu;
use std::path::PathBuf;

fn main() -> eframe::Result {
    // how the update button sees that a new version can start at all
    if std::env::args().nth(1).as_deref() == Some("--version") {
        println!("{}", option_env!("REFERENCE_COMMIT").unwrap_or(env!("CARGO_PKG_VERSION")));
        return Ok(());
    }
    report::start();

    let mut open: Vec<PathBuf> = Vec::new();
    let mut bench = None;
    let mut resume = None;
    let mut args = std::env::args_os().skip(1);
    while let Some(a) = args.next() {
        match a.to_str() {
            Some("--check") => bench = args.next().map(|p| bench::Bench::new(p.into())),
            Some("--resume") => resume = args.next().map(PathBuf::from),
            Some("--associate") => {
                if let Err(e) = platform::associate() {
                    log::error!("{e}");
                }
                report::goodbye();
                return Ok(());
            }
            _ => open.push(PathBuf::from(&a).canonicalize().map_or_else(|_| PathBuf::from(&a), without_prefix)),
        }
    }

    let prefs = prefs::Prefs::load();
    let checking = bench.is_some();
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Reference")
        .with_app_id("reference")
        .with_decorations(false)
        .with_transparent(true)
        .with_inner_size([960.0, 640.0])
        .with_min_inner_size([160.0, 120.0])
        .with_icon(icon());
    if prefs.on_top && !checking {
        viewport = viewport.with_always_on_top();
    }
    let mut options = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Wgpu,
        persist_window: !checking,
        persistence_path: Some(paths::data().join("window.ron")),
        clipboard_shortcuts: false,
        dithering: false,
        ..Default::default()
    };
    if let eframe::egui_wgpu::WgpuSetup::CreateNew(setup) = &mut options.wgpu_options.wgpu_setup {
        setup.power_preference = wgpu::PowerPreference::HighPerformance;
        // the only way DX12 shows a window that is partly see-through
        setup.instance_descriptor.backend_options.dx12.presentation_system = wgpu::Dx12SwapchainKind::DxgiFromVisual;
        if cfg!(windows) && std::env::var_os("WGPU_BACKEND").is_none() {
            // the driver path every Windows machine has, and the one that is tested
            setup.instance_descriptor.backends = wgpu::Backends::DX12 | wgpu::Backends::VULKAN;
            setup.native_adapter_selector = Some(std::sync::Arc::new(seethrough::choose));
        }
        setup.device_descriptor = std::sync::Arc::new(|adapter| wgpu::DeviceDescriptor {
            label: Some("reference"),
            required_limits: wgpu::Limits { max_texture_dimension_2d: adapter.limits().max_texture_dimension_2d.min(16384), ..wgpu::Limits::default() },
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            ..Default::default()
        });
    }
    report::try_again(&mut options.wgpu_options);
    eframe::run_native("reference", options, Box::new(move |cc| Ok(Box::new(app::App::new(cc, open, resume, bench)?))))
}

/// `\\?\C:\x` is right but no program shows it, and some can't open it.
fn without_prefix(p: PathBuf) -> PathBuf {
    match p.to_str().and_then(|s| s.strip_prefix(r"\\?\")) {
        Some(s) if !s.starts_with("UNC") => s.into(),
        Some(s) => format!(r"\\{}", &s[4..]).into(),
        None => p,
    }
}

fn icon() -> egui::IconData {
    let i = image::load_from_memory(include_bytes!("../assets/icon.png")).map(|i| i.into_rgba8()).unwrap_or_default();
    egui::IconData { width: i.width(), height: i.height(), rgba: i.into_raw() }
}
