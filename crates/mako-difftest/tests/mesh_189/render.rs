//! Draws a recorded view with the game's own world renderer, off screen.

use glam::{Mat4, Vec3, Vec4};
use mako_assets::BlockAtlas;
use mako_render::WorldRenderer;
use mako_render::daylight::FogUniform;
use mako_render::frame_uniforms::FrameUniforms;
use mako_render::mesher::SectionMesh;
use mako_render::queue_gate::GatedQueue;
use mako_render::world_renderer::RelativeView;
use mako_world::SectionPos;

use crate::Result;
use crate::pixels::{Fog, View};

const COLOR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

pub struct Studio {
    device: wgpu::Device,
    queue: GatedQueue,
    uniforms: FrameUniforms,
    world: WorldRenderer,
}

impl Studio {
    pub fn new(atlas: &BlockAtlas, meshes: &[(SectionPos, SectionMesh)]) -> Result<Self> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        }))?;
        println!("drawing on {:?}", adapter.get_info());
        let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))?;
        let queue = GatedQueue::new(queue, Default::default());
        let uniforms = FrameUniforms::new(&device);
        let kind = adapter.get_info().device_type;
        let mut world = WorldRenderer::new(&device, &queue, &uniforms, atlas, COLOR, kind, false);
        world.set_occlusion_culling(false);
        for (pos, mesh) in meshes {
            world.upload_section(*pos, mesh);
        }
        Ok(Self {
            device,
            queue,
            uniforms,
            world,
        })
    }

    fn set_view(&mut self, view: &View) {
        let depth_range = Mat4::from_cols(
            Vec4::X,
            Vec4::Y,
            Vec4::new(0.0, 0.0, 0.5, 0.0),
            Vec4::new(0.0, 0.0, 0.5, 1.0),
        );
        let camera = depth_range * view.projection * view.model_view;
        let origin = view.feet.floor();
        let feet = (view.feet - origin).as_vec3();
        let eye = view.model_view.inverse().transform_point3(Vec3::ZERO) + feet;
        let relative = RelativeView {
            view_proj: camera * Mat4::from_translation(-feet),
            origin: origin.as_ivec3(),
            eye,
        };
        let light = &view.light.inputs;
        self.world.set_sun_brightness(light.sun);
        self.world.set_gamma(light.gamma);
        self.world.set_ambient_light(light.ambient);
        self.world.set_torch_flicker(light.flicker);
        self.world.set_fog(&match view.fog {
            Fog::Linear { start, end } => FogUniform::new(view.fog_color, eye, start, end),
            Fog::Exponential { density } => FogUniform::exponential(view.fog_color, eye, density),
        });
        self.world.set_relative_view(Some(relative));
        self.uniforms.set_origin(relative.origin);
        let absolute = camera * Mat4::from_translation(-view.feet.as_vec3());
        self.world
            .prepare(&mut self.uniforms, &absolute, eye + origin.as_vec3());
        self.uniforms.flush(&self.queue);
    }

    fn target(&self, view: &View, format: wgpu::TextureFormat) -> wgpu::Texture {
        self.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: extent(view),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        })
    }

    pub fn draw(&mut self, view: &View) -> Result<Vec<[u8; 3]>> {
        self.set_view(view);
        let color = self.target(view, COLOR);
        let depth = self.target(view, DEPTH);
        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let [r, g, b] = view.fog_color.map(f64::from);
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &color.create_view(&Default::default()),
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a: 1.0 }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth.create_view(&Default::default()),
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            self.world.draw_opaque(&mut pass);
            self.world.draw_cutout(&mut pass);
            self.world.draw_translucent(&mut pass);
        }
        self.read(encoder, &color, view)
    }

    fn read(
        &self,
        mut encoder: wgpu::CommandEncoder,
        color: &wgpu::Texture,
        view: &View,
    ) -> Result<Vec<[u8; 3]>> {
        let stride = (view.width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: u64::from(stride * view.height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            color.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(stride),
                    rows_per_image: None,
                },
            },
            extent(view),
        );
        self.queue.raw().submit([encoder.finish()]);
        buffer.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        self.device.poll(wgpu::PollType::wait_indefinitely())?;
        let bytes = buffer.slice(..).get_mapped_range()?;
        Ok(bytes
            .chunks_exact(stride as usize)
            .flat_map(|row| row[..view.width as usize * 4].as_chunks::<4>().0)
            .map(|p| [p[0], p[1], p[2]])
            .collect())
    }
}

fn extent(view: &View) -> wgpu::Extent3d {
    wgpu::Extent3d {
        width: view.width,
        height: view.height,
        depth_or_array_layers: 1,
    }
}
