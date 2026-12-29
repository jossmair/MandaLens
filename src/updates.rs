use crate::{
    icons::{self, Icon},
    language::tr,
};
use eframe::egui;
use std::{
    os::windows::process::CommandExt,
    path::PathBuf,
    process::Command,
    sync::mpsc::{self, Receiver},
};

pub(crate) fn store_edition() -> bool {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("AppxManifest.xml").is_file()))
        .unwrap_or(false)
}

const VERSION: &str = env!("CARGO_PKG_VERSION");
#[derive(Clone)]
struct Release {
    tag: String,
    hash: String,
    size: u64,
    path: PathBuf,
}
fn version(tag: &str) -> Option<[u32; 3]> {
    let parts = tag
        .strip_prefix('v')?
        .split('.')
        .map(|s| {
            if !s.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            s.parse().ok()
        })
        .collect::<Option<Vec<_>>>()?;
    parts.try_into().ok()
}
fn parse(line: &str) -> Option<Release> {
    let mut fields = line.trim().split('|');
    let tag = fields.next()?;
    version(tag)?;
    let hash = fields.next()?.strip_prefix("sha256:")?;
    if hash.len() != 64 || !hash.bytes().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let size = fields.next()?.parse().ok()?;
    if size == 0 || fields.next().is_some() {
        return None;
    }
    let path = std::env::temp_dir().join(format!(
        "MandaLens-{tag}-{}-{}.zip",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?
            .as_nanos()
    ));
    Some(Release {
        tag: tag.into(),
        hash: hash.into(),
        size,
        path,
    })
}
fn helper(phase: &str, release: Option<&Release>) -> Option<Command> {
    if store_edition() {
        return None;
    }
    let mut cmd = Command::new(
        PathBuf::from(std::env::var_os("SystemRoot")?)
            .join(r"System32\WindowsPowerShell\v1.0\powershell.exe"),
    );
    cmd.creation_flags(0x08000000)
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            include_str!("update.ps1"),
        ])
        .env("ML_PHASE", phase);
    if let Some(r) = release {
        cmd.env("ML_TAG", &r.tag)
            .env("ML_HASH", &r.hash)
            .env("ML_FILE", &r.path)
            .env("ML_PID", std::process::id().to_string())
            .env("ML_ROOT", std::env::current_exe().ok()?.parent()?);
    }
    Some(cmd)
}
#[derive(Default)]
enum State {
    #[default]
    Idle,
    Current,
    Available(Release),
    Ready(Release),
    Error,
    Invalid,
}
#[derive(Default)]
pub struct Updates {
    state: State,
    task: Option<Receiver<State>>,
    started: bool,
}
impl Updates {
    fn run(&mut self, ctx: &egui::Context, download: Option<Release>) {
        let (tx, rx) = mpsc::channel();
        self.task = Some(rx);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let result = if let Some(r) = download {
                let output = helper("download", Some(&r)).and_then(|mut c| c.output().ok());
                if output.as_ref().is_some_and(|o| o.status.success()) {
                    State::Ready(r)
                } else {
                    let _ = std::fs::remove_file(&r.path);
                    if output.is_some_and(|o| o.status.code() == Some(12)) {
                        State::Invalid
                    } else {
                        State::Error
                    }
                }
            } else {
                match helper("check", None)
                    .and_then(|mut c| c.output().ok())
                    .filter(|o| o.status.success())
                    .and_then(|o| parse(&String::from_utf8_lossy(&o.stdout)))
                {
                    Some(r)
                        if version(&r.tag) > version(concat!("v", env!("CARGO_PKG_VERSION"))) =>
                    {
                        State::Available(r)
                    }
                    Some(_) => State::Current,
                    None => State::Error,
                }
            };
            let _ = tx.send(result);
            ctx.request_repaint();
        });
    }
    pub fn tick(&mut self, ctx: &egui::Context, auto: bool) -> bool {
        if store_edition() {
            return false;
        }
        if !self.started {
            self.started = true;
            if auto {
                self.run(ctx, None)
            }
        }
        if let Some(task) = &self.task {
            match task.try_recv() {
                Ok(state) => {
                    self.state = state;
                    self.task = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.state = State::Error;
                    self.task = None;
                }
                _ => {}
            }
        }
        matches!(self.state, State::Available(_) | State::Ready(_))
    }
    pub fn show(&mut self, ui: &mut egui::Ui, auto: &mut bool) {
        if store_edition() {
            super::app::system_card(ui, Icon::Rotate, "Microsoft Store", |ui| {
                ui.label(tr("Version installée"));
                ui.strong(format!("v{VERSION}"));
                ui.label(tr("Les mises à jour sont gérées par Microsoft Store."));
                ui.hyperlink_to(
                    "Microsoft Store",
                    "ms-windows-store://pdp/?productid=9N10LXW58KB9",
                );
            });
            return;
        }
        let ctx = ui.ctx().clone();
        super::app::system_card(ui, Icon::Rotate, "MandaLens Windows", |ui| {
            ui.horizontal(|ui| {
                ui.label(tr("Version installée"));
                ui.strong(format!("v{VERSION}"));
            });
            let busy = self.task.is_some();
            let (label, action) = match &self.state {
                State::Available(r) => {
                    ui.colored_label(
                        ui.visuals().selection.stroke.color,
                        format!(
                            "{}  ·  {}  ·  {:.1} MB",
                            tr("Nouvelle version"),
                            r.tag,
                            r.size as f64 / 1e6
                        ),
                    );
                    if busy {
                        let bytes = r.path.metadata().map_or(0, |m| m.len());
                        ui.add(
                            egui::ProgressBar::new(bytes as f32 / r.size as f32).show_percentage(),
                        );
                    }
                    ("Télécharger", Some(r.clone()))
                }
                State::Ready(r) => {
                    ui.strong(format!(
                        "{}  ·  {}  ·  SHA-256 ✓",
                        r.tag,
                        tr("Archive vérifiée")
                    ));
                    ui.label(tr("Enregistre tes captures avant le redémarrage."));
                    ("Installer et redémarrer", Some(r.clone()))
                }
                _ => {
                    if !busy {
                        match self.state {
                            State::Current => {
                                ui.strong(tr("MandaLens est à jour"));
                            }
                            State::Invalid => {
                                ui.label(tr("Archive non conforme. Installation annulée."));
                            }
                            State::Error => {
                                ui.label(tr("Échec de la mise à jour. Vérifie ta connexion ou utilise GitHub."));
                            }
                            _ => {}
                        }
                    }
                    ("Rechercher une mise à jour", None)
                }
            };
            if busy {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(tr(if action.is_some() {
                        "Téléchargement et vérification…"
                    } else {
                        "Recherche en cours…"
                    }));
                });
            } else {
                let button = icons::named_button(ui, Icon::Rotate, label)
                    .fill(ui.visuals().selection.bg_fill)
                    .min_size(egui::vec2(0., 40.));
                if ui.add(button).clicked() {
                    if matches!(self.state, State::Ready(_)) {
                        if helper("install", action.as_ref())
                            .and_then(|mut c| c.spawn().ok())
                            .is_some()
                        {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        } else {
                            self.state = State::Error;
                        }
                    } else {
                        self.run(&ctx, action)
                    }
                }
            }
            ui.hyperlink_to(
                tr("Voir les nouveautés sur GitHub"),
                "https://github.com/jossmair/MandaLens/releases/latest",
            );
        });
        super::app::system_card(ui, Icon::Gear, "Préférences", |ui| {
            ui.checkbox(auto, tr("Vérifier au démarrage"));
            ui.label(tr(
                "Seule la recherche est automatique. Tu choisis quand installer.",
            ));
        });
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stable_only() {
        assert!(version("v0.18.0") > version("v0.9.9"));
        for bad in ["v0.18.0-beta", "v1.2", "v1.2.3/../", "v1.2.3.4"] {
            assert!(version(bad).is_none())
        }
        assert!(parse("v1.2.3|sha256:abc|10").is_none());
        assert!(parse(&format!("v1.2.3|sha256:{}|100", "a".repeat(64))).is_some());
    }
}
