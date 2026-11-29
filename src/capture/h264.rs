use super::mf::Session;
use image::RgbaImage;
use rayon::prelude::*;
use std::{mem::ManuallyDrop, ptr};
use windows::{
    core::Interface,
    Win32::{
        Media::MediaFoundation::*,
        System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER},
    },
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

pub(super) struct Decoder {
    transform: IMFTransform,
    visible: (u32, u32),
    packed: Vec<u8>,
    _session: Session,
}

impl Decoder {
    pub(super) fn new(width: u32, height: u32, fps: u32) -> Result<Self> {
        let session = Session::start()?;
        // The transform and its media types live on the same initialized COM thread.
        unsafe {
            let transform: IMFTransform =
                CoCreateInstance(&CMSH264DecoderMFT, None, CLSCTX_INPROC_SERVER)?;
            if let Ok(attributes) = transform.GetAttributes() {
                let _ = attributes.SetUINT32(&CODECAPI_AVLowLatencyMode, 1);
            }
            let input = MFCreateMediaType()?;
            input.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            input.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)?;
            input.SetUINT64(
                &MF_MT_FRAME_SIZE,
                (u64::from(width) << 32) | u64::from(height),
            )?;
            input.SetUINT64(&MF_MT_FRAME_RATE, (u64::from(fps) << 32) | 1)?;
            input.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, (1 << 32) | 1)?;
            input.SetUINT32(
                &MF_MT_INTERLACE_MODE,
                MFVideoInterlace_MixedInterlaceOrProgressive.0 as u32,
            )?;
            transform.SetInputType(0, &input, 0)?;
            configure_output(&transform)?;
            transform.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            transform.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
            Ok(Self {
                transform,
                visible: (width, height),
                packed: Vec::new(),
                _session: session,
            })
        }
    }

    pub(super) fn push(
        &mut self,
        config: &[u8],
        frame: &[u8],
        pts_us: u64,
        is_key: bool,
        emit: &mut impl FnMut(RgbaImage),
    ) -> Result<()> {
        // Media Foundation takes a complete Annex B access unit per sample.
        unsafe {
            let byte_count = u32::try_from(config.len() + frame.len())?;
            let sample = MFCreateSample()?;
            let buffer = MFCreateMemoryBuffer(byte_count)?;
            let mut data = ptr::null_mut();
            buffer.Lock(&mut data, None, None)?;
            ptr::copy_nonoverlapping(config.as_ptr(), data, config.len());
            ptr::copy_nonoverlapping(frame.as_ptr(), data.add(config.len()), frame.len());
            buffer.Unlock()?;
            buffer.SetCurrentLength(byte_count)?;
            sample.AddBuffer(&buffer)?;
            sample.SetSampleTime(i64::try_from(pts_us.saturating_mul(10))?)?;
            if is_key {
                sample.SetUINT32(&MFSampleExtension_CleanPoint, 1)?;
            }
            if let Err(error) = self.transform.ProcessInput(0, &sample, 0) {
                if error.code() != MF_E_NOTACCEPTING {
                    return Err(error.into());
                }
                self.drain(emit)?;
                self.transform.ProcessInput(0, &sample, 0)?;
            }
        }
        self.drain(emit)
    }

    fn drain(&mut self, emit: &mut impl FnMut(RgbaImage)) -> Result<()> {
        loop {
            // ProcessOutput transfers owned references in a C buffer. Take both on all outcomes.
            let result = unsafe {
                let info = self.transform.GetOutputStreamInfo(0)?;
                let sample = if info.dwFlags
                    & (MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0
                        | MFT_OUTPUT_STREAM_CAN_PROVIDE_SAMPLES.0) as u32
                    != 0
                {
                    None
                } else {
                    let sample = MFCreateSample()?;
                    let buffer = MFCreateAlignedMemoryBuffer(
                        info.cbSize,
                        info.cbAlignment.saturating_sub(1),
                    )?;
                    sample.AddBuffer(&buffer)?;
                    Some(sample)
                };
                let mut output = MFT_OUTPUT_DATA_BUFFER {
                    pSample: ManuallyDrop::new(sample),
                    ..Default::default()
                };
                let result =
                    self.transform
                        .ProcessOutput(0, std::slice::from_mut(&mut output), &mut 0);
                let sample = ManuallyDrop::take(&mut output.pSample);
                drop(ManuallyDrop::take(&mut output.pEvents));
                result.map(|()| sample)
            };
            match result {
                Ok(Some(sample)) => emit(self.rgba(&sample)?),
                Ok(None) => return Ok(()),
                Err(error) if error.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(()),
                Err(error) if error.code() == MF_E_TRANSFORM_STREAM_CHANGE => unsafe {
                    configure_output(&self.transform)?;
                },
                Err(error) => return Err(error.into()),
            }
        }
    }

    fn rgba(&mut self, sample: &IMFSample) -> Result<RgbaImage> {
        // NV12 has a luma plane followed by interleaved, half-height chroma.
        unsafe {
            let media = self.transform.GetOutputCurrentType(0)?;
            let size = media.GetUINT64(&MF_MT_FRAME_SIZE)?;
            let (width, height) = ((size >> 32) as usize, size as usize & 0xffff_ffff);
            if width == 0 || height == 0 || width > 4096 || height > 2304 {
                return Err("Dimensions NV12 incohérentes".into());
            }
            let dimensions = (
                self.visible.0.min(width as u32),
                self.visible.1.min(height as u32),
            );
            let matrix = media.GetUINT32(&MF_MT_YUV_MATRIX).ok();
            let bt601 = matrix.map_or(width < 1280, |value| {
                value == MFVideoTransferMatrix_BT601.0 as u32
            });
            let full = media.GetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE).ok()
                == Some(MFNominalRange_0_255.0 as u32);
            let buffer = sample.ConvertToContiguousBuffer()?;
            if let Ok(layout) = buffer.cast::<IMF2DBuffer>() {
                let length = layout.GetContiguousLength()? as usize;
                if length > 24 * 1024 * 1024 {
                    return Err("Taille NV12 incohérente".into());
                }
                self.packed.resize(length, 0);
                layout.ContiguousCopyTo(&mut self.packed)?;
                return nv12(&self.packed, width, height, dimensions, bt601, full);
            }
            let pitch = media
                .GetUINT32(&MF_MT_DEFAULT_STRIDE)
                .map_or(width, |stride| stride as usize);
            let mut data = ptr::null_mut();
            let mut length = 0;
            buffer.Lock(&mut data, None, Some(&mut length))?;
            let pixels = if data.is_null() {
                Err("Trame Android vide".into())
            } else {
                nv12(
                    std::slice::from_raw_parts(data, length as usize),
                    pitch,
                    height,
                    dimensions,
                    bt601,
                    full,
                )
            };
            buffer.Unlock()?;
            pixels
        }
    }
}

unsafe fn configure_output(transform: &IMFTransform) -> Result<()> {
    for index in 0..16 {
        let media = transform.GetOutputAvailableType(0, index)?;
        if media.GetGUID(&MF_MT_SUBTYPE)? == MFVideoFormat_NV12 {
            transform.SetOutputType(0, &media, 0)?;
            return Ok(());
        }
    }
    Err("Format NV12 non disponible".into())
}

fn nv12(
    bytes: &[u8],
    pitch: usize,
    coded_height: usize,
    (width, height): (u32, u32),
    bt601: bool,
    full: bool,
) -> Result<RgbaImage> {
    let width_bytes = width as usize;
    if width == 0
        || height == 0
        || pitch < width_bytes.next_multiple_of(2)
        || coded_height < height as usize
        || pitch
            .checked_mul(coded_height + (height as usize).div_ceil(2))
            .is_none_or(|end| end > bytes.len())
    {
        return Err("Taille ou alignement NV12 incohérent".into());
    }
    let mut output = RgbaImage::new(width, height);
    let scale = if full { 256 } else { 298 };
    let offset = if full { 0 } else { 16 };
    let (rv, gu, gv, bu) = match (bt601, full) {
        (true, true) => (359, 88, 183, 454),
        (true, false) => (409, 100, 208, 516),
        (false, true) => (403, 48, 120, 475),
        (false, false) => (459, 55, 136, 541),
    };
    let pack = |n: i32| ((n + 128) >> 8).clamp(0, 255) as u8;
    let chroma_start = pitch * coded_height;
    output
        .par_chunks_exact_mut(width_bytes * 4)
        .with_min_len(12)
        .enumerate()
        .for_each(|(y, row)| {
            let luma = &bytes[y * pitch..][..width_bytes];
            let chroma = &bytes[chroma_start + (y / 2) * pitch..][..pitch];
            for (x, px) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let index = x & !1;
                let u = i32::from(chroma[index]) - 128;
                let v = i32::from(chroma[index + 1]) - 128;
                let luma = (i32::from(luma[x]) - offset).max(0) * scale;
                *px = [
                    pack(luma + rv * v),
                    pack(luma - gu * u - gv * v),
                    pack(luma + bu * u),
                    255,
                ];
            }
        });
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nv12_honours_coded_padding_and_colour_range() {
        let data = [
            16, 235, 0, 0, 128, 128, 0, 0, 240, 240, 0, 0, 128, 128, 0, 0,
        ];
        let image = nv12(&data, 4, 3, (2, 2), false, false).unwrap();
        assert_eq!(image[(0, 0)].0, [0, 0, 0, 255]);
        assert_eq!(image[(1, 0)].0, [255, 255, 255, 255]);
        assert!(nv12(&data[..14], 4, 3, (2, 2), false, false).is_err());
    }
}
