use image::RgbaImage;
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

pub mod android;
pub mod directshow;
mod h264;
#[cfg(windows)]
mod mf;

#[derive(Clone, Debug)]
pub struct Camera {
    pub name: String,
    pub id: String,
}

#[derive(Clone, Debug)]
pub struct Mode {
    index: u32,
    pub width: u32,
    pub height: u32,
    fps: (u32, u32),
    format: String,
}

impl Mode {
    pub fn dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    pub fn rate(&self) -> Option<(u32, u32)> {
        let (mut a, mut b) = self.fps;
        if a == 0 || b == 0 {
            return None;
        }
        while b != 0 {
            (a, b) = (b, a % b);
        }
        Some((self.fps.0 / a, self.fps.1 / a))
    }

    pub fn format(&self) -> &str {
        &self.format
    }

    pub fn label(&self) -> String {
        let fps = f64::from(self.fps.0) / f64::from(self.fps.1.max(1));
        format!(
            "{} × {} · {:.2} i/s · {}",
            self.width, self.height, fps, self.format
        )
    }
}

#[cfg(windows)]
pub use mf::{cameras, modes};

pub struct Frame {
    pub image: RgbaImage,
    pub stream: u64,
    pub received: Instant,
}

#[derive(Default)]
pub struct Mailbox {
    pub latest: Option<Frame>,
    pub status: String,
    pub dropped: u64,
    pub captured: u64,
    pub terminal_error: Option<String>,
}

pub struct Capture {
    pub mailbox: Arc<Mutex<Mailbox>>,
    pub focus: Option<Arc<android::FocusControl>>,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
    wait_on_drop: bool,
}

impl Capture {
    pub fn start(
        camera: Camera,
        mode: Option<Mode>,
        auto_controls: bool,
        ui: eframe::egui::Context,
    ) -> Self {
        Self::spawn(camera.name, ui, true, move |cancel, emit| {
            mf::stream(&camera.id, mode.as_ref(), auto_controls, cancel, emit)
                .map_err(|error| error.to_string())
        })
    }

    pub fn start_android(options: android::Options, ui: eframe::egui::Context) -> Self {
        let focus = Arc::new(android::FocusControl::new(options));
        let worker_focus = Arc::clone(&focus);
        let mut capture = Self::spawn(
            "Téléphone Android".into(),
            ui,
            false,
            move |cancel, emit| android::stream(options, cancel, &worker_focus, emit),
        );
        capture.focus = Some(focus);
        capture
    }

    fn spawn(
        name: String,
        ui: eframe::egui::Context,
        reconnect: bool,
        mut stream_video: impl FnMut(&AtomicBool, &mut dyn FnMut(RgbaImage)) -> Result<(), String>
            + Send
            + 'static,
    ) -> Self {
        let mailbox = Arc::new(Mutex::new(Mailbox::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let output = Arc::clone(&mailbox);
        let cancel = Arc::clone(&stop);
        let worker = thread::spawn(move || {
            let mut connected = false;
            let mut stream = 0_u64;
            while !cancel.load(Ordering::Relaxed) {
                stream = stream.wrapping_add(1);
                let result = stream_video(&cancel, &mut |image| {
                    let received = Instant::now();
                    if let Ok(mut state) = output.lock() {
                        if state
                            .latest
                            .replace(Frame {
                                image,
                                received,
                                stream,
                            })
                            .is_some()
                        {
                            state.dropped += 1;
                        }
                        state.captured += 1;
                        if !connected {
                            state.status = format!("Flux actif · {name}");
                            connected = true;
                        }
                    }
                    ui.request_repaint();
                });
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                connected = false;
                if let Ok(mut state) = output.lock() {
                    state.latest = None;
                    if !reconnect {
                        state.terminal_error = Some(
                            result
                                .err()
                                .unwrap_or_else(|| "Téléphone déconnecté.".into()),
                        );
                        ui.request_repaint();
                        break;
                    }
                    state.status = match result {
                        Ok(()) => "Flux interrompu. Reconnexion…".into(),
                        Err(error) => format!("Reconnexion · {error}"),
                    };
                }
                ui.request_repaint();
                for _ in 0..15 {
                    if cancel.load(Ordering::Relaxed) {
                        break;
                    }
                    thread::sleep(Duration::from_millis(100));
                }
            }
        });
        Self {
            mailbox,
            focus: None,
            stop,
            worker: Some(worker),
            wait_on_drop: !reconnect,
        }
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    pub fn stopping(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    pub fn finished(&self) -> bool {
        self.worker.as_ref().is_none_or(JoinHandle::is_finished)
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.stop();
        if self.wait_on_drop {
            if let Some(worker) = self.worker.take() {
                let _ = worker.join();
            }
        }
    }
}

#[cfg(test)]
mod host {
    use super::*;

    #[test]
    #[ignore = "Diagnostic des périphériques de l’hôte"]
    fn inventaire_hote() {
        let cameras = cameras().expect("Échec de l’inventaire Media Foundation");
        println!("Media Foundation : {} caméra(s)", cameras.len());
        println!("DirectShow : {:?}", directshow::inspect(false));
        for camera in cameras {
            println!(
                "{} : {:?}",
                camera.name,
                modes(&camera.id).map(|list| list.iter().map(Mode::label).collect::<Vec<_>>())
            );
            let name = camera.name.clone();
            let (send, receive) = std::sync::mpsc::channel();
            thread::spawn(move || {
                let stop = AtomicBool::new(false);
                let started = Instant::now();
                let mut first_frame = None;
                let mut count = 0;
                let first = mf::stream(&camera.id, None, false, &stop, |image| {
                    let initial = *first_frame.get_or_insert_with(Instant::now);
                    count += 1;
                    let elapsed = initial.elapsed();
                    if elapsed >= Duration::from_secs(3) {
                        let report = format!(
                            "{} × {} · première trame {:.0} ms · {} intervalles en {:.2} s · {:.2} i/s",
                            image.width(), image.height(), started.elapsed().saturating_sub(elapsed).as_secs_f64()*1000.0,
                            count - 1, elapsed.as_secs_f64(), f64::from(count-1)/elapsed.as_secs_f64()
                        );
                        let _ = send.send(Ok(report));
                        stop.store(true, Ordering::Relaxed);
                    }
                });
                if let Err(error) = first {
                    let _ = send.send(Err(error.to_string()));
                }
            });
            println!(
                "{name} · acquisition : {:?}",
                receive.recv_timeout(Duration::from_secs(8))
            );
        }
    }
}

#[cfg(test)]
mod mode_tests {
    use super::Mode;

    #[test]
    fn frequencies_keep_fractional_camera_rates() {
        let mut mode = Mode {
            index: 0,
            width: 1920,
            height: 1080,
            fps: (60000, 2002),
            format: "NV12".into(),
        };
        assert_eq!(mode.rate(), Some((30000, 1001)));
        mode.fps = (60, 2);
        assert_eq!(mode.rate(), Some((30, 1)));
        mode.fps = (30, 0);
        assert_eq!(mode.rate(), None);
    }
}
