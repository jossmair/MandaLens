use super::{Camera, Mode};
use image::RgbaImage;
use std::{
    ptr,
    sync::atomic::{AtomicBool, Ordering},
};
use windows::{
    core::{Interface, GUID},
    Win32::{
        Media::MediaFoundation::*,
        System::Com::{CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_MULTITHREADED},
    },
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;

pub(super) struct Session;

impl Session {
    pub(super) fn start() -> Result<Self> {
        // COM and Media Foundation are initialized and released on this worker thread.
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
            if let Err(error) = MFStartup(MF_VERSION, MFSTARTUP_FULL) {
                CoUninitialize();
                return Err(error.into());
            }
        }
        Ok(Self)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // All interfaces created within the session have already been dropped.
        unsafe {
            let _ = MFShutdown();
            CoUninitialize();
        }
    }
}

fn devices() -> Result<Vec<IMFActivate>> {
    // MF allocates the array with the COM allocator and transfers each interface reference.
    unsafe {
        let mut attrs = None;
        MFCreateAttributes(&mut attrs, 1)?;
        let attrs = attrs.ok_or("Attributs de capture absents")?;
        attrs.SetGUID(
            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
        )?;
        let mut array = ptr::null_mut();
        let mut count = 0;
        MFEnumDeviceSources(&attrs, &mut array, &mut count)?;
        let entries = if count == 0 {
            Vec::new()
        } else {
            std::slice::from_raw_parts_mut(array, count as usize)
                .iter_mut()
                .filter_map(Option::take)
                .collect()
        };
        CoTaskMemFree(Some(array.cast()));
        Ok(entries)
    }
}

fn attribute(device: &IMFActivate, key: &GUID) -> Result<String> {
    // The length and destination slice refer to the same UTF-16 attribute.
    unsafe {
        let length = device.GetStringLength(key)?;
        let mut text = vec![0; length as usize + 1];
        device.GetString(key, &mut text, None)?;
        Ok(String::from_utf16_lossy(&text[..length as usize]))
    }
}

pub fn cameras() -> std::result::Result<Vec<Camera>, String> {
    (|| -> Result<_> {
        let _session = Session::start()?;
        devices()?
            .iter()
            .map(|device| {
                Ok(Camera {
                    name: attribute(device, &MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME)?,
                    id: attribute(
                        device,
                        &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK,
                    )?,
                })
            })
            .collect()
    })()
    .map_err(|error| format!("Media Foundation · {error}"))
}

struct Reader {
    reader: IMFSourceReader,
    source: IMFMediaSource,
}

impl Reader {
    fn open(id: &str, convert: bool) -> Result<Self> {
        let device = devices()?
            .into_iter()
            .find(|device| {
                attribute(
                    device,
                    &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK,
                )
                .is_ok_and(|link| link == id)
            })
            .ok_or("Périphérique absent")?;
        // Objects are used only within the initialized apartment and retained for the reader.
        unsafe {
            let mut attrs = None;
            MFCreateAttributes(&mut attrs, 1)?;
            let attrs = attrs.ok_or("Attributs de lecture absents")?;
            if convert {
                attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)?;
            }
            let source: IMFMediaSource = device.ActivateObject()?;
            let reader = match MFCreateSourceReaderFromMediaSource(&source, &attrs) {
                Ok(reader) => reader,
                Err(error) => {
                    let _ = source.Shutdown();
                    return Err(error.into());
                }
            };
            Ok(Self { reader, source })
        }
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        // No further calls will be made on this reader after source shutdown.
        unsafe {
            let _ = self.source.Shutdown();
        }
    }
}

fn format_name(guid: GUID) -> String {
    let formats = [
        (MFVideoFormat_MJPG, "MJPEG"),
        (MFVideoFormat_YUY2, "YUY2"),
        (MFVideoFormat_NV12, "NV12"),
        (MFVideoFormat_RGB32, "RGB32"),
        (MFVideoFormat_ARGB32, "BGRA"),
        (MFVideoFormat_RGB24, "RGB24"),
    ];
    formats
        .iter()
        .find(|(id, _)| *id == guid)
        .map_or_else(|| format!("{guid:?}"), |(_, name)| (*name).into())
}

fn list(reader: &IMFSourceReader) -> Result<Vec<Mode>> {
    let mut result = Vec::new();
    // Native media types are queried on the active apartment and copied into Rust values.
    unsafe {
        for index in 0.. {
            let media = match reader.GetNativeMediaType(VIDEO, index) {
                Ok(media) => media,
                Err(error) if error.code() == MF_E_NO_MORE_TYPES => break,
                Err(error) => return Err(error.into()),
            };
            let size = media.GetUINT64(&MF_MT_FRAME_SIZE)?;
            let rate = media.GetUINT64(&MF_MT_FRAME_RATE).unwrap_or(0);
            result.push(Mode {
                index,
                width: (size >> 32) as u32,
                height: size as u32,
                fps: ((rate >> 32) as u32, rate as u32),
                format: format_name(media.GetGUID(&MF_MT_SUBTYPE)?),
            });
        }
    }
    result.sort_by(|a, b| {
        (u64::from(b.width) * u64::from(b.height))
            .cmp(&(u64::from(a.width) * u64::from(a.height)))
            .then_with(|| {
                (u64::from(b.fps.0) * u64::from(a.fps.1.max(1)))
                    .cmp(&(u64::from(a.fps.0) * u64::from(b.fps.1.max(1))))
            })
            .then_with(|| {
                let rank = |f: &str| match f {
                    "RGB32" | "RGB24" | "BGRA" => 0,
                    "YUY2" => 1,
                    "NV12" => 2,
                    "MJPG" | "MJPEG" => 3,
                    _ => 4,
                };
                rank(&a.format).cmp(&rank(&b.format))
            })
    });
    Ok(result)
}

pub fn modes(id: &str) -> std::result::Result<Vec<Mode>, String> {
    (|| -> Result<_> {
        let _session = Session::start()?;
        let source = Reader::open(id, false)?;
        list(&source.reader)
    })()
    .map_err(|error| format!("Media Foundation · {error}"))
}

/// Let the selected device run its calibrated automatic controls where its driver supports them.
fn configure_driver(source: &IMFMediaSource) {
    use windows::Win32::Media::DirectShow::*;
    unsafe {
        if let Ok(control) = source.cast::<IAMCameraControl>() {
            for property in [CameraControl_Exposure, CameraControl_Focus] {
                let (mut low, mut high, mut step, mut default, mut flags) = (0, 0, 0, 0, 0);
                if control
                    .GetRange(
                        property.0,
                        &mut low,
                        &mut high,
                        &mut step,
                        &mut default,
                        &mut flags,
                    )
                    .is_ok()
                    && flags & CameraControl_Flags_Auto.0 != 0
                {
                    let _ = control.Set(property.0, default, CameraControl_Flags_Auto.0);
                }
            }
        }
        if let Ok(control) = source.cast::<IAMVideoProcAmp>() {
            // KS property 13, value 3 delegates 50/60 Hz detection to the UVC driver.
            const POWER_LINE: i32 = 13;
            let (mut low, mut high, mut step, mut default, mut flags) = (0, 0, 0, 0, 0);
            if control
                .GetRange(
                    POWER_LINE,
                    &mut low,
                    &mut high,
                    &mut step,
                    &mut default,
                    &mut flags,
                )
                .is_ok()
                && (low..=high).contains(&3)
                && flags & VideoProcAmp_Flags_Manual.0 != 0
            {
                let _ = control.Set(POWER_LINE, 3, VideoProcAmp_Flags_Manual.0);
            }
            for property in [VideoProcAmp_WhiteBalance, VideoProcAmp_Gain] {
                let (mut low, mut high, mut step, mut default, mut flags) = (0, 0, 0, 0, 0);
                if control
                    .GetRange(
                        property.0,
                        &mut low,
                        &mut high,
                        &mut step,
                        &mut default,
                        &mut flags,
                    )
                    .is_ok()
                    && flags & VideoProcAmp_Flags_Auto.0 != 0
                {
                    let _ = control.Set(property.0, default, VideoProcAmp_Flags_Auto.0);
                }
            }
        }
    }
}

pub fn stream(
    id: &str,
    selected: Option<&Mode>,
    auto_controls: bool,
    stop: &AtomicBool,
    mut deliver: impl FnMut(RgbaImage),
) -> Result<()> {
    let _session = Session::start()?;
    let source = Reader::open(id, true)?;
    let reader = &source.reader;
    if auto_controls {
        configure_driver(&source.source);
    }
    let candidates = list(reader)?;
    let selected = selected
        .map(|wanted| {
            candidates
                .iter()
                .find(|m| {
                    (m.width, m.height, m.fps, &m.format)
                        == (wanted.width, wanted.height, wanted.fps, &wanted.format)
                })
                .ok_or("Le mode sélectionné a disparu")
        })
        .transpose()?;
    // Synchronous driver calls are confined to the capture worker. Media types and samples
    // are owned COM references. Frame memory is copied before the MF buffer is unlocked.
    unsafe {
        let mut last_error = None;
        let mut configured = false;
        for mode in candidates
            .iter()
            .filter(|mode| selected.is_none_or(|wanted| mode.index == wanted.index))
        {
            let native = reader.GetNativeMediaType(VIDEO, mode.index)?;
            let attempt = (|| -> windows::core::Result<()> {
                reader.SetCurrentMediaType(VIDEO, None, &native)?;
                let target = MFCreateMediaType()?;
                target.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
                target.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
                target.SetUINT64(
                    &MF_MT_FRAME_SIZE,
                    (u64::from(mode.width) << 32) | u64::from(mode.height),
                )?;
                if mode.fps.0 != 0 && mode.fps.1 != 0 {
                    target.SetUINT64(
                        &MF_MT_FRAME_RATE,
                        (u64::from(mode.fps.0) << 32) | u64::from(mode.fps.1),
                    )?;
                }
                reader.SetCurrentMediaType(VIDEO, None, &target)
            })();
            match attempt {
                Ok(()) => {
                    configured = true;
                    break;
                }
                Err(error) => last_error = Some(error),
            }
        }
        if !configured {
            if let Some(error) = last_error {
                return Err(error.into());
            }
            return Err("Aucun mode vidéo disponible".into());
        }
        let mut layout = layout(reader)?;
        while !stop.load(Ordering::Relaxed) {
            let mut flags = 0;
            let mut sample = None;
            reader.ReadSample(VIDEO, 0, None, Some(&mut flags), None, Some(&mut sample))?;
            if flags & (MF_SOURCE_READERF_ERROR.0 | MF_SOURCE_READERF_ENDOFSTREAM.0) as u32 != 0 {
                return Err("Le pilote a interrompu le flux vidéo".into());
            }
            if flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32 != 0 {
                layout = self::layout(reader)?;
            }
            if let Some(sample) = sample {
                let buffer = sample.ConvertToContiguousBuffer()?;
                let mut data = ptr::null_mut();
                let mut len = 0;
                buffer.Lock(&mut data, None, Some(&mut len))?;
                let frame = if data.is_null() || len == 0 {
                    Err("Trame vidéo vide".into())
                } else {
                    decode(std::slice::from_raw_parts(data, len as usize), layout)
                };
                buffer.Unlock()?;
                deliver(frame?);
            }
        }
    }
    Ok(())
}

fn layout(reader: &IMFSourceReader) -> Result<(u32, u32, i32)> {
    // Frame size and pitch are read from the negotiated RGB32 output type.
    unsafe {
        let media = reader.GetCurrentMediaType(VIDEO)?;
        if media.GetGUID(&MF_MT_SUBTYPE)? != MFVideoFormat_RGB32 {
            return Err("Le format de sortie RGB32 a changé".into());
        }
        let size = media.GetUINT64(&MF_MT_FRAME_SIZE)?;
        let (width, height) = ((size >> 32) as u32, size as u32);
        let stride = match media.GetUINT32(&MF_MT_DEFAULT_STRIDE) {
            Ok(value) => value as i32,
            Err(_) => MFGetStrideForBitmapInfoHeader(MFVideoFormat_RGB32.data1, width)?,
        };
        Ok((width, height, stride))
    }
}

fn decode(bytes: &[u8], (width, height, stride): (u32, u32, i32)) -> Result<RgbaImage> {
    let row = (width as usize).checked_mul(4).ok_or("Largeur invalide")?;
    let pitch = stride.unsigned_abs() as usize;
    let rows = height as usize;
    if row == 0
        || rows == 0
        || pitch < row
        || pitch
            .checked_mul(rows - 1)
            .and_then(|n| n.checked_add(row))
            .is_none_or(|n| n > bytes.len())
    {
        return Err("Taille de trame RGB32 incohérente".into());
    }
    let mut rgba = Vec::with_capacity(row * rows);
    for y in 0..rows {
        let offset = if stride < 0 { rows - 1 - y } else { y } * pitch;
        for px in bytes[offset..offset + row].as_chunks::<4>().0 {
            rgba.extend_from_slice(&[px[2], px[1], px[0], 255]);
        }
    }
    RgbaImage::from_raw(width, height, rgba).ok_or_else(|| "Trame invalide".into())
}

#[cfg(test)]
mod tests {
    use super::decode;

    #[test]
    fn rgb32_handles_padding_and_inverted_rows() {
        let data = [1, 2, 3, 0, 9, 9, 9, 9, 4, 5, 6, 0];
        let frame = decode(&data, (1, 2, -8)).unwrap();
        assert_eq!(frame.as_raw(), &[6, 5, 4, 255, 3, 2, 1, 255]);
        assert!(decode(&data[..11], (1, 2, -8)).is_err());
    }
}
