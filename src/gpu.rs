use crate::{
    color::{Calibration, Conversion, Encoding, FilmType, Scan},
    geometry::Crop,
};
use anyhow::{Context, Result, anyhow, bail};
use bytemuck::{Pod, Zeroable};
use std::sync::mpsc;
use wgpu::util::DeviceExt;

pub struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::ComputePipeline,
    pub name: String,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Params {
    output_rows: [u32; 4],
    modes: [u32; 4],
    flags: [u32; 4],
    project_x: [f32; 4],
    project_y: [f32; 4],
    project_z: [f32; 4],
    region: [f32; 4],
    base: [f32; 4],
    low: [f32; 4],
    high: [f32; 4],
    gain: [f32; 4],
    basic: [f32; 4],
    levels: [f32; 4],
    effects: [f32; 4],
    clipping: [f32; 4],
    temperature: [f32; 4],
    tint: [f32; 4],
}

fn padded([r, g, b]: [f32; 3]) -> [f32; 4] {
    [r, g, b, 0.]
}

pub struct GpuScan {
    view: wgpu::TextureView,
}

impl Gpu {
    pub fn new() -> Result<Self> {
        pollster::block_on(Self::init())
    }

    async fn init() -> Result<Self> {
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor::from_env_or_default());
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                force_fallback_adapter: false,
                compatible_surface: None,
            })
            .await
            .context("没有找到兼容的 GPU。Windows 需要支持 Direct3D 12 或 Vulkan 的显卡与驱动")?;
        let info = adapter.get_info();
        if info.device_type == wgpu::DeviceType::Cpu {
            bail!(
                "检测到软件 GPU {}，请安装显卡驱动或选择硬件适配器",
                info.name
            );
        }
        let (device, queue) = adapter
            .request_device(
                &wgpu::DeviceDescriptor {
                    label: Some("FilmFrame image compute"),
                    required_features: wgpu::Features::empty(),
                    required_limits: wgpu::Limits::default().using_resolution(adapter.limits()),
                    memory_hints: wgpu::MemoryHints::MemoryUsage,
                },
                None,
            )
            .await
            .context("无法初始化 GPU")?;
        device.push_error_scope(wgpu::ErrorFilter::Validation);
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Negative inversion and crop"),
            source: wgpu::ShaderSource::Wgsl(include_str!("process.wgsl").into()),
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("FilmFrame"),
            layout: None,
            module: &shader,
            entry_point: Some("process"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            cache: None,
        });
        if let Some(error) = device.pop_error_scope().await {
            bail!("GPU 着色器初始化失败: {error}");
        }
        Ok(Self {
            device,
            queue,
            pipeline,
            name: format!("{} · {:?}", info.name, info.backend),
        })
    }

    pub fn upload(&self, scan: &Scan) -> Result<GpuScan> {
        let [width, height] = [scan.width(), scan.height()];
        let maximum = self.device.limits().max_texture_dimension_2d;
        if width.max(height) > maximum {
            bail!("扫描尺寸 {width}×{height} 超出此 GPU 单纹理边长限制 {maximum}");
        }
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("16-bit scan"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Uint,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let rows = 128_u32;
        let mut rgba = Vec::with_capacity((width * rows * 4) as usize);
        for top in (0..height).step_by(rows as usize) {
            let count = (height - top).min(rows);
            rgba.clear();
            let start = (top * width * 3) as usize;
            let end = start + (count * width * 3) as usize;
            for rgb in scan.as_raw()[start..end].chunks_exact(3) {
                rgba.extend_from_slice(&[rgb[0], rgb[1], rgb[2], 65535]);
            }
            self.queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d { x: 0, y: top, z: 0 },
                    aspect: wgpu::TextureAspect::All,
                },
                bytemuck::cast_slice(&rgba),
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(width * 8),
                    rows_per_image: Some(count),
                },
                wgpu::Extent3d {
                    width,
                    height: count,
                    depth_or_array_layers: 1,
                },
            );
        }
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        Ok(GpuScan { view })
    }

    pub fn process(
        &self,
        scan: &GpuScan,
        crop: Crop,
        calibration: Calibration,
        conversion: &Conversion,
    ) -> Result<Scan> {
        let width = crop.width;
        let height = crop.height;
        let row_bytes = u64::from(width) * 8;
        let rows = ((24 * 1024 * 1024 / row_bytes).max(1) as u32).min(height);
        let storage = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("16-bit image strip"),
            size: row_bytes * u64::from(rows),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let readback = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Readback strip"),
            size: row_bytes * u64::from(rows),
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let post = &conversion.post;
        let film = match calibration.film {
            FilmType::Mono => 1,
            FilmType::Positive => 2,
            _ => 0,
        };
        let mut params = Params {
            output_rows: [width, height, 0, rows],
            modes: [
                film,
                conversion.method.index(),
                u32::from(conversion.encoding == Encoding::Srgb),
                post.curve.index(),
            ],
            flags: [u32::from(post.soft_highs), u32::from(post.soft_lows), 0, 0],
            project_x: crop.projection.x,
            project_y: crop.projection.y,
            project_z: crop.projection.z,
            region: crop.region,
            base: padded(calibration.base),
            low: padded(calibration.low),
            high: padded(calibration.high),
            gain: padded(calibration.gain),
            basic: [
                post.exposure,
                post.brightness,
                post.contrast,
                post.saturation,
            ],
            levels: [post.lights, post.darks, post.whites, post.blacks],
            effects: [post.glow, post.fade, post.sharpen, 0.],
            clipping: [post.white_clip, post.black_clip, 0., 0.],
            temperature: post.temperature,
            tint: post.tint,
        };
        let uniform = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("Conversion settings"),
                contents: bytemuck::bytes_of(&params),
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            });
        let layout = self.pipeline.get_bind_group_layout(0);
        let bindings = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Conversion image and settings"),
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&scan.view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: storage.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: uniform.as_entire_binding(),
                },
            ],
        });
        let mut pixels = Vec::new();
        pixels
            .try_reserve_exact(width as usize * height as usize * 3)
            .context("没有足够的内存保存输出图像")?;
        for top in (0..height).step_by(rows as usize) {
            let count = (height - top).min(rows);
            params.output_rows[2] = top;
            params.output_rows[3] = count;
            self.queue
                .write_buffer(&uniform, 0, bytemuck::bytes_of(&params));
            let mut encoder = self
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
            {
                let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
                pass.set_pipeline(&self.pipeline);
                pass.set_bind_group(0, &bindings, &[]);
                pass.dispatch_workgroups(width.div_ceil(8), count.div_ceil(8), 1);
            }
            let size = row_bytes * u64::from(count);
            encoder.copy_buffer_to_buffer(&storage, 0, &readback, 0, size);
            self.queue.submit(Some(encoder.finish()));
            let slice = readback.slice(..size);
            let (send, receive) = mpsc::channel();
            slice.map_async(wgpu::MapMode::Read, move |result| {
                let _ = send.send(result);
            });
            self.device.poll(wgpu::Maintain::Wait);
            receive.recv().context("读取 GPU 输出时设备断开")??;
            {
                let raw = slice.get_mapped_range();
                for pair in bytemuck::cast_slice::<u8, u32>(&raw).chunks_exact(2) {
                    pixels.extend_from_slice(&[
                        pair[0] as u16,
                        (pair[0] >> 16) as u16,
                        pair[1] as u16,
                    ]);
                }
            }
            readback.unmap();
        }
        Scan::from_raw(width, height, pixels).ok_or_else(|| anyhow!("GPU 输出大小不正确"))
    }
}
