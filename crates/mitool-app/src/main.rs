#![cfg_attr(
    all(not(debug_assertions), target_os = "windows"),
    windows_subsystem = "windows"
)]

use clap::Parser;
use mitool_app::cli::{run_cli, Cli};
use mitool_app::icons::generate_window_icon;
use mitool_app::MiToolApp;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let cli = Cli::parse();
    if cli.cli || cli.command.is_some() {
        return run_cli(cli);
    }

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("MiTool-RS — Unified Xiaomi Toolkit")
            .with_icon(generate_window_icon())
            .with_inner_size([1160.0, 760.0])
            .with_min_inner_size([360.0, 520.0]),
        ..Default::default()
    };

    eframe::run_native(
        "MiTool-RS",
        options,
        Box::new(|cc| Ok(Box::new(MiToolApp::new(cc)))),
    )
    .map_err(|e| format!("GUI error: {e}").into())
}
