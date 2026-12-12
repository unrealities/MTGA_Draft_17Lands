//! MTGA Draft Tool, egui front end. See `rust/README.md`.

mod catalog;
mod cli;
mod draft;
mod images;
mod live;
mod session;
mod theme;
mod ui;

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use eframe::egui;
use mtga_core::paths::Paths;

fn main() -> eframe::Result {
    let args = match cli::Args::parse(std::env::args().skip(1)) {
        Ok(args) => args,
        Err(err) => {
            eprintln!("mtga_app: {err}\n\n{}", cli::USAGE);
            std::process::exit(2);
        }
    };
    if args.help {
        println!("{}", cli::USAGE);
        return Ok(());
    }

    // Do not open the Python app's data directory implicitly. An explicit demo
    // or sets directory is the user's opt-in to loading local data; otherwise
    // we start offline in waiting mode.
    let sets_dir: Option<PathBuf> = args.sets_dir.clone().or_else(|| {
        args.demo.as_ref().and_then(|p| p.parent()).map(|p| {
            if p.as_os_str().is_empty() {
                PathBuf::from(".")
            } else {
                p.to_path_buf()
            }
        })
    });
    let mut files = sets_dir.as_deref().map_or_else(Vec::new, catalog::scan_dir);
    if let Some(demo) = &args.demo {
        // The demo file may not follow the naming scheme; list it anyway.
        if !files.iter().any(|f| f.path == *demo) {
            let name = demo
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let (set, event, users) = catalog::parse_dataset_filename(&name)
                .unwrap_or_else(|| (name.clone(), "Demo".to_string(), String::new()));
            files.insert(
                0,
                catalog::DatasetFile {
                    path: demo.clone(),
                    set,
                    event,
                    users,
                },
            );
        }
    }
    let seed = args.seed.unwrap_or_else(|| {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(1, |d| d.as_nanos() as u64)
    });
    let live = args
        .log
        .zip(args.state_dir)
        .map(|(log, state)| live::Config {
            log,
            state_paths: Paths::new(&state, &state),
            files: files.clone(),
        });
    let config = ui::Config {
        files,
        initial: args.demo.clone(),
        demo: args.demo.as_ref().map(|_| ui::DemoOptions {
            pool: args.pool.unwrap_or(cli::DEFAULT_POOL),
            seed,
        }),
        live,
        overlay: args.overlay,
        // The image cache is disposable and is created lazily only after an
        // explicitly loaded dataset asks for a card image.
        image_dir: std::env::temp_dir().join("mtga-draft-tool-card-images"),
    };

    let viewport = if args.overlay {
        egui::ViewportBuilder::default()
            .with_title("MTGA Draft Overlay")
            .with_app_id("mtga-draft-tool-overlay")
            .with_inner_size([410.0, 500.0])
            .with_min_inner_size([310.0, 260.0])
    } else {
        egui::ViewportBuilder::default()
            .with_title("MTGA Draft Tool")
            .with_app_id("mtga-draft-tool")
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([760.0, 480.0])
    };
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        "MTGA Draft Tool",
        options,
        Box::new(|cc| Ok(Box::new(ui::MtgaApp::new(cc, config)))),
    )
}
