use crate::sr::{self, Activation, Model};
use eframe::wgpu::{self, util::DeviceExt};
use image::RgbaImage;
use std::{sync::mpsc, time::Duration};

const GROUPS_PER_ROW: u32 = 32_768;
const THREADS: u32 = 64;

pub struct Network {
    pipeline: wgpu::ComputePipeline,
    cached: Option<Passes>,
}

struct Passes {
    key: (Model, u32, u32),
    upload: wgpu::Buffer,
    outputs: Vec<wgpu::Buffer>,
    readback: wgpu::Buffer,
    passes: Vec<(wgpu::BindGroup, u32)>,
}

impl Network {
    pub fn new(device: &wgpu::Device) -> Result<Self, String> {
        device.push_error_scope(wgpu::ErrorFilter::Validation);
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("MandaLens · Super-résolution"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/sr.wgsl").into()),
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("Convolution et activation"),
            layout: None,
            module: &shader,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        if let Some(error) = pollster::block_on(device.pop_error_scope()) {
            return Err(error.to_string());
        }
        Ok(Self {
            pipeline,
            cached: None,
        })
    }

    fn allocate(&self, device: &wgpu::Device, key: (Model, u32, u32)) -> Result<Passes, String> {
        use wgpu::BufferUsages as Usage;
        let (model, w, h) = key;
        let layers = model.layers().ok_or("Poids invalides")?;
        let pixels = u64::from(w) * u64::from(h);
        let max = device.limits().max_storage_buffer_binding_size;
        if layers
            .iter()
            .any(|layer| pixels * layer.outputs as u64 * 4 > u64::from(max))
        {
            return Err("Résolution trop haute pour les buffers GPU neuronaux".into());
        }
        let buffer = |size, usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Tenseur de super-résolution"),
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        let upload = buffer(pixels * 4, Usage::STORAGE | Usage::COPY_DST);
        let readback = buffer(
            pixels * u64::from(model.scale().pow(2)) * 4,
            Usage::COPY_DST | Usage::MAP_READ,
        );
        let mut outputs = Vec::with_capacity(layers.len());
        let mut passes = Vec::with_capacity(layers.len());
        let layout = self.pipeline.get_bind_group_layout(0);
        for layer in layers {
            let activation = match layer.activation {
                Activation::Linear => 0,
                Activation::Relu => 1,
                Activation::Prelu => 2,
                Activation::Tanh => 3,
            };
            let mut parameters = vec![
                w,
                h,
                layer.kernel as u32,
                layer.inputs as u32,
                layer.outputs as u32,
                activation,
            ];
            parameters.extend(
                (0..layer.outputs).map(|i| layer.bias.get(i).unwrap_or(&layer.bias[0]).to_bits()),
            );
            parameters.extend(
                (0..layer.outputs).map(|i| layer.slope.get(i).copied().unwrap_or(0.0).to_bits()),
            );
            parameters.extend(layer.weights.iter().map(|value| value.to_bits()));
            let weights = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("Paramètres et poids"),
                contents: bytemuck::cast_slice(&parameters),
                usage: Usage::STORAGE,
            });
            let input = outputs.last().unwrap_or(&upload);
            let output = buffer(
                pixels * layer.outputs as u64 * 4,
                Usage::STORAGE | Usage::COPY_SRC,
            );
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Couche neuronale"),
                layout: &layout,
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
                        resource: weights.as_entire_binding(),
                    },
                ],
            });
            outputs.push(output);
            passes.push((
                group,
                (pixels as u32 * layer.outputs as u32).div_ceil(THREADS),
            ));
        }
        Ok(Passes {
            key,
            upload,
            outputs,
            readback,
            passes,
        })
    }

    pub fn enhance(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        image: &RgbaImage,
        model: Model,
    ) -> Result<RgbaImage, String> {
        let key = (model, image.width(), image.height());
        if self.cached.as_ref().is_none_or(|cache| cache.key != key) {
            self.cached = Some(self.allocate(device, key)?);
        }
        let cache = self.cached.as_ref().ok_or("Buffers GPU absents")?;
        queue.write_buffer(
            &cache.upload,
            0,
            bytemuck::cast_slice(&sr::luminance(image)),
        );
        let mut commands = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("Super-résolution"),
        });
        {
            let mut pass = commands.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
            pass.set_pipeline(&self.pipeline);
            for (group, count) in &cache.passes {
                pass.set_bind_group(0, group, &[]);
                pass.dispatch_workgroups(
                    (*count).min(GROUPS_PER_ROW),
                    count.div_ceil(GROUPS_PER_ROW),
                    1,
                );
            }
        }
        let output = cache.outputs.last().ok_or("Sortie GPU absente")?;
        commands.copy_buffer_to_buffer(output, 0, &cache.readback, 0, cache.readback.size());
        let index = queue.submit([commands.finish()]);
        let slice = cache.readback.slice(..);
        let (send, receive) = mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = send.send(result);
        });
        let _ = device.poll(wgpu::Maintain::WaitForSubmissionIndex(index));
        receive
            .recv_timeout(Duration::from_secs(2))
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?;
        let mapped = slice.get_mapped_range();
        let signal = bytemuck::cast_slice::<u8, f32>(&mapped).to_vec();
        drop(mapped);
        cache.readback.unmap();
        Ok(sr::compose(image, model, &signal))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "Mesure synthétique CPU/GPU à exécuter en Release"]
    fn compare_live_latency() {
        let instance = wgpu::Instance::default();
        let adapter =
            pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
                .unwrap();
        println!("{}", adapter.get_info().name);
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default(), None))
                .unwrap();
        let mut network = Network::new(&device).unwrap();
        for (w, h) in [(128, 72), (320, 180)] {
            let input = RgbaImage::from_fn(w, h, |x, y| {
                let value = ((x + y * 17) % 256) as u8;
                image::Rgba([value, value, value, 255])
            });
            for model in [Model::Fsrcnn, Model::Espcn, Model::EspcnX2] {
                let _ = sr::enhance(&input, model).unwrap();
                let _ = network.enhance(&device, &queue, &input, model).unwrap();
                let cpu = std::time::Instant::now();
                for _ in 0..3 {
                    std::hint::black_box(sr::enhance(&input, model).unwrap());
                }
                let cpu_ms = cpu.elapsed().as_secs_f64() * (1000.0 / 3.0);
                let gpu = std::time::Instant::now();
                for _ in 0..3 {
                    std::hint::black_box(network.enhance(&device, &queue, &input, model).unwrap());
                }
                let gpu_ms = gpu.elapsed().as_secs_f64() * (1000.0 / 3.0);
                println!(
                    "{} {w}×{h} · CPU {cpu_ms:.1} ms · GPU {gpu_ms:.1} ms",
                    model.name()
                );
            }
        }
    }
    #[test]
    #[ignore = "Requiert un adaptateur wgpu Windows"]
    fn gpu_matches_cpu() {
        let instance = wgpu::Instance::default();
        let adapter =
            pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
                .unwrap();
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default(), None))
                .unwrap();
        let mut network = Network::new(&device).unwrap();
        let input = RgbaImage::from_fn(32, 24, |x, y| {
            let v = ((x * 21 + y * 7) % 255) as u8;
            image::Rgba([v, v, v, 255])
        });
        for model in [Model::Fsrcnn, Model::Espcn, Model::EspcnX2] {
            let cpu = sr::enhance(&input, model).unwrap();
            let gpu = network.enhance(&device, &queue, &input, model).unwrap();
            assert_eq!(cpu.dimensions(), gpu.dimensions());
            assert!(cpu
                .as_raw()
                .iter()
                .zip(gpu.as_raw())
                .all(|(a, b)| a.abs_diff(*b) <= 1));
        }
    }
}
