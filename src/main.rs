#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod cell_graphics;
mod close_ui;
mod config;
mod fonts;
mod history;
mod input;
mod launch_ui;
mod session;
mod settings_ui;
use clap::Parser;
use std::path::PathBuf;
mod model;
mod mouse;
mod process_tree;
mod shaping;
mod terminal;
mod transcript;
#[cfg(test)]
mod unicode_tests;
mod view;
use eframe::egui;
mod app;
mod instance;
use app::Desktop;

#[derive(Parser)]
#[command(version, about = "Native tabbed terminal")]
struct Args {
    #[arg(long)]
    config_dir: Option<PathBuf>,
    #[arg(long)]
    cwd: Option<PathBuf>,
    #[arg(long)]
    no_restore: bool,
    #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
    command: Vec<String>,
}
fn main() -> eframe::Result {
    let args = Args::parse();
    let profile = match config::profile_dir(args.config_dir.clone()) {
        Ok(path) => path,
        Err(e) => {
            eprintln!("{e:#}");
            std::process::exit(1);
        }
    };
    let initial_cwd = std::env::current_dir().unwrap_or_else(|_| profile.clone());
    let launch = instance::Launch {
        cwd: args.cwd.as_ref().map_or_else(
            || initial_cwd.clone(),
            |cwd| {
                if cwd.is_absolute() {
                    cwd.clone()
                } else {
                    initial_cwd.join(cwd)
                }
            },
        ),
        command: args.command.clone(),
    };
    let instance = match instance::start(&profile, launch) {
        Ok(instance::Startup::Forwarded) => return Ok(()),
        Ok(instance::Startup::Owner(instance)) => instance,
        Err(error) => {
            eprintln!("{error:#}");
            std::process::exit(1);
        }
    };
    eframe::run_native(
        "AstraTerm",
        eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_inner_size([1000.0, 650.0])
                .with_icon(
                    eframe::icon_data::from_png_bytes(include_bytes!("../assets/astraterm.png"))
                        .expect("embedded AstraTerm icon"),
                ),
            ..Default::default()
        },
        Box::new(move |cc| Ok(Box::new(Desktop::new(cc, args, profile, instance)))),
    )
}
