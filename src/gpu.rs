use eframe::{egui_wgpu::RenderState, wgpu};
use image::RgbaImage;
use serde::{Deserialize, Serialize};
use std::sync::mpsc;

const WORKGROUPS_PER_ROW: u32 = 32_768;
const THREADS: u32 = 128;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Engine {
    #[default]
    Automatique,
    Gpu,
    Cpu,
}

struct Buffers {
    size: u64,
    input: wgpu::Buffer,
    output: wgpu::Buffer,
    download: wgpu::Buffer,
    group: wgpu::BindGroup,
}

pub struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::ComputePipeline,
    parameters: wgpu::Buffer,
    buffers: Option<Buffers>,
    pub name: String,
    software: bool,
    neural: Option<crate::sr_gpu::Network>,
}

impl Gpu {
    pub fn new(render: RenderState) -> Result<Self, String> {
        let RenderState {
            device,
            queue,
            adapter,
            ..
        } = render;
        Self::from_device(device, queue, adapter.get_info())
    }

    fn from_device(
        device: wgpu::Device,
        queue: wgpu::Queue,
        info: wgpu::AdapterInfo,
    ) -> Result<Self, String> {
        if device.limits().max_compute_workgroups_per_dimension < WORKGROUPS_PER_ROW {
            return Err("Limite de dispatch GPU insuffisante".into());
        }
        if device.limits().max_storage_buffers_per_shader_stage < 3 {
            return Err("Buffers de calcul GPU indisponibles".into());
        }
        device.push_error_scope(wgpu::ErrorFilter::Validation);
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("MandaLens · Tons"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/tones.wgsl").into()),
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("MandaLens"),
            layout: None,
            module: &shader,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        let parameters = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Réglages colorimétriques"),
            size: 1072,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        if let Some(error) = pollster::block_on(device.pop_error_scope()) {
            return Err(error.to_string());
        }
        Ok(Self {
            device,
            queue,
            pipeline,
            parameters,
            buffers: None,
            name: format!("{} · {:?}", info.name, info.backend),
            software: info.device_type == wgpu::DeviceType::Cpu,
            neural: None,
        })
    }

    pub fn preferred(&self, engine: Engine, pixels: usize) -> bool {
        engine == Engine::Gpu
            || (engine == Engine::Automatique && !self.software && pixels >= 300_000)
    }

    pub fn neural_available(&self, engine: Engine) -> bool {
        !self.software && engine != Engine::Cpu
    }

    pub fn neural(
        &mut self,
        image: &RgbaImage,
        model: crate::sr::Model,
    ) -> Result<RgbaImage, String> {
        if self.neural.is_none() {
            self.neural = Some(crate::sr_gpu::Network::new(&self.device)?);
        }
        self.neural
            .as_mut()
            .ok_or("Réseau GPU indisponible")?
            .enhance(&self.device, &self.queue, image, model)
    }
    fn allocate(&self, size: u64) -> Buffers {
        use wgpu::BufferUsages as Usage;
        let make = |label, usage| {
            self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        let input = make("Trame source", Usage::STORAGE | Usage::COPY_DST);
        let output = make("Trame corrigée", Usage::STORAGE | Usage::COPY_SRC);
        let download = make("Lecture de la trame", Usage::COPY_DST | Usage::MAP_READ);
        let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Images et paramètres"),
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: input.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: output.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: self.parameters.as_entire_binding(),
                },
            ],
        });
        Buffers {
            size,
            input,
            output,
            download,
            group,
        }
    }

    pub fn tone(
        &mut self,
        image: &mut RgbaImage,
        tone: &crate::pipeline::Tone,
    ) -> Result<(), String> {
        let size = image.as_raw().len() as u64;
        let limits = self.device.limits();
        if size > limits.max_buffer_size || size > u64::from(limits.max_storage_buffer_binding_size)
        {
            return Err("Trame trop grande pour le calcul GPU".into());
        }
        if self.buffers.as_ref().is_none_or(|b| b.size != size) {
            self.buffers = Some(self.allocate(size));
        }
        let b = self.buffers.as_ref().ok_or("Buffers GPU absents")?;
        let pixels = (size / 4) as u32;
        let mut params = [0u32; 268];
        for (slot, &value) in params.iter_mut().zip(&tone.lut) {
            *slot = u32::from(value);
        }
        for index in 0..3 {
            params[256 + index] = tone.gains[index].to_bits();
            params[260 + index] = tone.shifts[index].to_bits();
        }
        params[264] = tone.saturation.to_bits();
        params[265] = u32::from(tone.invert);
        params[266] = pixels;
        self.queue.write_buffer(&b.input, 0, image.as_raw());
        self.queue
            .write_buffer(&self.parameters, 0, bytemuck::cast_slice(&params));
        let mut commands = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("Correction des tons"),
            });
        {
            let mut pass = commands.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &b.group, &[]);
            let groups = pixels.div_ceil(THREADS);
            pass.dispatch_workgroups(
                groups.min(WORKGROUPS_PER_ROW),
                groups.div_ceil(WORKGROUPS_PER_ROW),
                1,
            );
        }
        commands.copy_buffer_to_buffer(&b.output, 0, &b.download, 0, size);
        let index = self.queue.submit([commands.finish()]);
        let (send, receive) = mpsc::channel();
        let slice = b.download.slice(..);
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = send.send(result);
        });
        let _ = self
            .device
            .poll(wgpu::Maintain::WaitForSubmissionIndex(index));
        receive
            .recv_timeout(std::time::Duration::from_secs(2))
            .map_err(|error| error.to_string())?
            .map_err(|error| error.to_string())?;
        image.copy_from_slice(&slice.get_mapped_range());
        b.download.unmap();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn wgsl_is_valid() {
        let module = naga::front::wgsl::parse_str(include_str!("../shaders/tones.wgsl")).unwrap();
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::all(),
        )
        .validate(&module)
        .unwrap();
    }
}

#[cfg(test)]
mod host {
    use super::*;
    use crate::pipeline::{Pipeline, Settings};

    #[test]
    #[ignore = "Vérification de calcul sur un adaptateur Windows"]
    fn comparer_gpu_cpu() {
        let instance = wgpu::Instance::default();
        let adapter =
            pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
                .expect("Aucun adaptateur WGPU disponible");
        let info = adapter.get_info();
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default(), None))
                .unwrap();
        let mut gpu = Gpu::from_device(device, queue, info).unwrap();
        let source = RgbaImage::from_fn(193, 121, |x, y| {
            image::Rgba([x as u8, (y * 2) as u8, (x + y) as u8, 255])
        });
        let settings = Settings {
            gamma: 1.3,
            saturation: 1.4,
            contrast: 1.1,
            brightness: 0.12,
            temperature: 0.15,
            tint: 0.1,
            invert: true,
            ..Settings::default()
        };
        let expected = Pipeline::default().process(&source, &settings);
        let (actual, used, error) =
            Pipeline::default().process_with(&source, &settings, Some(&mut gpu), Engine::Gpu);
        assert!(used, "{error:?}");
        let max = actual
            .as_raw()
            .iter()
            .zip(expected.as_raw())
            .map(|(a, b)| a.abs_diff(*b))
            .max()
            .unwrap();
        println!("{} · Écart maximal CPU/GPU : {max}/255", gpu.name);
        assert!(max <= 2);
    }
}
