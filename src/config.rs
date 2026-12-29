use crate::pipeline::Settings;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Config {
    pub auto_updates: bool,
    pub language: crate::language::Language,
    pub comparison: crate::app::Comparison,
    pub export: crate::app::Export,
    pub format: PhotoFormat,
    pub engine: crate::gpu::Engine,
    pub camera: String,
    pub android_camera: crate::capture::android::Options,
    pub phone_full_resolution: Option<bool>,
    pub auto_controls: Option<bool>,
    pub mode: String,
    pub profile: String,
    pub burst_size: Option<u32>,
    pub filters: Settings,
    pub light: bool,
    pub rail_collapsed: bool,
    pub frozen_tools_collapsed: bool,
    pub compact_frozen_layout: bool,
    pub toolbar_collapsed: bool,
    pub toolbars: Vec<crate::toolbars::Placement>,
    pub destination: Option<PathBuf>,
    pub projector: usize,
    pub projection_zoom: Option<f32>,
    pub custom: BTreeMap<String, Settings>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize, Serialize)]
pub enum PhotoFormat {
    #[default]
    Png,
    Jpeg,
    Bmp,
    Webp,
}

impl PhotoFormat {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
            Self::Bmp => "bmp",
            Self::Webp => "webp",
        }
    }
}

fn writable(dir: &Path) -> io::Result<()> {
    let config = dir.join("config");
    fs::create_dir_all(&config)?;
    let probe = config.join(format!(".test-{}", std::process::id()));
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)?;
    fs::remove_file(probe)
}

pub fn directory(portable: bool) -> io::Result<PathBuf> {
    let exe = std::env::current_exe()?;
    let dir = exe
        .parent()
        .ok_or_else(|| io::Error::other("Dossier de l’exécutable absent"))?;
    match writable(dir) {
        Ok(()) => Ok(dir.to_owned()),
        Err(error) if portable => Err(error),
        Err(_) => {
            let fallback = std::env::var_os("LOCALAPPDATA")
                .ok_or_else(|| io::Error::other("Dossier utilisateur introuvable"))?;
            let dir = PathBuf::from(fallback).join("MandaLens");
            writable(&dir)?;
            Ok(dir)
        }
    }
}

pub fn load(dir: &Path) -> Result<Config, String> {
    let config = dir.join("config");
    let bytes = match fs::read(config.join("mandalens.json")).or_else(|error| {
        if error.kind() == io::ErrorKind::NotFound {
            fs::read(config.join("visualisator.json"))
        } else {
            Err(error)
        }
    }) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Config::default()),
        Err(error) => return Err(error.to_string()),
    };
    serde_json::from_slice(&bytes).map_err(|error| error.to_string())
}

pub fn save(dir: &Path, config: &Config) -> io::Result<()> {
    let path = dir.join("config").join("mandalens.json");
    let temp = path.with_extension(format!("{}.tmp", std::process::id()));
    let result = (|| {
        let mut file = fs::File::create(&temp)?;
        serde_json::to_writer_pretty(&mut file, config)?;
        file.flush()?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp, &path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn configuration_replaces_existing_file() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("visualisator-{}-{stamp}", std::process::id()));
        writable(&dir).unwrap();
        let mut cfg = Config {
            profile: "crayon".into(),
            mode: "1280 × 720 · 30.00 i/s · NV12".into(),
            format: PhotoFormat::Webp,
            export: crate::app::Export::Annotee,
            comparison: crate::app::Comparison::Juxtaposee,
            ..Config::default()
        };
        save(&dir, &cfg).unwrap();
        fs::rename(
            dir.join("config/mandalens.json"),
            dir.join("config/visualisator.json"),
        )
        .unwrap();
        assert_eq!(load(&dir).unwrap().profile, "crayon");
        cfg.profile = "original".into();
        save(&dir, &cfg).unwrap();
        let restored = load(&dir).unwrap();
        assert_eq!(restored.profile, "original");
        assert_eq!(restored.mode, cfg.mode);
        assert_eq!(restored.format, cfg.format);
        assert_eq!(restored.export, cfg.export);
        assert_eq!(restored.comparison, cfg.comparison);
        save(&dir, &cfg).unwrap();
        fs::remove_file(dir.join("config").join("mandalens.json")).unwrap();
        fs::remove_file(dir.join("config/visualisator.json")).unwrap();
        fs::remove_dir(dir.join("config")).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
