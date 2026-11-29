use image::RgbaImage;
use std::{
    fs,
    os::windows::process::CommandExt,
    path::PathBuf,
    process::{Command, Stdio},
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant, SystemTime},
};

const EXECUTABLE: &str = "realesrgan-ncnn-vulkan.exe";
const MODEL: &str = "realesrgan-x4plus";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn bundle() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let bundle = exe.parent()?.join("models").join("realesrgan");
    let weights = bundle.join("models");
    (bundle.join(EXECUTABLE).is_file()
        && weights.join(format!("{MODEL}.param")).is_file()
        && weights.join(format!("{MODEL}.bin")).is_file())
    .then_some(bundle)
}

pub fn available() -> bool {
    bundle().is_some()
}

struct Scratch(PathBuf);

impl Scratch {
    fn create() -> std::io::Result<Self> {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let timestamp = SystemTime::UNIX_EPOCH
            .elapsed()
            .unwrap_or_default()
            .as_nanos();
        let sequence = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "mandalens-esrgan-{}-{timestamp}-{sequence}",
            std::process::id()
        ));
        fs::create_dir(&path)?;
        Ok(Self(path))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub fn enhance(image: &RgbaImage) -> Result<RgbaImage, String> {
    let bundle = bundle().ok_or("Pack Real-ESRGAN officiel absent (models/realesrgan)")?;
    let scratch = Scratch::create().map_err(|e| e.to_string())?;
    let input = scratch.0.join("input.png");
    let output = scratch.0.join("output.png");
    image.save(&input).map_err(|e| e.to_string())?;
    let mut worker = Command::new(bundle.join(EXECUTABLE))
        .current_dir(&bundle)
        .creation_flags(CREATE_NO_WINDOW)
        .arg("-i")
        .arg(input)
        .arg("-o")
        .arg(&output)
        .arg("-m")
        .arg(bundle.join("models"))
        .args(["-n", MODEL, "-s", "4", "-t", "128"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Démarrage de Real-ESRGAN · {e}"))?;
    let start = Instant::now();
    let status = loop {
        match worker.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if start.elapsed() < Duration::from_secs(90) => {
                std::thread::sleep(Duration::from_millis(30));
            }
            ticket => {
                let _ = worker.kill();
                let _ = worker.wait();
                return Err(match ticket {
                    Err(error) => format!("Real-ESRGAN · {error}"),
                    _ => "Real-ESRGAN · délai de 90 s dépassé".into(),
                });
            }
        }
    };
    if !status.success() {
        return Err(format!("Real-ESRGAN Vulkan · {status}"));
    }
    let expected = (image.width() * 4, image.height() * 4);
    if image::image_dimensions(&output).map_err(|e| format!("Sortie Real-ESRGAN · {e}"))?
        != expected
    {
        return Err("Dimensions Real-ESRGAN inattendues".into());
    }
    image::open(output)
        .map(|frame| frame.into_rgba8())
        .map_err(|e| e.to_string())
}
