//! photox: egui presentation layer over `px-app`. Renders state and forwards input; holds no logic.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod about;
mod app;
mod canvas;
mod command;
mod dialogs;
mod filmstrip;
mod icons;
mod modal;
mod resize;
mod settings;
mod startup;
mod statusbar;
mod theme;
mod tiler;
mod toast;
mod toolbar;
mod zoom;

use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

/// What the command line asked for.
#[derive(Debug, PartialEq, Eq)]
enum Launch {
    Version,
    /// Run the viewer, optionally opening a file or folder.
    Run(Option<PathBuf>),
}

/// `--version` wins; otherwise the first other argument is the path to open.
fn parse_launch(args: impl Iterator<Item = OsString>) -> Launch {
    let mut path = None;
    for arg in args {
        if arg == "--version" || arg == "-V" {
            return Launch::Version;
        }
        path = path.or(Some(PathBuf::from(arg)));
    }
    Launch::Run(path)
}

fn log_startup(log_file: Option<PathBuf>) {
    log::info!(
        "photox {} ({}, built {}) on {} {}, log file {}",
        env!("CARGO_PKG_VERSION"),
        env!("PX_GIT_HASH"),
        env!("PX_BUILD_DATE"),
        std::env::consts::OS,
        std::env::consts::ARCH,
        log_file
            .as_deref()
            .map_or("unavailable".into(), |p| p.display().to_string()),
    );
}

fn window_options() -> eframe::NativeOptions {
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../../../assets/icon.png"))
        .expect("embedded app icon is a valid PNG");
    eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1200.0, 800.0])
            .with_title("photox")
            .with_icon(icon),
        ..Default::default()
    }
}

/// Decode box for the first image, before the window exists; see `main`.
const START_DECODE_BOX: (u32, u32) = (1800, 1200);

fn main() -> eframe::Result {
    startup::mark();
    log_startup(px_app::logging::init());
    let path = match parse_launch(std::env::args_os().skip(1)) {
        Launch::Version => {
            println!("photox {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        Launch::Run(path) => path,
    };
    // The viewer exists before the window so decoding overlaps window creation. Its waker needs the egui context,
    // which only exists once the window does; results that arrive earlier are picked up by the first frame's poll.
    let context: Arc<OnceLock<egui::Context>> = Arc::default();
    let waker_context = Arc::clone(&context);
    let waker: px_app::Waker = Arc::new(move || {
        if let Some(ctx) = waker_context.get() {
            ctx.request_repaint();
        }
    });
    let mut viewer = px_app::Viewer::new(px_app::Settings::load(), waker);
    // The canvas size is unknown until the first layout. Start decoding now at an estimate:
    // the window at 150 % scaling. A decode at least 80 % of the real box is kept (see
    // px-app `Class::covers`), so this covers 100-200 % displays without a second decode.
    viewer.set_viewport(START_DECODE_BOX.0, START_DECODE_BOX.1);
    if let Some(path) = &path {
        viewer.open(path);
    }
    eframe::run_native(
        "photox",
        window_options(),
        Box::new(move |cc| {
            // Ignored when already set; the creation closure runs once.
            let _ = context.set(cc.egui_ctx.clone());
            Ok(Box::new(app::App::new(cc, viewer)))
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Launch {
        parse_launch(args.iter().map(OsString::from))
    }

    #[test]
    fn no_arguments_run_without_a_path() {
        assert_eq!(parse(&[]), Launch::Run(None));
    }

    #[test]
    fn the_first_argument_is_the_path() {
        assert_eq!(
            parse(&["a.jpg", "b.jpg"]),
            Launch::Run(Some(PathBuf::from("a.jpg")))
        );
    }

    #[test]
    fn version_flags_win_anywhere() {
        assert_eq!(parse(&["--version"]), Launch::Version);
        assert_eq!(parse(&["a.jpg", "-V"]), Launch::Version);
    }
}
