use super::h264::Decoder;
use image::{ImageDecoder, RgbaImage};
use serde::{Deserialize, Serialize};
use std::{
    io::{self, Cursor, Read, Write},
    net::{Ipv4Addr, Shutdown, TcpStream},
    os::windows::process::CommandExt,
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering::Relaxed},
        Mutex,
    },
    thread,
    time::{Duration, Instant},
};

const VERSION: &str = "5.0.1";
const MAX_PACKET: usize = 8 * 1024 * 1024;
const COMMAND_TIMEOUT: Duration = Duration::from_secs(12);
const STREAM_TIMEOUT: Duration = Duration::from_secs(8);
const CONFIG: u64 = 1 << 62;
const KEY: u64 = 1 << 61;
const FOCUS_REPORT: u64 = 0x7000_0000_0000_0000;
const FOCUS_EXTENSION: u64 = 4 << 32;
const FOCUS_SUPPORTED: u64 = 2 << 32;
const AUTO_FOCUS: u8 = 255;

#[derive(Clone, Copy, Default, PartialEq, Deserialize, Serialize)]
pub enum Facing {
    #[default]
    Back,
    Front,
}

#[derive(Clone, Copy, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct Options {
    pub facing: Facing,
    pub max_size: u32,
    pub fps: u32,
    pub autofocus: bool,
    pub focus: u8,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            facing: Facing::Back,
            max_size: 1920,
            fps: 30,
            autofocus: true,
            focus: 30,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FocusAvailability {
    Waiting,
    Unsupported,
    Available,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PhotoFocus {
    Auto,
    Manual(u8),
    Distance(f32),
}

pub struct FocusControl {
    availability: AtomicU8,
    requested: AtomicU8,
    serial: Mutex<Option<String>>,
    measured: Mutex<Option<(f32, Instant)>>,
}

impl FocusControl {
    pub fn new(options: Options) -> Self {
        let control = Self {
            availability: AtomicU8::new(FocusAvailability::Waiting as u8),
            requested: AtomicU8::new(AUTO_FOCUS),
            serial: Mutex::new(None),
            measured: Mutex::new(None),
        };
        control.request(options);
        control
    }

    pub fn availability(&self) -> FocusAvailability {
        match self.availability.load(Relaxed) {
            value if value == FocusAvailability::Available as u8 => FocusAvailability::Available,
            value if value == FocusAvailability::Unsupported as u8 => {
                FocusAvailability::Unsupported
            }
            _ => FocusAvailability::Waiting,
        }
    }

    pub fn serial(&self) -> Option<String> {
        self.serial.lock().ok()?.clone()
    }

    pub fn photo_focus(&self, options: Options) -> PhotoFocus {
        if self.availability() == FocusAvailability::Available {
            if !options.autofocus {
                return PhotoFocus::Manual(options.focus.min(100));
            }
            if let Some((distance, recorded)) = self.measured.lock().ok().and_then(|sample| *sample)
            {
                if recorded.elapsed() <= Duration::from_secs(1) {
                    return PhotoFocus::Distance(distance);
                }
            }
        }
        PhotoFocus::Auto
    }

    pub fn request(&self, options: Options) {
        let value = if options.autofocus {
            AUTO_FOCUS
        } else {
            options.focus.min(100)
        };
        self.requested.store(value, Relaxed);
    }
}

#[derive(Default)]
pub struct FocusSweep {
    started: Option<std::time::Instant>,
    baseline: f32,
    scene: [f32; 16],
    best: Option<(u8, f32)>,
    index: usize,
}

pub enum FocusStep {
    Wait,
    Try(u8),
    Done(Option<u8>),
}

impl FocusSweep {
    pub fn measure(&mut self, frame: &image::RgbaImage, stamp: std::time::Instant) -> FocusStep {
        const DISTANCES: [u8; 8] = [0, 12, 24, 38, 54, 70, 85, 100];
        if self
            .started
            .is_some_and(|s| stamp.saturating_duration_since(s).as_millis() < 360)
        {
            return FocusStep::Wait;
        }
        let (w, h) = frame.dimensions();
        if w < 64 || h < 64 {
            return FocusStep::Done(None);
        }
        let crop = image::imageops::crop_imm(frame, w / 4, h / 4, w / 2, h / 2).to_image();
        let small = image::imageops::resize(&crop, 160, 120, image::imageops::FilterType::Triangle);
        let level = |x: u32, y: u32| f32::from(crate::pipeline::luma(&small[(x, y)].0));
        let mut scene = [0.0; 16];
        let mut detail = 0.0;
        let mut count = 0;
        for y in 2..118 {
            for x in 2..158 {
                let here = level(x, y);
                let index = ((y / 30) * 4 + x / 40) as usize;
                scene[index] += here / 1200.0;
                let strength = (level(x + 1, y) - level(x - 1, y))
                    .abs()
                    .max((level(x, y + 1) - level(x, y - 1)).abs());
                if strength > 4.0 {
                    detail += (strength - 4.0).min(55.0).powi(2);
                    count += 1;
                }
            }
        }
        if self.started.is_none() {
            if count < 45 {
                return FocusStep::Done(None);
            }
            self.baseline = detail;
            self.scene = scene;
        } else {
            let change = self
                .scene
                .iter()
                .zip(scene)
                .map(|(a, b)| (a - b).abs())
                .sum::<f32>()
                / 16.0;
            if change > 16.0 {
                return FocusStep::Done(None);
            }
            let focus = DISTANCES[self.index - 1];
            if self.best.is_none_or(|(_, prior)| detail > prior) {
                self.best = Some((focus, detail));
            }
        }
        if let Some(&focus) = DISTANCES.get(self.index) {
            self.index += 1;
            self.started = Some(std::time::Instant::now());
            FocusStep::Try(focus)
        } else {
            FocusStep::Done(
                self.best
                    .filter(|(_, score)| *score >= self.baseline * 1.06)
                    .map(|(focus, _)| focus),
            )
        }
    }
}

fn tools_folder() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|error| error.to_string())?;
    let folder = exe.with_file_name("android");
    if [
        "adb.exe",
        "AdbWinApi.dll",
        "AdbWinUsbApi.dll",
        "scrcpy-server",
    ]
    .iter()
    .all(|name| folder.join(name).is_file())
    {
        Ok(folder)
    } else {
        Err("Les fichiers Android sont absents. Décompressez l’archive portable complète.".into())
    }
}

struct Adb {
    folder: PathBuf,
    serial: Option<String>,
}

impl Adb {
    fn command(&self) -> Command {
        let mut command = Command::new(self.folder.join("adb.exe"));
        command
            .creation_flags(0x0800_0000)
            .env_remove("ADB_SERVER_SOCKET")
            .env_remove("ANDROID_ADB_SERVER_ADDRESS")
            .env_remove("ANDROID_ADB_SERVER_PORT")
            .env_remove("ADB_SERVER_PORT")
            .stdin(Stdio::null());
        if let Some(serial) = &self.serial {
            command.args(["-s", serial]);
        } else {
            command.arg("-d");
        }
        command
    }

    fn run(&self, args: &[&str], stop: &AtomicBool) -> Result<String, String> {
        self.run_with_timeout(args, stop, COMMAND_TIMEOUT)
    }

    fn run_with_timeout(
        &self,
        args: &[&str],
        stop: &AtomicBool,
        timeout: Duration,
    ) -> Result<String, String> {
        if stop.load(Relaxed) {
            return Err("Connexion USB arrêtée.".into());
        }
        let mut process = self
            .command()
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| format!("ADB · {error}"))?;
        let started = Instant::now();
        loop {
            if stop.load(Relaxed) || started.elapsed() > timeout {
                let _ = process.kill();
                let _ = process.wait();
                return Err("La commande USB a été interrompue ou a dépassé son délai.".into());
            }
            match process.try_wait() {
                Ok(Some(_)) => break,
                Ok(None) => thread::sleep(Duration::from_millis(25)),
                Err(error) => {
                    let _ = process.kill();
                    let _ = process.wait();
                    return Err(error.to_string());
                }
            }
        }
        let output = process
            .wait_with_output()
            .map_err(|error| error.to_string())?;
        let stdout = String::from_utf8_lossy(&output.stdout);
        if output.status.success() {
            Ok(stdout.trim().to_owned())
        } else {
            let stderr = String::from_utf8_lossy(&output.stderr);
            Err(adb_message(&stderr))
        }
    }
}

const MAX_PHOTO_BYTES: u64 = 48 * 1024 * 1024;

pub fn photo(
    options: Options,
    focus: PhotoFocus,
    serial: String,
    stop: &AtomicBool,
) -> Result<RgbaImage, String> {
    let adb = Adb {
        folder: tools_folder()?,
        serial: Some(serial),
    };
    static NEXT_PHOTO: AtomicU32 = AtomicU32::new(0);
    let remote = format!(
        "/data/local/tmp/mandalens-photo-{:08x}-{:08x}.jar",
        std::process::id(),
        NEXT_PHOTO.fetch_add(1, Relaxed)
    );
    let server = adb.folder.join("scrcpy-server");
    let path = server
        .to_str()
        .ok_or("Chemin du module Android illisible.")?;
    let connection = Connection {
        adb,
        photo: Some(remote.replace(".jar", ".jpg")),
        remote,
        port: None,
        process: None,
    };
    connection
        .adb
        .run(&["push", path, &connection.remote], stop)?;
    let facing = match options.facing {
        Facing::Front => "front",
        Facing::Back => "back",
    };
    let focus = match focus {
        PhotoFocus::Auto => "-1".into(),
        PhotoFocus::Manual(value) => value.to_string(),
        PhotoFocus::Distance(value) => format!("distance:{value}"),
    };
    let photo = connection.photo.as_deref().unwrap();
    let shot = connection.adb.run_with_timeout(
        &[
            "shell",
            "-T",
            &format!("CLASSPATH={}", connection.remote),
            "app_process",
            "/",
            "com.genymobile.scrcpy.MandaLensPhoto",
            facing,
            &focus,
            photo,
            ">/dev/null",
            "2>/dev/null",
        ],
        stop,
        Duration::from_secs(27),
    );
    if let Err(error) = shot {
        return Err(if error.trim() == "ADB ·" {
            "L’objectif du téléphone ne fournit pas de photo compatible.".into()
        } else {
            error
        });
    }
    let mut process = connection
        .adb
        .command()
        .args(["exec-out", "cat", photo])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("Photo Android · {error}"))?;
    let stdout = process.stdout.take().ok_or("Réception JPEG indisponible")?;
    let stderr = process.stderr.take().ok_or("Journal JPEG indisponible")?;
    let output = thread::scope(|scope| {
        let read_jpeg = scope.spawn(move || {
            let mut bytes = Vec::new();
            stdout.take(MAX_PHOTO_BYTES + 1).read_to_end(&mut bytes)?;
            Ok::<_, io::Error>(bytes)
        });
        let read_errors = scope.spawn(move || {
            let mut bytes = Vec::new();
            stderr.take(8192).read_to_end(&mut bytes).ok();
            bytes
        });
        let start = Instant::now();
        let status = loop {
            if stop.load(Relaxed) || start.elapsed() > Duration::from_secs(12) {
                let _ = process.kill();
                let _ = process.wait();
                return Err("Le transfert de la photo a dépassé le délai.".into());
            }
            match process.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) => thread::sleep(Duration::from_millis(25)),
                Err(error) => {
                    let _ = process.kill();
                    let _ = process.wait();
                    return Err(error.to_string());
                }
            }
        };
        let bytes = read_jpeg
            .join()
            .map_err(|_| "Lecture du JPEG interrompue")?
            .map_err(|error| error.to_string())?;
        let errors = read_errors.join().unwrap_or_default();
        if !status.success() || !bytes.starts_with(&[0xff, 0xd8, 0xff]) {
            let error = String::from_utf8_lossy(&errors);
            if !error.trim().is_empty() {
                return Err(adb_message(&error));
            }
            return Err("L’appareil photo n’a pas pu fournir un JPEG.".into());
        }
        Ok(bytes)
    })?;
    decode_photo(&output)
}

fn decode_photo(bytes: &[u8]) -> Result<RgbaImage, String> {
    if bytes.len() as u64 > MAX_PHOTO_BYTES {
        return Err("La photo du téléphone dépasse le budget JPEG.".into());
    }
    let mut decoder = image::codecs::jpeg::JpegDecoder::new(Cursor::new(bytes))
        .map_err(|error| format!("JPEG Android · {error}"))?;
    let (width, height) = decoder.dimensions();
    if width == 0 || height == 0 || u64::from(width) * u64::from(height) > 64_000_000 {
        return Err("La définition photo dépasse le budget de traitement.".into());
    }
    let orientation = decoder.orientation().ok();
    let mut frame =
        image::DynamicImage::from_decoder(decoder).map_err(|error| error.to_string())?;
    if let Some(orientation) = orientation {
        frame.apply_orientation(orientation);
    }
    Ok(frame.into_rgba8())
}

fn adb_message(stderr: &str) -> String {
    if stderr.contains("unauthorized") {
        "Déverrouillez le téléphone et autorisez le débogage USB, puis réessayez.".into()
    } else if stderr.contains("more than one") {
        "Plusieurs téléphones USB sont connectés. Laissez branché celui à utiliser.".into()
    } else if stderr.contains("not found")
        || stderr.contains("no devices")
        || stderr.contains("offline")
    {
        "Téléphone introuvable. Vérifiez le câble de données et le débogage USB.".into()
    } else {
        format!(
            "ADB · {}",
            stderr.trim().chars().take(220).collect::<String>()
        )
    }
}

struct Connection {
    adb: Adb,
    remote: String,
    photo: Option<String>,
    port: Option<u16>,
    process: Option<Child>,
}

impl Drop for Connection {
    fn drop(&mut self) {
        if let Some(mut process) = self.process.take() {
            let _ = process.kill();
            let _ = process.wait();
        }
        let cleanup = AtomicBool::new(false);
        let timeout = Duration::from_millis(1_500);
        if let Some(port) = self.port {
            let _ = self.adb.run_with_timeout(
                &["forward", "--remove", &format!("tcp:{port}")],
                &cleanup,
                timeout,
            );
        }
        let mut remove = vec!["shell", "rm", "-f", self.remote.as_str()];
        if let Some(photo) = &self.photo {
            remove.push(photo);
        }
        let _ = self.adb.run_with_timeout(&remove, &cleanup, timeout);
    }
}

impl Connection {
    fn open(options: Options, stop: &AtomicBool) -> Result<Self, String> {
        let mut adb = Adb {
            folder: tools_folder()?,
            serial: None,
        };
        let serial = adb.run(&["get-serialno"], stop)?;
        if serial.is_empty() || serial == "unknown" {
            return Err(adb_message("no devices"));
        }
        adb.serial = Some(serial);
        let sdk = adb.run(&["shell", "getprop", "ro.build.version.sdk"], stop)?;
        if sdk.parse::<u32>().map_or(true, |sdk| sdk < 31) {
            return Err("La caméra du téléphone nécessite Android 12 ou supérieur.".into());
        }
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let scid = std::process::id()
            .rotate_left(15)
            .wrapping_add(NEXT.fetch_add(1, Relaxed))
            & 0x7fff_ffff;
        let remote = format!("/data/local/tmp/mandalens-{scid:08x}.jar");
        let server = adb.folder.join("scrcpy-server");
        let server = server
            .to_str()
            .ok_or("Chemin du module Android illisible.")?;
        let mut connection = Self {
            adb,
            remote,
            photo: None,
            port: None,
            process: None,
        };
        connection
            .adb
            .run(&["push", server, &connection.remote], stop)?;
        let abstract_name = format!("localabstract:scrcpy_{scid:08x}");
        let port = connection
            .adb
            .run(&["forward", "tcp:0", &abstract_name], stop)?
            .parse::<u16>()
            .map_err(|_| "ADB n’a pas fourni de port local.".to_owned())?;
        connection.port = Some(port);

        let facing = match options.facing {
            Facing::Back => "camera_facing=back",
            Facing::Front => "camera_facing=front",
        };
        let max_size = options.max_size.clamp(640, 1920);
        let fps = options.fps.clamp(10, 60);
        connection.process = Some(
            connection
                .adb
                .command()
                .args([
                    "shell",
                    &format!("CLASSPATH={}", connection.remote),
                    "MANDALENS_FOCUS=1",
                    "app_process",
                    "/",
                    "com.genymobile.scrcpy.Server",
                    VERSION,
                    &format!("scid={scid:08x}"),
                    "log_level=warn",
                    "video_source=camera",
                    "video_codec=h264",
                    "video_bit_rate=10000000",
                    "audio=false",
                    "control=false",
                    "power_on=false",
                    "tunnel_forward=true",
                    "send_device_meta=false",
                    facing,
                    &format!("max_size={max_size}"),
                    &format!("camera_fps={fps}"),
                ])
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .map_err(|error| format!("Démarrage scrcpy · {error}"))?,
        );
        Ok(connection)
    }

    fn connect_video(&mut self, stop: &AtomicBool) -> Result<TcpStream, String> {
        let port = self.port.ok_or("Port vidéo Android absent.")?;
        let deadline = Instant::now() + STREAM_TIMEOUT;
        while Instant::now() < deadline && !stop.load(Relaxed) {
            if let Ok(mut socket) = TcpStream::connect_timeout(
                &(Ipv4Addr::LOCALHOST, port).into(),
                Duration::from_millis(150),
            ) {
                let _ = socket.set_read_timeout(Some(Duration::from_millis(200)));
                let mut marker = [u8::MAX];
                if socket.read_exact(&mut marker).is_ok() && marker == [0] {
                    return Ok(socket);
                }
            }
            if self
                .process
                .as_mut()
                .is_some_and(|child| child.try_wait().ok().flatten().is_some())
            {
                return Err(self.error_hint());
            }
            thread::sleep(Duration::from_millis(100));
        }
        Err("La caméra Android ne répond pas. Déverrouillez le téléphone et réessayez.".into())
    }

    fn error_hint(&mut self) -> String {
        if let Some(logs) = self
            .process
            .take()
            .and_then(|child| child.wait_with_output().ok())
        {
            let stdout = String::from_utf8_lossy(&logs.stdout);
            let stderr = String::from_utf8_lossy(&logs.stderr);
            if let Some(line) = stdout.lines().chain(stderr.lines()).find(|line| {
                line.contains("ERROR") || line.contains("Exception") || line.contains("error:")
            }) {
                return format!(
                    "Caméra Android · {}",
                    line.chars().take(210).collect::<String>()
                );
            }
        }
        "Caméra inaccessible sur le téléphone. Essayez l’autre objectif ou une définition plus basse.".into()
    }
}

enum Header {
    Session(u32, u32, FocusAvailability),
    Focus(Option<f32>),
    Packet {
        size: usize,
        config: bool,
        key: bool,
        pts: u64,
    },
}

fn header(bytes: [u8; 12]) -> Result<Header, String> {
    let flags = u64::from_be_bytes(bytes[..8].try_into().unwrap());
    let last = u32::from_be_bytes(bytes[8..].try_into().unwrap());
    if flags >> 63 != 0 {
        let w = flags as u32;
        if !(48..=4096).contains(&w)
            || !(48..=2304).contains(&last)
            || u64::from(w) * u64::from(last) > 8_388_608
        {
            return Err("Définition Android hors limites.".into());
        }
        let capability =
            if flags & (FOCUS_EXTENSION | FOCUS_SUPPORTED) == FOCUS_EXTENSION | FOCUS_SUPPORTED {
                FocusAvailability::Available
            } else {
                FocusAvailability::Unsupported
            };
        Ok(Header::Session(w, last, capability))
    } else if flags == FOCUS_REPORT {
        let distance = f32::from_bits(last);
        Ok(Header::Focus(
            (distance.is_finite() && distance >= 0.0).then_some(distance),
        ))
    } else if last == 0 || last as usize > MAX_PACKET {
        Err("Paquet vidéo Android hors limites.".into())
    } else {
        Ok(Header::Packet {
            size: last as usize,
            config: flags & CONFIG != 0,
            key: flags & KEY != 0,
            pts: flags & ((1 << 61) - 1),
        })
    }
}

fn read(mut src: impl Read, mut bytes: &mut [u8], stop: &AtomicBool) -> io::Result<()> {
    let deadline = Instant::now() + STREAM_TIMEOUT;
    while !bytes.is_empty() {
        if stop.load(Relaxed) || Instant::now() >= deadline {
            return Err(io::ErrorKind::TimedOut.into());
        }
        match src.read(bytes) {
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(n) => bytes = &mut bytes[n..],
            Err(err)
                if matches!(
                    err.kind(),
                    io::ErrorKind::TimedOut
                        | io::ErrorKind::WouldBlock
                        | io::ErrorKind::Interrupted
                ) => {}
            Err(err) => return Err(err),
        }
    }
    Ok(())
}

fn video(
    mut read_exact: impl FnMut(&mut [u8]) -> io::Result<()>,
    fps: u32,
    mut report_focus: impl FnMut(FocusAvailability),
    mut report_distance: impl FnMut(Option<f32>),
    mut frame: impl FnMut(RgbaImage),
) -> Result<(), String> {
    let missing = |_| "Le flux vidéo Android a été interrompu.".to_owned();
    let mut codec = [0; 4];
    read_exact(&mut codec).map_err(missing)?;
    if &codec != b"h264" {
        return Err("Le téléphone n’a pas ouvert la caméra H.264.".into());
    }
    let mut decoder = None;
    let mut config_bytes = Vec::new();
    let mut payload = Vec::new();
    loop {
        let mut bytes = [0; 12];
        read_exact(&mut bytes).map_err(missing)?;
        match header(bytes)? {
            Header::Session(w, h, focus) => {
                report_focus(focus);
                report_distance(None);
                decoder = Some(
                    Decoder::new(w, h, fps)
                        .map_err(|error| format!("Décodeur vidéo Windows · {error}"))?,
                );
                config_bytes.clear();
            }
            Header::Focus(distance) => report_distance(distance),
            Header::Packet {
                size,
                config,
                key,
                pts,
            } => {
                payload.resize(size, 0);
                read_exact(&mut payload).map_err(missing)?;
                if config {
                    config_bytes.clear();
                    config_bytes.extend_from_slice(&payload);
                } else if let Some(decoder) = &mut decoder {
                    let prefix = if key { config_bytes.as_slice() } else { &[] };
                    decoder
                        .push(prefix, &payload, pts, key, &mut frame)
                        .map_err(|error| format!("Décodage Android · {error}"))?;
                }
            }
        }
    }
}

pub fn stream(
    options: Options,
    stop: &AtomicBool,
    focus: &FocusControl,
    frame: impl FnMut(RgbaImage),
) -> Result<(), String> {
    let mut connection = Connection::open(options, stop)?;
    let socket = connection.connect_video(stop)?;
    if let Ok(mut serial) = focus.serial.lock() {
        serial.clone_from(&connection.adb.serial);
    }
    let _ = socket.set_write_timeout(Some(Duration::from_millis(200)));
    let mut sent = AUTO_FOCUS;
    let result = video(
        |buffer| {
            if focus.availability() == FocusAvailability::Available && !stop.load(Relaxed) {
                let requested = focus.requested.load(Relaxed);
                if requested != sent {
                    (&socket).write_all(&[requested])?;
                    sent = requested;
                }
            }
            read(&socket, buffer, stop)
        },
        options.fps.clamp(10, 60),
        |availability| focus.availability.store(availability as u8, Relaxed),
        |distance| {
            if let Ok(mut sample) = focus.measured.lock() {
                *sample = distance.map(|value| (value, Instant::now()));
            }
        },
        frame,
    );
    let _ = socket.shutdown(Shutdown::Both);
    if !stop.load(Relaxed)
        && connection
            .process
            .as_mut()
            .is_some_and(|child| child.try_wait().ok().flatten().is_some())
    {
        return Err(connection.error_hint());
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn photo_keeps_manual_focus_and_only_recent_automatic_readings() {
        let auto = Options::default();
        let control = FocusControl::new(auto);
        control
            .availability
            .store(FocusAvailability::Available as u8, Relaxed);
        assert_eq!(control.photo_focus(auto), PhotoFocus::Auto);

        let mut packet = [0; 12];
        packet[..8].copy_from_slice(&FOCUS_REPORT.to_be_bytes());
        packet[8..].copy_from_slice(&2.25_f32.to_be_bytes());
        let Header::Focus(Some(distance)) = header(packet).unwrap() else {
            panic!("The focus report was mistaken for a video frame");
        };
        *control.measured.lock().unwrap() = Some((distance, Instant::now()));
        assert_eq!(control.photo_focus(auto), PhotoFocus::Distance(2.25));
        let manual = Options {
            autofocus: false,
            focus: 60,
            ..auto
        };
        assert_eq!(control.photo_focus(manual), PhotoFocus::Manual(60));
        *control.measured.lock().unwrap() =
            Some((distance, Instant::now() - Duration::from_secs(2)));
        assert_eq!(control.photo_focus(auto), PhotoFocus::Auto);

        packet[8..].copy_from_slice(&f32::NAN.to_be_bytes());
        assert!(matches!(header(packet).unwrap(), Header::Focus(None)));
    }

    #[test]
    fn decodes_phone_jpeg_at_its_sensor_dimensions() {
        let pixels = vec![120; 640 * 480 * 3];
        let mut bytes = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut bytes)
            .encode(&pixels, 640, 480, image::ExtendedColorType::Rgb8)
            .unwrap();
        assert_eq!(decode_photo(&bytes).unwrap().dimensions(), (640, 480));
        assert!(decode_photo(&bytes[..16]).is_err());
    }

    #[test]
    #[ignore = "Nécessite un téléphone Android USB autorisé et le module portable dans le dossier de l’exécutable de test"]
    fn capture_usb_hote() {
        let stop = AtomicBool::new(false);
        let mut count = 0_u32;
        let mut size = (0, 0);
        let mut first = None;
        let options = Options::default();
        let focus = FocusControl::new(options);
        let result = stream(options, &stop, &focus, |frame| {
            let begun = *first.get_or_insert_with(Instant::now);
            count += 1;
            if focus.availability() == FocusAvailability::Available {
                if count == 8 {
                    focus.request(Options {
                        autofocus: false,
                        focus: 65,
                        ..options
                    });
                }
                if count == 24 {
                    focus.request(options);
                }
            }
            size = frame.dimensions();
            let elapsed = begun.elapsed();
            if (count >= 30 && elapsed >= Duration::from_secs(2))
                || elapsed >= Duration::from_secs(6)
            {
                println!(
                    "USB scrcpy · {} × {} · {:.1} i/s · {count} trames",
                    size.0,
                    size.1,
                    f64::from(count - 1) / begun.elapsed().as_secs_f64()
                );
                stop.store(true, Relaxed);
            }
        });
        println!(
            "Objectif réglable : {}",
            focus.availability() == FocusAvailability::Available
        );
        assert!(
            count >= 3 && stop.load(Relaxed),
            "{result:?}, {count} trames, {size:?}"
        );
        stop.store(false, Relaxed);
        let started = Instant::now();
        let photo_focus = focus.photo_focus(options);
        println!("Mise au point reprise du direct : {photo_focus:?}");
        let still = photo(options, photo_focus, focus.serial().unwrap(), &stop).unwrap();
        println!(
            "Photo JPEG Camera2 · {} × {} · {:.1} s",
            still.width(),
            still.height(),
            started.elapsed().as_secs_f64()
        );
        assert!(!still.is_empty());
        if focus.availability() == FocusAvailability::Available {
            let still = photo(
                options,
                PhotoFocus::Manual(40),
                focus.serial().unwrap(),
                &stop,
            )
            .unwrap();
            assert!(!still.is_empty());
        }
    }

    #[test]
    fn scrcpy_h264_decodes_hd_and_switches_to_full_hd_without_cropping_the_picture() {
        let mut input = io::Cursor::new(include_bytes!("testdata/scrcpy-two-sizes.bin"));
        let mut dimensions = Vec::new();
        let error = video(
            |bytes| input.read_exact(bytes),
            30,
            |focus| assert!(focus == FocusAvailability::Unsupported),
            |distance| assert!(distance.is_none()),
            |frame| {
                let (width, height) = frame.dimensions();
                assert_eq!(frame[(20, height - 1)].0, [255, 255, 255, 255]);
                assert_eq!(frame[(width - 20, height - 1)].0, [0, 0, 0, 255]);
                dimensions.push((width, height));
            },
        )
        .unwrap_err();
        assert_eq!(error, "Le flux vidéo Android a été interrompu.");
        assert!(dimensions.contains(&(1280, 720)), "{dimensions:?}");
        assert!(dimensions.contains(&(1920, 1080)), "{dimensions:?}");
    }

    #[test]
    fn scrcpy_video_headers_include_sizes_and_reject_invalid_packets() {
        let mut size = [0; 12];
        size[..4].copy_from_slice(&0x8000_0000_u32.to_be_bytes());
        size[4..8].copy_from_slice(&1920_u32.to_be_bytes());
        size[8..].copy_from_slice(&1080_u32.to_be_bytes());
        assert!(matches!(
            header(size),
            Ok(Header::Session(1920, 1080, FocusAvailability::Unsupported))
        ));
        size[3] = 6;
        assert!(matches!(
            header(size),
            Ok(Header::Session(1920, 1080, FocusAvailability::Available))
        ));
        let mut packet = [0; 12];
        packet[..8].copy_from_slice(&(KEY | 1_230_000).to_be_bytes());
        packet[8..].copy_from_slice(&237_u32.to_be_bytes());
        assert!(matches!(
            header(packet),
            Ok(Header::Packet {
                size: 237,
                config: false,
                key: true,
                pts: 1_230_000
            })
        ));
        assert!(header([0; 12]).is_err());
        packet[8..].copy_from_slice(&u32::MAX.to_be_bytes());
        assert!(header(packet).is_err());
    }
}
