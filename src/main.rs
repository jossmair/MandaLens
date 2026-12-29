#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod annotations;
mod app;
mod capture;
mod capture_pdf;
mod config;
mod direct;
mod engine;
mod fusion_hd;
mod gpu;
mod icons;
mod language;
mod ocr;
mod paper;
mod perspective;
mod pipeline;
mod projection;
mod realesrgan;
mod restoration;
mod sr;
mod sr_gpu;
mod tiles;
mod toolbars;
mod ultra;
mod updates;
mod window;

use std::path::PathBuf;

#[derive(Default)]
pub struct Options {
    profile: Option<String>,
    image: Option<PathBuf>,
    fullscreen: bool,
    projector: Option<usize>,
    diagnostic: bool,
    portable: bool,
}

fn arguments() -> Result<Option<Options>, String> {
    let mut args = std::env::args_os().skip(1);
    let mut options = Options::default();
    while let Some(argument) = args.next() {
        let arg = argument.to_string_lossy();
        let mut value = || {
            args.next()
                .ok_or_else(|| format!("Valeur manquante après {arg}"))
        };
        match arg.as_ref() {
            "--profile" => {
                let id = value()?.to_string_lossy().into_owned();
                pipeline::profile(&id).ok_or_else(|| format!("Profil inconnu · {id}"))?;
                options.profile = Some(id);
            }
            "--image-test" => options.image = Some(value()?.into()),
            "--fullscreen" => options.fullscreen = true,
            "--projector" => {
                let index = value()?
                    .to_string_lossy()
                    .parse::<usize>()
                    .map_err(|_| "Numéro d’écran invalide")?;
                options.projector = Some(
                    index
                        .checked_sub(1)
                        .ok_or("Le premier écran porte le numéro 1")?,
                );
            }
            "--diagnostic" => options.diagnostic = true,
            "--portable" => options.portable = true,
            "--version" => {
                println!("MandaLens {}", env!("CARGO_PKG_VERSION"));
                return Ok(None);
            }
            "--help" | "-h" => {
                println!("MandaLens [--profile ID] [--image-test CHEMIN] [--fullscreen] [--projector N] [--diagnostic] [--portable] [--version]");
                return Ok(None);
            }
            _ => return Err(format!("Argument inconnu · {arg}")),
        }
    }
    Ok(Some(options))
}

fn main() -> eframe::Result<()> {
    let options = match arguments() {
        Ok(Some(options)) => options,
        Ok(None) => return Ok(()),
        Err(error) => {
            let _ = rfd::MessageDialog::new()
                .set_title("MandaLens")
                .set_description(error)
                .show();
            std::process::exit(2);
        }
    };
    let native = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_icon(icons::app_icon())
            .with_decorations(false)
            .with_inner_size([1060.0, 560.0])
            .with_maximized(!options.fullscreen)
            .with_min_inner_size([760.0, 480.0])
            .with_fullscreen(options.fullscreen),
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };
    eframe::run_native(
        "MandaLens",
        native,
        Box::new(move |cc| Ok(Box::new(app::App::new(cc, options)))),
    )
}
