//! The demo's renderer: shadows, the land and the car, then the water drawn over a copy of that
//! (so it can refract, absorb and reflect what is really there), the spray, bloom and tone mapping.
//! The ripple field and the particles are simulated on the GPU in compute passes each frame.
use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Quat, Vec2, Vec3, Vec4};
use wgpu::util::DeviceExt;
use winit::window::Window;

use crate::car_def::CarDef;
use crate::geom::{Instance, MeshBuilder, Vertex};
use crate::ocean::{self, Ocean};
use crate::terrain::{self, Terrain};

const HDR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const SHADOW_PX: u32 = 2048;
const NEAR: f32 = 0.1;
/// ripple window: texels across, metres per texel
pub const RIPPLE_N: u32 = 512;
pub const RIPPLE_CELL: f32 = 0.25;
pub const MAX_STAMPS: usize = 32;
pub const MAX_EMIT: usize = 48;
const WATER_RINGS: u32 = 170;
const WATER_SEG: u32 = 400;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Globals {
    view_proj: [[f32; 4]; 4],
    inv_view_proj: [[f32; 4]; 4],
    shadow0: [[f32; 4]; 4],
    shadow1: [[f32; 4]; 4],
    eye: [f32; 4],
    sun_dir: [f32; 4],
    sun_col: [f32; 4],
    sky_zen: [f32; 4],
    sky_hor: [f32; 4],
    amb: [f32; 4],
    screen: [f32; 4],
    paint: [f32; 4],
    wet: [f32; 4],
    ripple: [f32; 4],
    ripple_o: [f32; 4],
    wind: [f32; 4],
    qual: [f32; 4],
    eye_water: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Default)]
pub struct Stamp {
    pub a: [f32; 4],
    pub b: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct RippleU {
    origin: [i32; 2],
    prev: [i32; 2],
    n: i32,
    nstamps: i32,
    c2: f32,
    damp: f32,
    dt: f32,
    cell: f32,
    foam_keep: f32,
    pad: f32,
    stamps: [Stamp; MAX_STAMPS],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Default)]
pub struct Emitter {
    pub a: [f32; 4],
    pub b: [f32; 4],
    pub c: [f32; 4],
    pub d: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct PartU {
    dt: f32,
    time: f32,
    head: u32,
    nspawn: u32,
    wind: [f32; 4],
    nemit: u32,
    maxp: u32,
    pad: [u32; 2],
    emit: [Emitter; MAX_EMIT],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct PostU {
    texel: [f32; 4],
    params: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct TVert {
    pos: [f32; 3],
    nrm: [f32; 3],
}

/// What a frame needs to know about the car and the weather, from main.
#[derive(Clone, Copy)]
pub struct Frame {
    pub cam_eye: Vec3,
    pub cam_target: Vec3,
    pub fov: f32,
    pub time: f32,
    pub body: Mat4,
    pub wheels: [Mat4; 4],
    pub paint: Vec3,
    /// spray on the car, seconds out of the water, submerged now, drips
    pub wet: [f32; 4],
    /// highest water line on the car (body space y)
    pub waterline: f32,
}

/// Quality settings: the things that cost the most.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Quality {
    Low,
    High,
    Ultra,
}
impl Quality {
    pub fn name(self) -> &'static str {
        match self {
            Quality::Low => "LOW",
            Quality::High => "HIGH",
            Quality::Ultra => "ULTRA",
        }
    }
    fn ssr_steps(self) -> f32 {
        match self {
            Quality::Low => 0.0,
            Quality::High => 20.0,
            Quality::Ultra => 32.0,
        }
    }
    pub fn max_particles(self) -> u32 {
        match self {
            Quality::Low => 8192,
            Quality::High => 24576,
            Quality::Ultra => 49152,
        }
    }
    fn scale(self) -> f32 {
        match self {
            Quality::Low => 0.75,
            Quality::High => 1.0,
            Quality::Ultra => 1.0,
        }
    }
}

pub struct Tod {
    pub name: &'static str,
    sun: Vec3,
    sun_col: Vec3,
    zen: Vec3,
    hor: Vec3,
    amb: Vec3,
    fog: f32,
    exposure: f32,
    night: f32,
    clouds: f32,
}

pub fn tods() -> [Tod; 4] {
    [
        Tod { name: "Morning", sun: Vec3::new(0.55, 0.22, 0.65).normalize(), sun_col: Vec3::new(2.6, 2.1, 1.6), zen: Vec3::new(0.16, 0.30, 0.55), hor: Vec3::new(0.62, 0.62, 0.62), amb: Vec3::new(0.10, 0.09, 0.07), fog: 0.0011, exposure: 1.0, night: 0.0, clouds: 0.2 },
        Tod { name: "Midday", sun: Vec3::new(-0.25, 0.80, 0.45).normalize(), sun_col: Vec3::new(2.9, 2.75, 2.5), zen: Vec3::new(0.10, 0.26, 0.62), hor: Vec3::new(0.55, 0.66, 0.80), amb: Vec3::new(0.12, 0.12, 0.10), fog: 0.0007, exposure: 0.85, night: 0.0, clouds: 0.1 },
        Tod { name: "Sunset", sun: Vec3::new(-0.2, 0.08, 0.98).normalize(), sun_col: Vec3::new(3.2, 1.6, 0.6), zen: Vec3::new(0.10, 0.14, 0.32), hor: Vec3::new(0.95, 0.55, 0.32), amb: Vec3::new(0.08, 0.05, 0.04), fog: 0.0012, exposure: 0.8, night: 0.0, clouds: 0.35 },
        Tod { name: "Night", sun: Vec3::new(0.3, 0.45, -0.85).normalize(), sun_col: Vec3::new(0.16, 0.20, 0.30), zen: Vec3::new(0.004, 0.008, 0.02), hor: Vec3::new(0.02, 0.03, 0.05), amb: Vec3::new(0.01, 0.012, 0.018), fog: 0.0009, exposure: 3.0, night: 1.0, clouds: 0.3 },
    ]
}

/// How bright the computed sky should be for each time of day: matched to the horizon colour the
/// rest of the scene is lit for.
fn sky_scales() -> [Vec3; 4] {
    let lum = |c: Vec3| c.dot(Vec3::new(0.2126, 0.7152, 0.0722));
    tods().map(|t| {
        // a point on the horizon off to the side of the sun, and the zenith
        let side = Vec3::new(-t.sun.z, 0.0, t.sun.x).normalize_or(Vec3::X);
        let h = ocean::atmosphere((side + Vec3::Y * 0.08).normalize(), t.sun);
        let z = ocean::atmosphere(Vec3::Y, t.sun);
        let want = lum(t.hor) * 0.6 + lum(t.zen) * 0.4;
        let have = lum(h) * 0.6 + lum(z) * 0.4;
        if std::env::var("SKY_DEBUG").is_ok() { let k = want / have.max(1e-9); eprintln!("{}: hor {:?} zen {:?} (old {:?} {:?})", t.name, h * k, z * k, t.hor, t.zen); }
        // the sunset glow is very bright: hold it back so the sea is not washed out
        let dim = if t.sun.y < 0.15 { 0.6 } else { 1.0 };
        Vec3::splat(want / have.max(1e-9) * dim)
    })
}

struct Mesh {
    vb: wgpu::Buffer,
    ib: wgpu::Buffer,
    n: u32,
}

fn mesh(device: &wgpu::Device, v: &[u8], i: &[u32], label: &str) -> Mesh {
    Mesh {
        vb: device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some(label), contents: v, usage: wgpu::BufferUsages::VERTEX }),
        ib: device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some(label), contents: bytemuck::cast_slice(i), usage: wgpu::BufferUsages::INDEX }),
        n: i.len() as u32,
    }
}

fn car_mesh(device: &wgpu::Device, mb: &MeshBuilder, label: &str) -> Mesh {
    mesh(device, bytemuck::cast_slice::<Vertex, u8>(&mb.verts), &mb.idx, label)
}

struct Targets {
    w: u32,
    h: u32,
    hdr: wgpu::Texture,
    hdr_v: wgpu::TextureView,
    depth: wgpu::Texture,
    depth_v: wgpu::TextureView,
    scene: wgpu::Texture,
    depth_copy: wgpu::Texture,
    bloom_a: wgpu::TextureView,
    bloom_b: wgpu::TextureView,
    bg_water: wgpu::BindGroup,
    bg_bright: wgpu::BindGroup,
    bg_blur_h: wgpu::BindGroup,
    bg_blur_v: wgpu::BindGroup,
    bg_tone: wgpu::BindGroup,
}

pub struct Gfx {
    pub window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    srgb: bool,
    pub quality: Quality,
    pub tod: usize,
    tods: [Tod; 4],
    globals: wgpu::Buffer,
    /// by ripple parity * 2 + ocean parity
    bg0: [wgpu::BindGroup; 4],
    ocean: Ocean,
    sky_scale: [Vec3; 4],
    bgl_water: wgpu::BindGroupLayout,
    bgl_post: wgpu::BindGroupLayout,
    post_bufs: [wgpu::Buffer; 4],
    samp: wgpu::Sampler,
    terrain_core: Mesh,
    terrain_far: Mesh,
    water: Mesh,
    body: Mesh,
    glass: Mesh,
    wheel: Mesh,
    car_inst: wgpu::Buffer,
    shadow_views: [wgpu::TextureView; 2],
    light_bufs: [wgpu::Buffer; 2],
    light_bgs: [wgpu::BindGroup; 2],
    far_shadow_done: Option<usize>,
    p_sh_terrain: wgpu::RenderPipeline,
    p_sh_car: wgpu::RenderPipeline,
    p_sky: wgpu::RenderPipeline,
    p_terrain: wgpu::RenderPipeline,
    p_car: wgpu::RenderPipeline,
    p_water: wgpu::RenderPipeline,
    p_part: wgpu::RenderPipeline,
    p_bright: wgpu::RenderPipeline,
    p_blur: wgpu::RenderPipeline,
    p_tone: wgpu::RenderPipeline,
    targets: Targets,
    // ripples
    ripple_buf: wgpu::Buffer,
    ripple_bgs: [wgpu::BindGroup; 2],
    ripple_cur: usize,
    ripple_origin: [i32; 2],
    ripple_acc: f32,
    p_ripple: wgpu::ComputePipeline,
    // particles
    part_buf: wgpu::Buffer,
    part_u: wgpu::Buffer,
    part_bg: wgpu::BindGroup,
    p_spawn: wgpu::ComputePipeline,
    p_update: wgpu::ComputePipeline,
    part_head: u32,
    maxp: u32,
    shadow1: Mat4,
    empty_bg: wgpu::BindGroup,
}

impl Gfx {
    #[cfg(not(target_arch = "wasm32"))]
    pub fn new(window: Arc<Window>, terr: &Terrain, def: &CarDef, quality: Quality) -> Gfx {
        pollster::block_on(Self::new_async(window, terr, def, quality))
    }

    /// The browser can't block on the GPU, so the web build awaits this instead.
    pub async fn new_async(window: Arc<Window>, terr: &Terrain, def: &CarDef, quality: Quality) -> Gfx {
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor::from_env_or_default());
        let surface = instance.create_surface(window.clone()).expect("create surface");
        let adapter = (instance.request_adapter(&wgpu::RequestAdapterOptions { power_preference: wgpu::PowerPreference::HighPerformance, compatible_surface: Some(&surface), force_fallback_adapter: false }).await).expect("no GPU adapter");
        let info = adapter.get_info();
        crate::elog(&format!("[water_demo] GPU: {} ({:?})", info.name, info.backend));
        let limits = wgpu::Limits::default().using_resolution(adapter.limits());
        let (device, queue) = (adapter.request_device(&wgpu::DeviceDescriptor { label: Some("water demo"), required_features: wgpu::Features::empty(), required_limits: limits, memory_hints: wgpu::MemoryHints::Performance }, None).await).expect("request device");
        device.on_uncaptured_error(Box::new(|e| crate::elog(&format!("[wgpu error] {e}"))));
        let caps = surface.get_capabilities(&adapter);
        let format = caps.formats.iter().copied().find(|f| f.is_srgb()).unwrap_or(caps.formats[0]);
        let size = window.inner_size();
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: size.width.max(1),
            height: size.height.max(1),
            present_mode: wgpu::PresentMode::AutoVsync,
            desired_maximum_frame_latency: 2,
            alpha_mode: caps.alpha_modes[0],
            view_formats: vec![],
        };
        surface.configure(&device, &config);

        // ---- textures of the valley
        let n = terrain::N as u32;
        let tex = |label: &str, w: u32, h: u32, format: wgpu::TextureFormat, data: &[u8]| -> wgpu::TextureView {
            device
                .create_texture_with_data(&queue, &wgpu::TextureDescriptor { label: Some(label), size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 }, mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format, usage: wgpu::TextureUsages::TEXTURE_BINDING, view_formats: &[] }, wgpu::util::TextureDataOrder::LayerMajor, data)
                .create_view(&Default::default())
        };
        let height_v = tex("height", n, n, wgpu::TextureFormat::R32Float, bytemuck::cast_slice(&terr.h));
        let water_v = tex("water", n, n, wgpu::TextureFormat::Rgba32Float, bytemuck::cast_slice(&terr.water));
        let mat_v = tex("ground kind", n, n, wgpu::TextureFormat::Rgba8Unorm, bytemuck::cast_slice(&terr.mat));
        let det = detail_texture(256);
        let det_tex = device.create_texture(&wgpu::TextureDescriptor { label: Some("wave detail"), size: wgpu::Extent3d { width: 256, height: 256, depth_or_array_layers: 1 }, mip_level_count: 9, sample_count: 1, dimension: wgpu::TextureDimension::D2, format: wgpu::TextureFormat::Rgba8Unorm, usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST, view_formats: &[] });
        for (lvl, data) in det.iter().enumerate() {
            let s = 256u32 >> lvl;
            queue.write_texture(wgpu::TexelCopyTextureInfo { texture: &det_tex, mip_level: lvl as u32, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All }, data, wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(s * 4), rows_per_image: None }, wgpu::Extent3d { width: s, height: s, depth_or_array_layers: 1 });
        }
        let det_v = det_tex.create_view(&Default::default());
        let samp = device.create_sampler(&wgpu::SamplerDescriptor { address_mode_u: wgpu::AddressMode::Repeat, address_mode_v: wgpu::AddressMode::Repeat, mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, mipmap_filter: wgpu::FilterMode::Linear, ..Default::default() });
        let clamp_samp = device.create_sampler(&wgpu::SamplerDescriptor { mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, ..Default::default() });
        let cmp_samp = device.create_sampler(&wgpu::SamplerDescriptor { mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, compare: Some(wgpu::CompareFunction::LessEqual), ..Default::default() });
        let shadow_tex = device.create_texture(&wgpu::TextureDescriptor { label: Some("shadow"), size: wgpu::Extent3d { width: SHADOW_PX, height: SHADOW_PX, depth_or_array_layers: 2 }, mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format: DEPTH, usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING, view_formats: &[] });
        let shadow_all = shadow_tex.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() });
        let shadow_views = [0u32, 1].map(|i| shadow_tex.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2), base_array_layer: i, array_layer_count: Some(1), ..Default::default() }));
        let ripple_tex: [wgpu::Texture; 2] = [0, 1].map(|_| device.create_texture(&wgpu::TextureDescriptor { label: Some("ripple"), size: wgpu::Extent3d { width: RIPPLE_N, height: RIPPLE_N, depth_or_array_layers: 1 }, mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format: wgpu::TextureFormat::Rgba16Float, usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::STORAGE_BINDING, view_formats: &[] }));
        let ripple_v: [wgpu::TextureView; 2] = [0, 1].map(|i| ripple_tex[i].create_view(&Default::default()));

        // ---- layouts
        let vf = wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT;
        let ent = |binding: u32, visibility: wgpu::ShaderStages, ty: wgpu::BindingType| wgpu::BindGroupLayoutEntry { binding, visibility, ty, count: None };
        let uni = wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None };
        let tex_f = |filterable: bool| wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false };
        let bgl0 = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("globals"),
            entries: &[
                ent(0, vf, uni),
                ent(1, vf, tex_f(false)),
                ent(2, vf, tex_f(false)),
                ent(3, vf, tex_f(true)),
                ent(4, vf, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering)),
                ent(5, vf, wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Depth, view_dimension: wgpu::TextureViewDimension::D2Array, multisampled: false }),
                ent(6, vf, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison)),
                ent(7, vf, tex_f(false)),
                ent(8, vf, tex_f(true)),
                ent(9, vf, wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2Array, multisampled: false }),
                ent(10, vf, wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2Array, multisampled: false }),
                ent(11, vf, tex_f(true)),
                ent(12, vf, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering)),
            ],
        });
        let globals = device.create_buffer(&wgpu::BufferDescriptor { label: Some("globals"), size: std::mem::size_of::<Globals>() as u64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let ocean = Ocean::new(&device, &queue);
        let aniso = device.create_sampler(&wgpu::SamplerDescriptor { address_mode_u: wgpu::AddressMode::Repeat, address_mode_v: wgpu::AddressMode::Repeat, mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, mipmap_filter: wgpu::FilterMode::Linear, anisotropy_clamp: 16, ..Default::default() });
        let bg0 = [0usize, 1, 2, 3].map(|i| {
            let k = i / 2;
            let o = i % 2;
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("globals"),
                layout: &bgl0,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: globals.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&height_v) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&water_v) },
                    wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&mat_v) },
                    wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::Sampler(&samp) },
                    wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::TextureView(&shadow_all) },
                    wgpu::BindGroupEntry { binding: 6, resource: wgpu::BindingResource::Sampler(&cmp_samp) },
                    wgpu::BindGroupEntry { binding: 7, resource: wgpu::BindingResource::TextureView(&ripple_v[k]) },
                    wgpu::BindGroupEntry { binding: 8, resource: wgpu::BindingResource::TextureView(&det_v) },
                    wgpu::BindGroupEntry { binding: 9, resource: wgpu::BindingResource::TextureView(&ocean.disp_v[o]) },
                    wgpu::BindGroupEntry { binding: 10, resource: wgpu::BindingResource::TextureView(&ocean.deriv_v) },
                    wgpu::BindGroupEntry { binding: 11, resource: wgpu::BindingResource::TextureView(&ocean.sky_v) },
                    wgpu::BindGroupEntry { binding: 12, resource: wgpu::BindingResource::Sampler(&aniso) },
                ],
            })
        });
        let bgl_light = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("light"), entries: &[ent(0, wgpu::ShaderStages::VERTEX, uni)] });
        let light_bufs = [0, 1].map(|_| device.create_buffer(&wgpu::BufferDescriptor { label: Some("light"), size: 64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false }));
        let light_bgs = [0, 1].map(|k| device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("light"), layout: &bgl_light, entries: &[wgpu::BindGroupEntry { binding: 0, resource: light_bufs[k].as_entire_binding() }] }));
        let bgl_water = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("water"),
            entries: &[
                ent(1, vf, tex_f(true)),
                ent(2, vf, wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Depth, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }),
                ent(3, vf, wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only: true }, has_dynamic_offset: false, min_binding_size: None }),
            ],
        });
        let fr = wgpu::ShaderStages::FRAGMENT;
        let bgl_post = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("post"),
            entries: &[ent(0, fr, uni), ent(1, fr, tex_f(true)), ent(2, fr, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering)), ent(3, fr, tex_f(true))],
        });

        // ---- shaders and pipelines
        let scene_src = format!("{}\n{}", include_str!("scene.wgsl"), include_str!("water.wgsl"));
        let scene = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("scene"), source: wgpu::ShaderSource::Wgsl(scene_src.into()) });
        let sim_sm = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("sim"), source: wgpu::ShaderSource::Wgsl(include_str!("sim.wgsl").into()) });
        let post_sm = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("post"), source: wgpu::ShaderSource::Wgsl(include_str!("post.wgsl").into()) });
        let lay_main = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &[&bgl0], push_constant_ranges: &[] });
        let lay_water = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &[&bgl0, &bgl_water], push_constant_ranges: &[] });
        let bgl_empty = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("empty"), entries: &[] });
        let empty_bg = device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("empty"), layout: &bgl_empty, entries: &[] });
        let lay_shadow = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &[&bgl_empty, &bgl_light], push_constant_ranges: &[] });
        let lay_post = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &[&bgl_post], push_constant_ranges: &[] });

        let tv_attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3];
        let terrain_buf = wgpu::VertexBufferLayout { array_stride: 24, step_mode: wgpu::VertexStepMode::Vertex, attributes: &tv_attrs };
        let cv_attrs = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x4];
        let ci_attrs = wgpu::vertex_attr_array![3 => Float32x4, 4 => Float32x4, 5 => Float32x4, 6 => Float32x4, 7 => Float32x4];
        let car_bufs = [
            wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<Vertex>() as u64, step_mode: wgpu::VertexStepMode::Vertex, attributes: &cv_attrs },
            wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<Instance>() as u64, step_mode: wgpu::VertexStepMode::Instance, attributes: &ci_attrs },
        ];
        let wv_attrs = wgpu::vertex_attr_array![0 => Float32x2];
        let water_buf = wgpu::VertexBufferLayout { array_stride: 8, step_mode: wgpu::VertexStepMode::Vertex, attributes: &wv_attrs };

        let premul = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha, operation: wgpu::BlendOperation::Add };
        let render = |label: &str, layout: &wgpu::PipelineLayout, module: &wgpu::ShaderModule, vs: &str, fs: Option<&str>, bufs: &[wgpu::VertexBufferLayout], format: Option<wgpu::TextureFormat>, depth: Option<(bool, wgpu::CompareFunction)>, blend: bool, cull: bool| {
            let targets = [format.map(|f| wgpu::ColorTargetState { format: f, blend: if blend { Some(wgpu::BlendState { color: premul, alpha: premul }) } else { None }, write_mask: wgpu::ColorWrites::ALL })];
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(layout),
                vertex: wgpu::VertexState { module, entry_point: Some(vs), compilation_options: Default::default(), buffers: bufs },
                fragment: fs.map(|f| wgpu::FragmentState { module, entry_point: Some(f), compilation_options: Default::default(), targets: &targets }),
                primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleList, cull_mode: if cull { Some(wgpu::Face::Back) } else { None }, ..Default::default() },
                depth_stencil: depth.map(|(write, cmp)| wgpu::DepthStencilState { format: DEPTH, depth_write_enabled: write, depth_compare: cmp, stencil: Default::default(), bias: Default::default() }),
                multisample: Default::default(),
                multiview: None,
                cache: None,
            })
        };
        use wgpu::CompareFunction::{GreaterEqual, LessEqual};
        let p_sh_terrain = render("shadow terrain", &lay_shadow, &scene, "vs_shadow_terrain", None, std::slice::from_ref(&terrain_buf), None, Some((true, LessEqual)), false, false);
        let p_sh_car = render("shadow car", &lay_shadow, &scene, "vs_shadow_car", None, &car_bufs, None, Some((true, LessEqual)), false, false);
        let p_sky = render("sky", &lay_main, &scene, "vs_sky", Some("fs_sky"), &[], Some(HDR), Some((false, GreaterEqual)), false, false);
        let p_terrain = render("terrain", &lay_main, &scene, "vs_terrain", Some("fs_terrain"), std::slice::from_ref(&terrain_buf), Some(HDR), Some((true, GreaterEqual)), false, false);
        let p_car = render("car", &lay_main, &scene, "vs_car", Some("fs_car"), &car_bufs, Some(HDR), Some((true, GreaterEqual)), false, false);
        let p_water = render("water", &lay_water, &scene, "vs_water", Some("fs_water"), std::slice::from_ref(&water_buf), Some(HDR), Some((true, GreaterEqual)), false, false);
        let p_part = render("spray", &lay_water, &scene, "vs_part", Some("fs_part"), &[], Some(HDR), Some((false, GreaterEqual)), true, false);
        let p_bright = render("bright", &lay_post, &post_sm, "vs_full", Some("fs_bright"), &[], Some(HDR), None, false, false);
        let p_blur = render("blur", &lay_post, &post_sm, "vs_full", Some("fs_blur"), &[], Some(HDR), None, false, false);
        let p_tone = render("tonemap", &lay_post, &post_sm, "vs_full", Some("fs_tonemap"), &[], Some(config.format), None, false, false);

        // ---- compute: ripples
        let cs = wgpu::ShaderStages::COMPUTE;
        let bgl_ripple = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ripple"),
            entries: &[ent(0, cs, uni), ent(1, cs, tex_f(false)), ent(2, cs, wgpu::BindingType::StorageTexture { access: wgpu::StorageTextureAccess::WriteOnly, format: wgpu::TextureFormat::Rgba16Float, view_dimension: wgpu::TextureViewDimension::D2 })],
        });
        let ripple_buf = device.create_buffer(&wgpu::BufferDescriptor { label: Some("ripple u"), size: std::mem::size_of::<RippleU>() as u64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        // bind group k reads texture k and writes the other one
        let ripple_bgs = [0usize, 1].map(|k| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("ripple"),
                layout: &bgl_ripple,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: ripple_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&ripple_v[k]) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&ripple_v[1 - k]) },
                ],
            })
        });
        let lay_ripple = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &[&bgl_ripple], push_constant_ranges: &[] });
        let p_ripple = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: Some("ripple"), layout: Some(&lay_ripple), module: &sim_sm, entry_point: Some("cs_ripple"), compilation_options: Default::default(), cache: None });

        // ---- compute: particles (the buffer is sized for the best quality, so switching costs nothing)
        let maxp_alloc = Quality::Ultra.max_particles();
        let part_buf = device.create_buffer(&wgpu::BufferDescriptor { label: Some("particles"), size: maxp_alloc as u64 * 48, usage: wgpu::BufferUsages::STORAGE, mapped_at_creation: false });
        let part_u = device.create_buffer(&wgpu::BufferDescriptor { label: Some("particle u"), size: std::mem::size_of::<PartU>() as u64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let bgl_part = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("particles"),
            entries: &[ent(0, cs, uni), ent(1, cs, wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only: false }, has_dynamic_offset: false, min_binding_size: None }), ent(2, cs, tex_f(false)), ent(3, cs, tex_f(false))],
        });
        let part_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("particles"),
            layout: &bgl_part,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: part_u.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: part_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&height_v) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&water_v) },
            ],
        });
        let lay_part = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &[&bgl_part], push_constant_ranges: &[] });
        let p_spawn = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: Some("spawn"), layout: Some(&lay_part), module: &sim_sm, entry_point: Some("cs_spawn"), compilation_options: Default::default(), cache: None });
        let p_update = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: Some("update"), layout: Some(&lay_part), module: &sim_sm, entry_point: Some("cs_update"), compilation_options: Default::default(), cache: None });

        // ---- meshes
        let (tc, tf) = terrain_meshes(terr);
        let terrain_core = mesh(&device, bytemuck::cast_slice(&tc.0), &tc.1, "terrain core");
        let terrain_far = mesh(&device, bytemuck::cast_slice(&tf.0), &tf.1, "terrain far");
        let wm = water_grid();
        let water = mesh(&device, bytemuck::cast_slice(&wm.0), &wm.1, "water");
        let body = car_mesh(&device, &crate::car::build_body(def), "body");
        let glass = car_mesh(&device, &crate::car::build_glass(def), "glass");
        let wheel = car_mesh(&device, &crate::car::build_wheel(def), "wheel");
        let car_inst = device.create_buffer(&wgpu::BufferDescriptor { label: Some("car inst"), size: 5 * std::mem::size_of::<Instance>() as u64, usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });

        let post_bufs = [0, 1, 2, 3].map(|_| device.create_buffer(&wgpu::BufferDescriptor { label: Some("post"), size: 32, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false }));
        let srgb = config.format.is_srgb();
        let targets = make_targets(&device, &config, quality.scale(), &bgl_water, &bgl_post, &post_bufs, &clamp_samp, &part_buf);
        Gfx {
            window,
            surface,
            device,
            queue,
            config,
            srgb,
            quality,
            tod: 1,
            tods: tods(),
            globals,
            bg0,
            ocean,
            sky_scale: sky_scales(),
            bgl_water,
            bgl_post,
            post_bufs,
            samp: clamp_samp,
            terrain_core,
            terrain_far,
            water,
            body,
            glass,
            wheel,
            car_inst,
            shadow_views,
            light_bufs,
            light_bgs,
            far_shadow_done: None,
            p_sh_terrain,
            p_sh_car,
            p_sky,
            p_terrain,
            p_car,
            p_water,
            p_part,
            p_bright,
            p_blur,
            p_tone,
            targets,
            ripple_buf,
            ripple_bgs,
            ripple_cur: 0,
            ripple_origin: [0, 0],
            ripple_acc: 0.0,
            p_ripple,
            part_buf,
            part_u,
            part_bg,
            p_spawn,
            p_update,
            part_head: 0,
            maxp: quality.max_particles(),
            shadow1: Mat4::IDENTITY,
            empty_bg,
        }
    }

    pub fn resize(&mut self, w: u32, h: u32) {
        if w == 0 || h == 0 {
            return;
        }
        self.config.width = w;
        self.config.height = h;
        self.surface.configure(&self.device, &self.config);
        self.rebuild();
    }

    fn rebuild(&mut self) {
        self.targets = make_targets(&self.device, &self.config, self.quality.scale(), &self.bgl_water, &self.bgl_post, &self.post_bufs, &self.samp, &self.part_buf);
    }

    pub fn set_quality(&mut self, q: Quality) {
        self.quality = q;
        self.maxp = q.max_particles();
        self.part_head %= self.maxp;
        self.rebuild();
    }

    pub fn tod_name(&self) -> &'static str {
        self.tods[self.tod].name
    }

    /// Run the water's own simulation for `dt`: the ripple field (fixed 120 Hz steps) and the
    /// particles. `centre` is where the ripple window should be centred (the car).
    pub fn simulate(&mut self, dt: f32, time: f32, centre: Vec3, stamps: &[Stamp], emitters: &[Emitter], wind: Vec3) {
        let mut enc = self.device.create_command_encoder(&Default::default());
        // ---- ripples
        let step = 1.0 / 120.0;
        self.ripple_acc = (self.ripple_acc + dt).min(step * 6.0);
        let half = RIPPLE_N as i32 / 2;
        let want = [(centre.x / RIPPLE_CELL).floor() as i32 - half, (centre.z / RIPPLE_CELL).floor() as i32 - half];
        let mut first = true;
        while self.ripple_acc >= step {
            self.ripple_acc -= step;
            let prev = self.ripple_origin;
            // move the window in whole texels, not too far at once (it wraps)
            let origin = if first { want } else { prev };
            first = false;
            let mut u = RippleU {
                origin,
                prev,
                n: RIPPLE_N as i32,
                nstamps: stamps.len().min(MAX_STAMPS) as i32,
                // wave speed 3.2 m/s
                c2: (3.2 * step / RIPPLE_CELL).powi(2),
                damp: 0.985,
                dt: step,
                cell: RIPPLE_CELL,
                foam_keep: (-step / 5.0f32).exp(),
                pad: 0.0,
                stamps: [Stamp::default(); MAX_STAMPS],
            };
            for (i, s) in stamps.iter().take(MAX_STAMPS).enumerate() {
                u.stamps[i] = *s;
            }
            self.ripple_origin = origin;
            // each step needs its own uniforms: submit them one by one
            self.queue.write_buffer(&self.ripple_buf, 0, bytemuck::bytes_of(&u));
            {
                let mut pass = enc.begin_compute_pass(&Default::default());
                pass.set_pipeline(&self.p_ripple);
                pass.set_bind_group(0, &self.ripple_bgs[self.ripple_cur], &[]);
                pass.dispatch_workgroups(RIPPLE_N / 8, RIPPLE_N / 8, 1);
            }
            self.queue.submit([std::mem::replace(&mut enc, self.device.create_command_encoder(&Default::default())).finish()]);
            self.ripple_cur = 1 - self.ripple_cur;
        }
        // ---- the sea
        self.ocean.step(&mut enc, &self.queue, time, dt);
        // ---- particles
        let mut u = PartU { dt: dt.min(0.05), time, head: self.part_head, nspawn: 0, wind: [wind.x, wind.y, wind.z, 0.0], nemit: 0, maxp: self.maxp, pad: [0; 2], emit: [Emitter::default(); MAX_EMIT] };
        let mut total = 0u32;
        for e in emitters.iter().take(MAX_EMIT) {
            let count = (e.d[0] as u32).min(4000u32.saturating_sub(total));
            if count == 0 {
                continue;
            }
            let mut e = *e;
            e.a[3] = total as f32;
            e.d[0] = count as f32;
            u.emit[u.nemit as usize] = e;
            u.nemit += 1;
            total += count;
        }
        u.nspawn = total;
        self.queue.write_buffer(&self.part_u, 0, bytemuck::bytes_of(&u));
        {
            let mut pass = enc.begin_compute_pass(&Default::default());
            pass.set_bind_group(0, &self.part_bg, &[]);
            if total > 0 {
                pass.set_pipeline(&self.p_spawn);
                pass.dispatch_workgroups(total.div_ceil(64), 1, 1);
            }
            pass.set_pipeline(&self.p_update);
            pass.dispatch_workgroups(self.maxp.div_ceil(64), 1, 1);
        }
        self.part_head = (self.part_head + total) % self.maxp;
        self.queue.submit([enc.finish()]);
    }

    fn light_matrix(sun: Vec3, centre: Vec3, r: f32) -> Mat4 {
        let up = if sun.y.abs() > 0.99 { Vec3::X } else { Vec3::Y };
        let view = look_at(centre + sun * 900.0, centre, up);
        // snap to whole texels so the shadows do not crawl as the car moves
        let c = view.transform_point3(centre);
        let texel = 2.0 * r / SHADOW_PX as f32;
        let dx = (c.x / texel).round() * texel - c.x;
        let dy = (c.y / texel).round() * texel - c.y;
        ortho(-r + c.x + dx, r + c.x + dx, -r + c.y + dy, r + c.y + dy, 1.0, 1900.0) * view
    }

    fn write_globals(&mut self, f: &Frame, w: u32, h: u32, terr: &Terrain) -> (Mat4, Mat4) {
        let td = &self.tods[self.tod];
        let aspect = w as f32 / h as f32;
        let proj = proj_infinite_reverse(f.fov.to_radians(), aspect, NEAR);
        let view = look_at(f.cam_eye, f.cam_target, Vec3::Y);
        let vp = proj * view;
        let sun = td.sun;
        let s0 = Self::light_matrix(sun, f.body.w_axis.truncate(), 45.0);
        if self.far_shadow_done != Some(self.tod) {
            self.shadow1 = Self::light_matrix(sun, Vec3::new(-50.0, 20.0, -60.0), 650.0);
        }
        let ew = terr.water_at(f.cam_eye.x, f.cam_eye.z);
        let g = Globals {
            view_proj: vp.to_cols_array_2d(),
            inv_view_proj: vp.inverse().to_cols_array_2d(),
            shadow0: s0.to_cols_array_2d(),
            shadow1: self.shadow1.to_cols_array_2d(),
            eye: [f.cam_eye.x, f.cam_eye.y, f.cam_eye.z, f.time],
            sun_dir: sun.extend(td.exposure).to_array(),
            sun_col: td.sun_col.extend(0.6).to_array(),
            sky_zen: td.zen.extend(td.night).to_array(),
            sky_hor: td.hor.extend(td.fog).to_array(),
            amb: td.amb.extend(td.clouds).to_array(),
            screen: [w as f32, h as f32, 1.0 / w as f32, 1.0 / h as f32],
            paint: f.paint.extend(f.waterline).to_array(),
            wet: f.wet,
            ripple: [0.0, 0.0, RIPPLE_CELL, RIPPLE_N as f32],
            ripple_o: [self.ripple_origin[0] as f32, self.ripple_origin[1] as f32, 0.0, 0.0],
            wind: [0.8, 0.6, 1.0, std::env::var("WATER_DBG").ok().and_then(|v| v.parse().ok()).unwrap_or(0.0)],
            qual: [self.quality.ssr_steps(), 1.0 / SHADOW_PX as f32, 1.0, if self.quality == Quality::Low { 0.0 } else { 1.0 }],
            eye_water: ew,
        };
        self.queue.write_buffer(&self.globals, 0, bytemuck::bytes_of(&g));
        self.queue.write_buffer(&self.light_bufs[0], 0, bytemuck::bytes_of(&s0.to_cols_array()));
        self.queue.write_buffer(&self.light_bufs[1], 0, bytemuck::bytes_of(&self.shadow1.to_cols_array()));
        (vp, s0)
    }

    fn encode(&mut self, f: &Frame, terr: &Terrain, out: &wgpu::TextureView) -> wgpu::CommandEncoder {
        let (w, h) = (self.targets.w, self.targets.h);
        self.write_globals(f, w, h, terr);
        let mut insts = [Instance::new(f.body, [1.0, 1.0, 1.0, 0.0]); 5];
        for i in 0..4 {
            insts[i + 1] = Instance::new(f.wheels[i], [1.0, 1.0, 1.0, 1.0]);
        }
        self.queue.write_buffer(&self.car_inst, 0, bytemuck::cast_slice(&insts));
        let td_exp = self.tods[self.tod].exposure;
        let (ow, oh) = (self.config.width, self.config.height);
        let post = [
            PostU { texel: [1.0 / w as f32, 1.0 / h as f32, 0.0, 0.0], params: [td_exp, 0.0, 0.0, 0.0] },
            PostU { texel: [2.0 / w as f32, 2.0 / h as f32, 1.0, 0.0], params: [td_exp, 0.0, 0.0, 0.0] },
            PostU { texel: [2.0 / w as f32, 2.0 / h as f32, 0.0, 1.0], params: [td_exp, 0.0, 0.0, 0.0] },
            PostU { texel: [1.0 / ow as f32, 1.0 / oh as f32, 0.0, 0.0], params: [td_exp, 0.06, self.srgb as u8 as f32, 0.35] },
        ];
        for k in 0..4 {
            self.queue.write_buffer(&self.post_bufs[k], 0, bytemuck::bytes_of(&post[k]));
        }
        let mut enc = self.device.create_command_encoder(&Default::default());
        {
            let td = &self.tods[self.tod];
            self.ocean.sky(&mut enc, &self.queue, self.tod, td.sun, self.sky_scale[self.tod], td.night);
        }
        let bg0 = &self.bg0[self.ripple_cur * 2 + self.ocean.cur];
        let draw_mesh = |pass: &mut wgpu::RenderPass<'_>, m: &Mesh| {
            pass.set_vertex_buffer(0, m.vb.slice(..));
            pass.set_index_buffer(m.ib.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..m.n, 0, 0..1);
        };
        let draw_car = |pass: &mut wgpu::RenderPass<'_>, m: &Mesh, inst: std::ops::Range<u32>, ib: &wgpu::Buffer| {
            pass.set_vertex_buffer(0, m.vb.slice(..));
            pass.set_vertex_buffer(1, ib.slice(..));
            pass.set_index_buffer(m.ib.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..m.n, 0, inst);
        };
        // ---- shadows: near cascade every frame, the far one once per time of day
        for k in 0..2 {
            if k == 1 && self.far_shadow_done == Some(self.tod) {
                continue;
            }
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("shadow"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment { view: &self.shadow_views[k], depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }), stencil_ops: None }),
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_bind_group(0, &self.empty_bg, &[]);
            pass.set_bind_group(1, &self.light_bgs[k], &[]);
            pass.set_pipeline(&self.p_sh_terrain);
            draw_mesh(&mut pass, &self.terrain_core);
            if k == 1 {
                draw_mesh(&mut pass, &self.terrain_far);
            } else {
                pass.set_pipeline(&self.p_sh_car);
                draw_car(&mut pass, &self.body, 0..1, &self.car_inst);
                draw_car(&mut pass, &self.glass, 0..1, &self.car_inst);
                draw_car(&mut pass, &self.wheel, 1..5, &self.car_inst);
            }
        }
        self.far_shadow_done = Some(self.tod);
        let t = &self.targets;
        // ---- opaque scene
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("opaque"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &t.hdr_v, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store } })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment { view: &t.depth_v, depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(0.0), store: wgpu::StoreOp::Store }), stencil_ops: None }),
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_bind_group(0, bg0, &[]);
            pass.set_pipeline(&self.p_car);
            draw_car(&mut pass, &self.body, 0..1, &self.car_inst);
            draw_car(&mut pass, &self.glass, 0..1, &self.car_inst);
            draw_car(&mut pass, &self.wheel, 1..5, &self.car_inst);
            pass.set_pipeline(&self.p_terrain);
            draw_mesh(&mut pass, &self.terrain_core);
            draw_mesh(&mut pass, &self.terrain_far);
            pass.set_pipeline(&self.p_sky);
            pass.draw(0..3, 0..1);
        }
        // ---- a copy of it for the water to look through and reflect
        let ext = wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 };
        enc.copy_texture_to_texture(t.hdr.as_image_copy(), t.scene.as_image_copy(), ext);
        enc.copy_texture_to_texture(t.depth.as_image_copy(), t.depth_copy.as_image_copy(), ext);
        // ---- water, then the spray over it
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("water"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &t.hdr_v, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store } })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment { view: &t.depth_v, depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store }), stencil_ops: None }),
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_bind_group(0, bg0, &[]);
            pass.set_bind_group(1, &t.bg_water, &[]);
            if std::env::var("WATER_OFF").is_err() {
                pass.set_pipeline(&self.p_water);
                draw_mesh(&mut pass, &self.water);
            }
            pass.set_pipeline(&self.p_part);
            pass.draw(0..6, 0..self.maxp);
        }
        // ---- bloom and tone mapping
        let blit = |enc: &mut wgpu::CommandEncoder, view: &wgpu::TextureView, pipe: &wgpu::RenderPipeline, bg: &wgpu::BindGroup| {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("post"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment { view, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store } })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_pipeline(pipe);
            pass.set_bind_group(0, bg, &[]);
            pass.draw(0..3, 0..1);
        };
        blit(&mut enc, &t.bloom_a, &self.p_bright, &t.bg_bright);
        blit(&mut enc, &t.bloom_b, &self.p_blur, &t.bg_blur_h);
        blit(&mut enc, &t.bloom_a, &self.p_blur, &t.bg_blur_v);
        blit(&mut enc, out, &self.p_tone, &t.bg_tone);
        enc
    }

    pub fn render(&mut self, f: &Frame, terr: &Terrain) {
        let frame = match self.surface.get_current_texture() {
            Ok(fr) => fr,
            Err(_) => {
                self.surface.configure(&self.device, &self.config);
                return;
            }
        };
        let view = frame.texture.create_view(&Default::default());
        let enc = self.encode(f, terr, &view);
        self.queue.submit([enc.finish()]);
        frame.present();
    }

    /// Render offscreen and return RGBA8 pixels.
    pub fn capture(&mut self, f: &Frame, terr: &Terrain) -> (u32, u32, Vec<u8>) {
        let (w, h) = (self.config.width, self.config.height);
        let tex = self.device.create_texture(&wgpu::TextureDescriptor { label: Some("capture"), size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 }, mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format: self.config.format, usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC, view_formats: &[] });
        let view = tex.create_view(&Default::default());
        let mut enc = self.encode(f, terr, &view);
        let bpr = (w * 4).div_ceil(256) * 256;
        let buf = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("readback"), size: (bpr * h) as u64, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
        enc.copy_texture_to_buffer(tex.as_image_copy(), wgpu::TexelCopyBufferInfo { buffer: &buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(bpr), rows_per_image: Some(h) } }, wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 });
        self.queue.submit([enc.finish()]);
        let slice = buf.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        self.device.poll(wgpu::Maintain::Wait);
        let data = slice.get_mapped_range();
        let bgra = matches!(self.config.format, wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb);
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h as usize {
            for px in data[y * bpr as usize..y * bpr as usize + w as usize * 4].chunks_exact(4) {
                if bgra { out.extend_from_slice(&[px[2], px[1], px[0], 255]) } else { out.extend_from_slice(&[px[0], px[1], px[2], 255]) }
            }
        }
        drop(data);
        buf.unmap();
        (w, h, out)
    }

    pub fn wait(&self) {
        self.device.poll(wgpu::Maintain::Wait);
    }
}

fn make_targets(device: &wgpu::Device, config: &wgpu::SurfaceConfiguration, scale: f32, bgl_water: &wgpu::BindGroupLayout, bgl_post: &wgpu::BindGroupLayout, post_bufs: &[wgpu::Buffer; 4], samp: &wgpu::Sampler, part_buf: &wgpu::Buffer) -> Targets {
    let w = ((config.width as f32 * scale) as u32).max(8);
    let h = ((config.height as f32 * scale) as u32).max(8);
    let mk = |label: &str, w: u32, h: u32, format: wgpu::TextureFormat, usage: wgpu::TextureUsages| device.create_texture(&wgpu::TextureDescriptor { label: Some(label), size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 }, mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format, usage, view_formats: &[] });
    use wgpu::TextureUsages as U;
    let hdr = mk("hdr", w, h, HDR, U::RENDER_ATTACHMENT | U::TEXTURE_BINDING | U::COPY_SRC);
    let depth = mk("depth", w, h, DEPTH, U::RENDER_ATTACHMENT | U::COPY_SRC);
    let scene = mk("scene copy", w, h, HDR, U::TEXTURE_BINDING | U::COPY_DST);
    let depth_copy = mk("depth copy", w, h, DEPTH, U::TEXTURE_BINDING | U::COPY_DST);
    let (bw, bh) = ((w / 2).max(1), (h / 2).max(1));
    let ba = mk("bloom a", bw, bh, HDR, U::RENDER_ATTACHMENT | U::TEXTURE_BINDING);
    let bb = mk("bloom b", bw, bh, HDR, U::RENDER_ATTACHMENT | U::TEXTURE_BINDING);
    let hdr_v = hdr.create_view(&Default::default());
    let depth_v = depth.create_view(&Default::default());
    let scene_v = scene.create_view(&Default::default());
    let depth_copy_v = depth_copy.create_view(&Default::default());
    let bloom_a = ba.create_view(&Default::default());
    let bloom_b = bb.create_view(&Default::default());
    let bg_water = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("water"),
        layout: bgl_water,
        entries: &[
            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&scene_v) },
            wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&depth_copy_v) },
            wgpu::BindGroupEntry { binding: 3, resource: part_buf.as_entire_binding() },
        ],
    });
    let pbg = |k: usize, a: &wgpu::TextureView, b: &wgpu::TextureView| {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("post"),
            layout: bgl_post,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: post_bufs[k].as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(a) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(samp) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(b) },
            ],
        })
    };
    let bg_bright = pbg(0, &hdr_v, &bloom_b);
    let bg_blur_h = pbg(1, &bloom_a, &hdr_v);
    let bg_blur_v = pbg(2, &bloom_b, &hdr_v);
    let bg_tone = pbg(3, &hdr_v, &bloom_a);
    Targets { w, h, hdr, hdr_v, depth, depth_v, scene, depth_copy, bloom_a, bloom_b, bg_water, bg_bright, bg_blur_h, bg_blur_v, bg_tone }
}

fn look_at(eye: Vec3, target: Vec3, up: Vec3) -> Mat4 {
    let f = (target - eye).try_normalize().unwrap_or(-Vec3::Z);
    let mut s = f.cross(up);
    if s.length_squared() < 1e-8 {
        s = Vec3::X;
    }
    let s = s.normalize();
    let u = s.cross(f);
    Mat4::from_cols_array(&[s.x, u.x, -f.x, 0.0, s.y, u.y, -f.y, 0.0, s.z, u.z, -f.z, 0.0, -s.dot(eye), -u.dot(eye), f.dot(eye), 1.0])
}

/// Right-handed orthographic projection to wgpu's 0..1 depth.
fn ortho(l: f32, r: f32, b: f32, t: f32, n: f32, f: f32) -> Mat4 {
    let (rl, tb, fne) = (1.0 / (r - l), 1.0 / (t - b), 1.0 / (n - f));
    Mat4::from_cols_array(&[2.0 * rl, 0.0, 0.0, 0.0, 0.0, 2.0 * tb, 0.0, 0.0, 0.0, 0.0, fne, 0.0, -(l + r) * rl, -(t + b) * tb, n * fne, 1.0])
}

fn proj_infinite_reverse(fov_y: f32, aspect: f32, near: f32) -> Mat4 {
    let f = 1.0 / (fov_y * 0.5).tan();
    Mat4::from_cols_array(&[f / aspect, 0.0, 0.0, 0.0, 0.0, f, 0.0, 0.0, 0.0, 0.0, 0.0, -1.0, 0.0, 0.0, near, 0.0])
}

/// The land: the detailed map at 2 m, and a coarse ring out to the horizon.
#[allow(clippy::type_complexity)]
fn terrain_meshes(t: &Terrain) -> ((Vec<TVert>, Vec<u32>), (Vec<TVert>, Vec<u32>)) {
    let step = 2.0;
    let m = ((2.0 * terrain::HALF) / step) as u32 + 1;
    let mut v: Vec<TVert> = Vec::with_capacity((m * m) as usize);
    for j in 0..m {
        for i in 0..m {
            let (x, z) = (i as f32 * step - terrain::HALF, j as f32 * step - terrain::HALF);
            let y = t.height(x, z);
            v.push(TVert { pos: [x, y, z], nrm: t.normal(x, z).to_array() });
        }
    }
    let mut idx = Vec::new();
    for j in 0..m - 1 {
        for i in 0..m - 1 {
            let a = j * m + i;
            idx.extend_from_slice(&[a, a + m, a + 1, a + 1, a + m, a + m + 1]);
        }
    }
    // a skirt hanging down from the edge, so no gap shows where the far ring meets it
    let mut v = v;
    let edge: Vec<u32> = (0..m - 1).map(|i| i).chain((0..m - 1).map(|j| j * m + m - 1)).chain((1..m).rev().map(|i| (m - 1) * m + i)).chain((1..m).rev().map(|j| j * m)).collect();
    for k in 0..edge.len() {
        let (a, b) = (edge[k], edge[(k + 1) % edge.len()]);
        let base = v.len() as u32;
        for &i in &[a, b] {
            let mut p = v[i as usize];
            v.push(p);
            p.pos[1] -= 9.0;
            v.push(p);
        }
        idx.extend_from_slice(&[base, base + 1, base + 2, base + 2, base + 1, base + 3]);
    }
    let core = (v, idx);
    // far ring: 64 m cells out to 7 km, meeting the detailed map exactly at its edge, skipping what the detailed map covers
    let fs = 64.0;
    let ext = 7168.0;
    let fm = (2.0 * ext / fs) as u32 + 1;
    let threads = 8;
    let rows: Vec<Vec<TVert>> = {
        let hs: Vec<_> = (0..threads)
            .map(|k| {
                move || {
                    let mut out = Vec::new();
                    for j in (k..fm as usize).step_by(threads) {
                        let mut row = Vec::with_capacity(fm as usize);
                        for i in 0..fm {
                            let (x, z) = (i as f32 * fs - ext, j as f32 * fs - ext);
                            let y = t.far_height(x, z);
                            row.push((j, TVert { pos: [x, y, z], nrm: [0.0, 1.0, 0.0] }));
                        }
                        out.push(row);
                    }
                    out
                }
            })
            .collect();
        let mut all: Vec<Vec<(usize, TVert)>> = terrain::par_map(hs).into_iter().flatten().collect();
        all.sort_by_key(|r| r[0].0);
        all.into_iter().map(|r| r.into_iter().map(|(_, v)| v).collect()).collect()
    };
    let mut fv: Vec<TVert> = rows.into_iter().flatten().collect();
    // normals from the neighbours
    for j in 0..fm as usize {
        for i in 0..fm as usize {
            let at = |a: usize, b: usize| fv[b.min(fm as usize - 1) * fm as usize + a.min(fm as usize - 1)].pos[1];
            let hx = at(i + 1, j) - at(i.saturating_sub(1), j);
            let hz = at(i, j + 1) - at(i, j.saturating_sub(1));
            let n = Vec3::new(-hx, 2.0 * fs, -hz).normalize();
            fv[j * fm as usize + i].nrm = n.to_array();
        }
    }
    // far vertices on the detailed map's edge drop a little, so the edge (and the skirt under it)
    // always covers the join
    for p in fv.iter_mut() {
        let on_edge = (p.pos[0].abs() - terrain::HALF).abs() < 1.0 && p.pos[2].abs() <= terrain::HALF + 1.0 || (p.pos[2].abs() - terrain::HALF).abs() < 1.0 && p.pos[0].abs() <= terrain::HALF + 1.0;
        if on_edge {
            p.pos[1] -= 7.0;
        }
    }
    let mut fi = Vec::new();
    let inner = terrain::HALF + 0.5;
    for j in 0..fm - 1 {
        for i in 0..fm - 1 {
            let x0 = i as f32 * fs - ext;
            let z0 = j as f32 * fs - ext;
            if x0 >= -inner && x0 + fs <= inner && z0 >= -inner && z0 + fs <= inner {
                continue;
            }
            let a = j * fm + i;
            fi.extend_from_slice(&[a, a + fm, a + 1, a + 1, a + fm, a + fm + 1]);
        }
    }
    (core, (fv, fi))
}

/// Rings round the camera, close together near it and far apart towards the horizon.
fn water_grid() -> (Vec<[f32; 2]>, Vec<u32>) {
    let mut v = Vec::new();
    for r in 0..WATER_RINGS {
        let rad = if r == 0 { 0.0 } else { 0.35 * ((1.052f32).powi(r as i32) - 1.0) / 0.052 };
        for s in 0..WATER_SEG {
            let a = s as f32 / WATER_SEG as f32 * std::f32::consts::TAU;
            v.push([rad * a.cos(), rad * a.sin()]);
        }
    }
    let mut idx = Vec::new();
    for r in 0..WATER_RINGS - 1 {
        for s in 0..WATER_SEG {
            let a = r * WATER_SEG + s;
            let b = r * WATER_SEG + (s + 1) % WATER_SEG;
            idx.extend_from_slice(&[a, a + WATER_SEG, b, b, a + WATER_SEG, b + WATER_SEG]);
        }
    }
    (v, idx)
}

/// Tiling fine wave detail: a sum of many little waves (integer wave numbers, so it tiles) with a
/// falling spectrum, like a small FFT ocean patch. rg = slope, b = height, a = foam lace. Mip-mapped.
fn detail_texture(s: usize) -> Vec<Vec<u8>> {
    let mut rng = 0x1234_5678u32;
    let mut rnd = || {
        rng ^= rng << 13;
        rng ^= rng >> 17;
        rng ^= rng << 5;
        (rng & 0xffffff) as f32 / 16_777_216.0
    };
    let mut waves = Vec::new();
    for _ in 0..72 {
        let (kx, kz) = loop {
            let kx = (rnd() * 25.0) as i32 - 12;
            let kz = (rnd() * 25.0) as i32 - 12;
            if kx != 0 || kz != 0 {
                break (kx, kz);
            }
        };
        let k = ((kx * kx + kz * kz) as f32).sqrt();
        waves.push((kx as f32, kz as f32, 1.0 / k.powf(1.6) * (0.6 + 0.8 * rnd()), rnd() * 6.283));
    }
    // foam lace: tiling cell edges
    let pts: Vec<Vec2> = (0..60).map(|_| Vec2::new(rnd(), rnd())).collect();
    let mut hx = vec![0.0f32; s * s];
    let mut hz = vec![0.0f32; s * s];
    let mut hh = vec![0.0f32; s * s];
    let mut lace = vec![0.0f32; s * s];
    for j in 0..s {
        for i in 0..s {
            let (u, v) = (i as f32 / s as f32, j as f32 / s as f32);
            let (mut h, mut dx, mut dz) = (0.0, 0.0, 0.0);
            for &(kx, kz, a, ph) in &waves {
                let th = std::f32::consts::TAU * (kx * u + kz * v) + ph;
                h += a * th.sin();
                dx += a * kx * th.cos();
                dz += a * kz * th.cos();
            }
            hh[j * s + i] = h;
            hx[j * s + i] = dx;
            hz[j * s + i] = dz;
            let p = Vec2::new(u, v);
            let (mut d1, mut d2) = (9.0f32, 9.0f32);
            for q in &pts {
                let mut d = p - *q;
                d.x -= d.x.round();
                d.y -= d.y.round();
                let l = d.length();
                if l < d1 {
                    d2 = d1;
                    d1 = l;
                } else if l < d2 {
                    d2 = l;
                }
            }
            lace[j * s + i] = (1.0 - ((d2 - d1) * 9.0).min(1.0)).powf(2.0);
        }
    }
    let norm = |v: &[f32]| v.iter().fold(0.0f32, |m, x| m.max(x.abs())).max(1e-6);
    let (mx, mz, mh) = (norm(&hx), norm(&hz), norm(&hh));
    let ms = mx.max(mz);
    let mut lvl0 = vec![0u8; s * s * 4];
    for k in 0..s * s {
        let e = |x: f32| ((x * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0) as u8;
        lvl0[k * 4] = e(hx[k] / ms);
        lvl0[k * 4 + 1] = e(hz[k] / ms);
        lvl0[k * 4 + 2] = e(hh[k] / mh);
        lvl0[k * 4 + 3] = e(lace[k] * 2.0 - 1.0);
    }
    let mut levels = vec![lvl0];
    let mut sz = s;
    while sz > 1 {
        let prev = levels.last().unwrap();
        let ns = sz / 2;
        let mut next = vec![0u8; ns * ns * 4];
        for j in 0..ns {
            for i in 0..ns {
                for c in 0..4 {
                    let at = |a: usize, b: usize| prev[(b * sz + a) * 4 + c] as u32;
                    next[(j * ns + i) * 4 + c] = ((at(2 * i, 2 * j) + at(2 * i + 1, 2 * j) + at(2 * i, 2 * j + 1) + at(2 * i + 1, 2 * j + 1)) / 4) as u8;
                }
            }
        }
        levels.push(next);
        sz = ns;
    }
    levels
}

/// The world matrix of the body and wheels, from the sim's state.
pub fn car_matrices(s: &crate::common::VehicleState) -> (Mat4, [Mat4; 4]) {
    let body = Mat4::from_rotation_translation(s.rot, s.pos);
    let mut w = [Mat4::IDENTITY; 4];
    for i in 0..4 {
        let wh = &s.wheels[i];
        w[i] = Mat4::from_translation(wh.pos) * Mat4::from_quat(s.rot) * Mat4::from_rotation_y(-wh.steer_angle) * Mat4::from_rotation_x(-wh.spin_angle);
    }
    (body, w)
}

#[allow(dead_code)]
fn unused(_: Quat, _: Vec4) {}
