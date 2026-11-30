//! TTRPG CORE client. Portable: everything it writes stays in `data/` next
//! to the executable (see ADR-0016).

// A window app in every build: no console opens next to it. `ttrpg-core.exe mcp`
// still talks over stdio, since the agent that starts it gives it pipes.
#![windows_subsystem = "windows"]

mod api;
mod app;
mod backend;
mod i18n;
mod identity;
mod images;
mod invite;
mod live;
mod map;
mod mcp;
mod paths;
mod remote;
mod server;
mod settings;
mod system;
mod theme;
mod ui;
mod wiki;

use anyhow::{Context, Result, anyhow};
use eframe::egui;

use crate::app::{App, LaunchOptions};
use crate::paths::DataDirs;

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let dirs = DataDirs::beside_exe()?;
    dirs.create_all()
        .with_context(|| format!("create data folder {}", dirs.root.display()))?;
    if args.first().map(String::as_str) == Some("mcp") {
        // `ttrpg-core.exe mcp`: MCP server on stdio for AI agents writing systems.
        return mcp::serve(&dirs.systems);
    }
    let opts = LaunchOptions::parse(args)?;
    if let Err(err) = system::template::install_example_if_empty(&dirs.systems) {
        eprintln!("install the example system: {err:#}");
    }

    // Libraries and child processes that need scratch space must not leave
    // the app folder, so point the temp variables into it.
    // SAFETY: nothing else runs yet: no threads exist that could read the
    // environment concurrently.
    unsafe {
        for var in ["TMP", "TEMP", "TMPDIR"] {
            std::env::set_var(var, &dirs.tmp);
        }
    }

    let native = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("TTRPG CORE")
            // The top bar draws its own window controls (see ui::chrome).
            .with_decorations(false)
            .with_inner_size([1440.0, 900.0])
            .with_min_inner_size([960.0, 640.0]),
        ..Default::default()
    };
    eframe::run_native(
        "TTRPG CORE",
        native,
        Box::new(move |cc| Ok(Box::new(App::new(cc, dirs, opts)))),
    )
    .map_err(|err| anyhow!("run the window: {err}"))
}
