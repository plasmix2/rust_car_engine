//! Renderer (wgpu). OWNER: render agent.
//!
//! Self-contained, asset-free: procedural car (from `CarDef`), procedural test world, sky, fog,
//! ACES tone mapping, contact shadow, skid marks and an SDF-font HUD.
use crate::quality::{Preset, Quality, Scaler};
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Quat, Vec3};
use std::sync::Arc;
use std::time::Instant;
use wgpu::util::DeviceExt;
use winit::window::Window;

use crate::car_def::CarDef;
use crate::common::VehicleState;

#[path = "render/geom.rs"]
mod geom;
#[path = "render/car.rs"]
pub mod car;
#[path = "render/hud.rs"]
pub mod hud;
#[path = "render/bridges.rs"]
mod bridges;
#[path = "render/nature.rs"]
mod nature;
#[path = "render/town.rs"]
mod town;
#[path = "render/garage.rs"]
pub mod garage;
#[path = "render/voidroad.rs"]
pub mod voidroad;
#[path = "render/perf.rs"]
pub mod perf;
#[path = "render/pics.rs"]
pub mod pics;
#[path = "render/truck.rs"]
mod truck;
#[path = "render/supercar.rs"]
mod supercar;
#[path = "render/boat.rs"]
mod boat;
#[path = "render/van.rs"]
mod van;
#[path = "render/door.rs"]
mod door;
pub use door::Panel;
#[path = "render/figure.rs"]
pub mod figure;
#[path = "render/van_shape.rs"]
mod van_shape;
#[path = "render/blast.rs"]
pub mod blast;
#[path = "render/ocean.rs"]
pub mod ocean;

use geom::{Instance, MeshBuilder, Vertex};

pub use nature::STYLE_NAMES;
pub use car::{driver_eye, hood_eye};

#[derive(Clone, Copy, Debug)]
pub struct Camera {
    pub eye: glam::Vec3,
    pub target: glam::Vec3,
    pub fov_y_deg: f32,
}

/// Towards the garage's ceiling lights (the shadows they cast fall a little behind and to the side).
const GARAGE_LIGHT: Vec3 = Vec3::new(0.18, 1.0, 0.26);

const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// ambient occlusion: how open (r) and how far away (g)
const AO_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rg16Float;
/// how dark the ambient occlusion makes the nooks (0 = off)
const AO_STRENGTH: f32 = 0.85;
/// Everything 3D renders to linear HDR; the post pass tone-maps it onto the window.
const HDR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// Half-width in metres of the near and far sun-shadow maps.
const SHADOW_R: [f32; 2] = [26.0, 150.0];
const MAX_BLOOM: usize = 6;
const HUD_MSAA: u32 = 4;
const MAX_DUST: usize = 2600;
/// Most puffs of a nuclear blast drawn at once.
const MAX_BLAST: usize = 4200;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Globals {
    view_proj: [[f32; 4]; 4],
    inv_view_proj: [[f32; 4]; 4],
    eye: [f32; 4],
    sun_dir: [f32; 4],
    sun_color: [f32; 4],
    car_color: [f32; 4],
    shadow_a: [f32; 4],
    shadow_b: [f32; 4],
    shadow_c: [f32; 4],
    screen: [f32; 4],
    amb_up: [f32; 4],
    amb_down: [f32; 4],
    csm: [[[f32; 4]; 4]; 2],
    wx: [f32; 4],
    patch_c: [f32; 4],
    lamp_p: [f32; 4],
    lamp_d: [f32; 4],
    mot: [f32; 4],
    /// shadow texel size, wide shadow filter, light shafts, speed blur
    qual: [f32; 4],
    /// plant view-distance multiplier, soft shadows, supersampling factor, bloom boost
    qual2: [f32; 4],
    /// sea level, 1 on coastal stages
    sea: [f32; 4],
    /// each window: crack origin (body space) and how cracked it is (>= 1 on a side or rear window = gone)
    glass: [[f32; 4]; car::GLASS_SLOTS],
    /// decals on our car, three rows each: centre (body space) and width; normal and picture
    /// layer (< 0: none); the picture's "right" along the panel
    decals: [[f32; 4]; DECALS * 3],
    /// towards a nuclear fireball from the camera; w: white-out
    blast_d: [f32; 4],
    /// the fireball's light here; w: unused
    blast_c: [f32; 4],
    /// the fireball's centre and radius
    blast_o: [f32; 4],
    /// the fireball's light 1 km off; w: how much distance haze to clear
    blast_l: [f32; 4],
    /// cutscene: lens fringing, film grain, warhead armed, fade to black
    cine: [f32; 4],
    /// the warp's middle on screen (uv), the hole's radius there (fraction of the screen's height), light bent
    warp_a: [f32; 4],
    /// the warp bubble's radius on screen, how hard it bends, the twist, the smear inwards
    warp_b: [f32; 4],
    /// tint colour, how much
    tint: [f32; 4],
    /// x: the picture drawn into the hole 0..1, y: ambient occlusion strength (0: off)
    warp_c: [f32; 4],
    /// x: FFT water on (0/1), y: wave size (wind), z: lakes on this stage
    water: [f32; 4],
    /// the car's wake in the water: x, z, age (s), strength; strength 0 = unused
    wake: [[f32; 4]; WAKES],
    /// the mirror camera (looking back from the driver's head), for mirror glass to look up
    mirror_vp: [[f32; 4]; 4],
    /// x: live mirrors on (0/1); yzw: the mirror camera's eye
    mirror: [f32; 4],
    /// the instrument panel: km/h, revs (0..1 of the red line), gear, unused
    dash: [f32; 4],
    /// x: graphics style (0: classic), yzw unused
    style: [f32; 4],
}

/// The live mirror view: one rear-facing camera shared by the door mirrors and the rear-view mirror.
const MIRROR_W: u32 = 512;
const MIRROR_H: u32 = 256;
const MIRROR_FOV: f32 = 62.0;

pub const WAKES: usize = 32;

/// Decals drawn on one car at a time.
pub const DECALS: usize = 8;
/// Pictures decals can use (layers of the decal texture), and their size.
pub const DECAL_LAYERS: u32 = 16;
pub const DECAL_PX: u32 = 256;

/// Everything the globals bind group needs besides the shadow map, kept so a bigger shadow map
/// can be made the first time a preset asks for it.
struct GlobalsRes {
    bgl: wgpu::BindGroupLayout,
    sky_view: wgpu::TextureView,
    sky_samp: wgpu::Sampler,
    cmp_samp: wgpu::Sampler,
    ground_view: wgpu::TextureView,
    base_view: wgpu::TextureView,
    rut_view: wgpu::TextureView,
    decal_view: wgpu::TextureView,
    ocean_disp: wgpu::TextureView,
    ocean_deriv: wgpu::TextureView,
    ocean_samp: wgpu::Sampler,
    /// what the mirror camera saw, and a blank stand-in for the mirror pass itself (it can't read
    /// the texture it is drawing into)
    mirror_view: wgpu::TextureView,
    mirror_blank: wgpu::TextureView,
}

impl GlobalsRes {
    fn bind_group(&self, device: &wgpu::Device, globals_buf: &wgpu::Buffer, shadow_all: &wgpu::TextureView, mirror: bool) -> wgpu::BindGroup {
        use wgpu::BindingResource as Res;
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("globals bg"),
            layout: &self.bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: globals_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: Res::TextureView(&self.sky_view) },
                wgpu::BindGroupEntry { binding: 2, resource: Res::Sampler(&self.sky_samp) },
                wgpu::BindGroupEntry { binding: 3, resource: Res::TextureView(shadow_all) },
                wgpu::BindGroupEntry { binding: 4, resource: Res::Sampler(&self.cmp_samp) },
                wgpu::BindGroupEntry { binding: 5, resource: Res::TextureView(&self.ground_view) },
                wgpu::BindGroupEntry { binding: 6, resource: Res::TextureView(&self.base_view) },
                wgpu::BindGroupEntry { binding: 7, resource: Res::TextureView(&self.rut_view) },
                wgpu::BindGroupEntry { binding: 8, resource: Res::TextureView(&self.decal_view) },
                wgpu::BindGroupEntry { binding: 9, resource: Res::TextureView(&self.ocean_disp) },
                wgpu::BindGroupEntry { binding: 10, resource: Res::TextureView(&self.ocean_deriv) },
                wgpu::BindGroupEntry { binding: 11, resource: Res::Sampler(&self.ocean_samp) },
                wgpu::BindGroupEntry { binding: 12, resource: Res::TextureView(if mirror { &self.mirror_view } else { &self.mirror_blank }) },
            ],
        })
    }
}

/// Two-cascade sun shadow map of `px` texels per side: the array view and one view per cascade.
fn make_shadow_tex(device: &wgpu::Device, px: u32) -> (wgpu::TextureView, [wgpu::TextureView; 2]) {
    let t = device.create_texture(&wgpu::TextureDescriptor { label: Some("sun shadow"), size: wgpu::Extent3d { width: px, height: px, depth_or_array_layers: 2 }, mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format: DEPTH_FORMAT, usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING, view_formats: &[] });
    let all = t.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() });
    let views = [0u32, 1].map(|i| t.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2), base_array_layer: i, array_layer_count: Some(1), ..Default::default() }));
    (all, views)
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct LightU {
    vp: [[f32; 4]; 4],
    time: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct DustVert {
    pos: [f32; 3],
    uva: [f32; 4],
}

#[derive(Clone, Copy)]
struct Dust {
    pos: Vec3,
    vel: Vec3,
    age: f32,
    life: f32,
    size: f32,
    alpha: f32,
    spin: f32,
    seed: f32,
}

struct SpeciesGpu {
    hi: GpuMesh,
    lo: Option<GpuMesh>,
    inst: wgpu::Buffer,
    chunks: Vec<(std::ops::Range<u32>, Vec3, f32)>,
    /// instances are shuffled within each chunk, so drawing only the first part thins it evenly
    thin: bool,
    lod_dist: f32,
    max_dist: f32,
    shadow_dist: f32,
}

/// Window-sized render targets; rebuilt on resize.
struct Targets {
    depth: wgpu::TextureView,
    /// ambient occlusion at half resolution: raw, then blurred (r: how open, g: distance)
    ao_raw: wgpu::TextureView,
    ao: wgpu::TextureView,
    /// the depth buffer, for the ambient occlusion pass
    bg_ao: wgpu::BindGroup,
    bg_ao_raw: wgpu::BindGroup,
    msaa_hdr: Option<wgpu::TextureView>,
    hdr: wgpu::TextureView,
    bloom: Vec<wgpu::TextureView>,
    bg_hdr: wgpu::BindGroup,
    bg_bloom: Vec<wgpu::BindGroup>,
    bg_post: wgpu::BindGroup,
    hud_msaa: wgpu::TextureView,
    hud_tex: wgpu::TextureView,
    bg_hud: wgpu::BindGroup,
}

struct GpuMesh {
    /// the parts of it that are the van's driver door and liftgate
    panels: Vec<door::PanelVerts>,
    vb: wgpu::Buffer,
    ib: wgpu::Buffer,
    n: u32,
}

/// Scene conditions, set by main before each `render`.
#[derive(Clone, Copy, Default)]
pub struct SceneFx {
    pub rain: f32,
    pub wet: f32,
    /// lightning flash brightness
    pub flash: f32,
    pub lights: bool,
    /// in-car camera
    pub inside: bool,
    pub cam_vel: Vec3,
    pub nuke: NukeFx,
    /// the check engine lamp on the dash, 0..1
    pub check_engine: f32,
}

/// A nuclear blast and its cutscene, for one frame. All zero = none.
#[derive(Clone, Copy, Default)]
pub struct NukeFx {
    /// the fireball: centre, radius, and its light 1 km away
    pub fire: Vec3,
    pub fire_r: f32,
    pub light_1km: Vec3,
    /// its light where the camera is
    pub light_here: Vec3,
    /// 0..1: blinding white
    pub whiteout: f32,
    /// colour fringing at the edges of the lens, film grain, fade to black
    pub fringe: f32,
    pub grain: f32,
    pub fade: f32,
    /// the warhead's lamp strobing
    pub armed: f32,
    /// how much distance haze to clear, so the cloud reads from far away
    pub haze_clear: f32,
    /// our own car is gone
    pub hide_car: bool,
    /// the picture bent round `fire`: the black hole's horizon radius (m) and how much light it bends 0..1
    pub hole_r: f32,
    pub lens: f32,
    /// the warp bubble: its radius (m) round `fire` and how hard its edge bends the picture
    pub bubble_r: f32,
    pub ripple: f32,
    /// the picture twisted round `fire` (radians at the middle), and smeared in towards it
    pub swirl: f32,
    pub pull_blur: f32,
    /// the whole picture drawn into the hole 0..1
    pub consume: f32,
    /// the whole picture tinted: colour to multiply by and how much
    pub tint: Vec3,
    pub tint_k: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct BlastVert {
    pos: [f32; 3],
    /// the puff's centre and radius
    ctr: [f32; 4],
    /// corner x, y, seed, glow
    uv: [f32; 4],
    alb: [f32; 4],
    /// emitted light, how open to the sky
    emit: [f32; 4],
    /// x: how many times longer than wide (1 = round)
    ext: [f32; 4],
}
const BLAST_ATTRS: [wgpu::VertexAttribute; 6] = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x4, 2 => Float32x4, 3 => Float32x4, 4 => Float32x4, 5 => Float32x4];

/// How broken one window is.
#[derive(Clone, Copy, Default)]
struct GlassState {
    /// 0 = whole; cracks spread as it rises; a side or rear window at 1 has burst
    crack: f32,
    /// where the cracks start, body space
    origin: Vec3,
    /// the hardest blow so far, which decides `origin`
    strongest: f32,
}

/// A flying piece of broken window.
struct Shard {
    pos: Vec3,
    vel: Vec3,
    rot: Quat,
    spin: Vec3,
    age: f32,
    size: f32,
}

/// Most other cars (ghost and other players) drawn at once.
pub const MAX_OTHERS: usize = 16;
/// Our car's instances: body, four wheels, steering wheel, four mud flaps. Other cars follow.
const CAR_INSTS: usize = 10;

/// Another player's car, drawn solid in their paint (with this car's shape for now).
#[derive(Clone, Copy, Debug)]
pub struct PlayerCar {
    pub pos: Vec3,
    pub rot: Quat,
    /// linear RGB
    pub color: [f32; 3],
    /// front wheel angle and wheel roll, radians
    pub steer: f32,
    pub spin: f32,
    pub brake: bool,
    pub reverse: bool,
    pub headlights: bool,
}

const MAX_STONES: usize = 300;
const MAX_SHARDS: usize = 240;
const RAIN_DROPS: u32 = 5000;
/// Tiles per side of the scrolling rut texture (covers 128 m).
const RUT_SLOTS: usize = 32;

pub struct Renderer {
    gpu_name: String,
    pub perf: perf::Perf,
    /// the game's own work before this frame's drawing, milliseconds
    pub game_ms: f32,
    pub fx: SceneFx,
    /// a nuclear blast's puffs this frame (see `blast::puffs`)
    pub blast: Vec<blast::Puff>,
    blast_vb: wgpu::Buffer,
    /// Other cars to draw, see-through: the best-lap ghost and other players.
    pub others: Vec<(Vec3, Quat)>,
    /// Other players' cars, drawn solid.
    pub players: Vec<PlayerCar>,
    /// crash damage: how much (0..1) and where the worst hit was (angle round the car, 0 = front)
    pub damage: [f32; 2],
    _window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    srgb: bool,
    minimized: bool,
    targets: Targets,
    bloom_bgl: wgpu::BindGroupLayout,
    post_bgl: wgpu::BindGroupLayout,
    /// the depth buffer as the ambient occlusion pass reads it: plain, multisampled
    ao_bgls: [wgpu::BindGroupLayout; 2],
    lin_clamp: wgpu::Sampler,

    globals_buf: wgpu::Buffer,
    globals_res: GlobalsRes,
    /// one per shadow map size in `shadow_sizes`, made on demand
    bind_groups: Vec<wgpu::BindGroup>,
    /// the mirror pass: its own globals (the mirror camera), drawn into mirror_view / mirror_depth
    mirror_bgs: Vec<wgpu::BindGroup>,
    mirror_globals_buf: wgpu::Buffer,
    mirror_view: wgpu::TextureView,
    mirror_depth: wgpu::TextureView,
    shadow_sizes: Vec<u32>,
    hud_bind: wgpu::BindGroup,
    atlas_tex: wgpu::Texture,
    p_comp: wgpu::RenderPipeline,
    glass: GpuMesh,
    interior: GpuMesh,
    lightpod: GpuMesh,
    /// cabin seen from outside (the full interior is only drawn from the driver's seat)
    interior_lite: GpuMesh,
    /// one mud flap, drawn at each hinge
    flap: GpuMesh,
    flaps: Vec<car::Flap>,
    /// swing of each flap: angle (rad, + = bottom swung back) and its rate
    flap_swing: [(f32, f32); 4],
    prev_vel: Vec3,
    /// 0..1 how wet the car's paint is (rain, spray, puddles, mud)
    pub car_wet: f32,
    steering: GpuMesh,
    /// lighter copies of the car, heaviest first (empty when the car is light as it is)
    car_lods: Vec<CarLodGpu>,
    car_def: CarDef,
    p_sh_mesh: wgpu::RenderPipeline,
    p_sh_plant: wgpu::RenderPipeline,
    p_first: wgpu::RenderPipeline,
    p_down: wgpu::RenderPipeline,
    p_up: wgpu::RenderPipeline,
    p_post: wgpu::RenderPipeline,
    /// ambient occlusion from a plain / a multisampled depth buffer, and its blur
    p_ao: [wgpu::RenderPipeline; 2],
    p_ao_blur: wgpu::RenderPipeline,
    p_hud: wgpu::RenderPipeline,
    scene_layout: wgpu::PipelineLayout,
    scene_module: wgpu::ShaderModule,
    pipes: Vec<ScenePipes>,
    preset: Preset,
    quality: Quality,
    scaler: Scaler,
    scale: f32,
    shadow_px_idx: usize,

    body: GpuMesh,
    wheel: GpuMesh,
    post: GpuMesh,
    /// the person on foot: the skin, rewritten as it moves, and the rigid pieces
    figure: figure::Figure,
    fig_skin: GpuMesh,
    fig_parts: Vec<GpuMesh>,
    fig_lite: Vec<GpuMesh>,
    fig_inst: wgpu::Buffer,
    fig_verts: Vec<Vertex>,
    /// Theo is at the wheel this frame
    driving: bool,
    /// this car's steering wheel: rim radius and depth (m)
    wheel_rim: (f32, f32),
    /// the gear he last saw, and when it changed
    shift: (i8, f32),
    /// set while he is getting in or out by the driver's door
    pub climb: Option<figure::Climb>,
    /// set to draw the walking character
    pub walker: Option<figure::Pose>,
    doors_open: (f32, f32),
    gate: GpuMesh,
    /// bridges and rivers, in world space
    structures: GpuMesh,
    world_inst: (wgpu::Buffer, u32),
    terrain: GpuMesh,
    terrain_lods: Vec<std::ops::Range<u32>>,
    terrain_chunks: Vec<(i32, Vec3, f32)>,
    plants: Vec<SpeciesGpu>,
    skies: Vec<nature::Sky>,
    tod: usize,
    /// graphics style (`nature::STYLE_NAMES`)
    style: usize,
    sky_tex: wgpu::Texture,
    rut_tex: wgpu::Texture,
    rut_owner: Vec<(i32, i32)>,
    patch: GpuMesh,
    front_z: f32,
    sun: Vec3,
    shadow_views: Vec<[wgpu::TextureView; 2]>,
    light_bufs: [wgpu::Buffer; 2],
    light_bgs: [wgpu::BindGroup; 2],
    dust_vb: wgpu::Buffer,
    dust: Vec<Dust>,
    /// flying stones: position, velocity, size, age
    stones: Vec<(Vec3, Vec3, f32, f32)>,
    stone: GpuMesh,
    stone_inst: wgpu::Buffer,
    /// windows of this car (None where it has none), and how each is broken
    panes: [Option<car::Pane>; car::GLASS_SLOTS],
    glass_state: [GlassState; car::GLASS_SLOTS],
    shard: GpuMesh,
    shard_inst: wgpu::Buffer,
    shards: Vec<Shard>,
    ground_y: f32,
    dust_acc: f32,
    /// Approximate brake rotor heat, accumulated from braking work and speed-dependent cooling.
    brake_heat: f32,
    /// 0..1 how much mud is caked on the car
    pub car_mud: f32,
    /// 1 when the stage is under snow
    snow: f32,
    /// 1 on the grey test plate
    plain: f32,
    /// 1 on a stage by the sea
    sea: f32,
    ocean: ocean::Ocean,
    /// this stage has water (sea, rivers or lakes) for the ocean to drive
    has_water: bool,
    /// the car's wake: (x, z, age s, strength)
    wakes: Vec<[f32; 4]>,
    wake_acc: f32,
    /// water surface level under each wheel (NEG_INFINITY: dry), set by the game each frame
    pub wheel_water: [f32; 4],
    ocean_t: f32,
    /// half the width of the map and its grid spacing, for the shaders
    grid: (f32, f32),
    rng: u32,
    car_inst: wgpu::Buffer,
    /// other players: MAX_OTHERS bodies, then 4 wheels each
    player_inst: wgpu::Buffer,
    posts: (wgpu::Buffer, u32),
    gates: (wgpu::Buffer, u32),
    hud_vb: wgpu::Buffer,
    hud_cap: usize,


    hud: hud::Hud,
    tire_r: f32,
    tire_w: f32,
    cg_height: f32,
    body_size: [f32; 3],
    body_zc: f32,
    car_color: [f32; 3],
    start: Instant,
    last_frame: Instant,
    /// when a frame last reached the window (see `render`)
    last_present: Instant,
    fps: f32,
    last_dt: f32,
    /// the garage room, its props, and the one instance that draws them
    garage_shell: GpuMesh,
    garage_props: GpuMesh,
    garage_inst: wgpu::Buffer,
    garage: bool,
    /// the road through the void, while we are out there (the world is not drawn then)
    void_road: Option<GpuMesh>,
    /// drawing a car picture: no menus or HUD on top
    no_hud: bool,
    decal_tex: wgpu::Texture,
    /// the painted triangles of our car's body (body space), for sticking decals on
    body_tris: Vec<[Vec3; 3]>,
    decal_rows: [[f32; 4]; DECALS * 3],
    /// stage pictures, car pictures and decal icons for the menus (see `pics`)
    pics_tex: wgpu::Texture,
    /// frosted blur of the scene behind menus: current amount and where it is heading (0..1)
    ui_blur: [f32; 2],
}


struct ScenePipes {
    samples: u32,
    sky: wgpu::RenderPipeline,
    terrain: wgpu::RenderPipeline,
    terrain_far: wgpu::RenderPipeline,
    plant: wgpu::RenderPipeline,
    dust: wgpu::RenderPipeline,
    blast: wgpu::RenderPipeline,
    patch: wgpu::RenderPipeline,
    rain: wgpu::RenderPipeline,
    glass: wgpu::RenderPipeline,
    ghost: wgpu::RenderPipeline,
    mesh: wgpu::RenderPipeline,
}

/// The 3D scene pipelines for one MSAA sample count (built on demand, since changing quality can change it).
fn build_scene_pipes(device: &wgpu::Device, layout: &wgpu::PipelineLayout, scene: &wgpu::ShaderModule, samples: u32) -> ScenePipes {
    let mk = |label: &str, vs: &str, fs: &str, bufs: &[wgpu::VertexBufferLayout], cmp: wgpu::CompareFunction, depth_write: bool, blend: bool, cull: bool| {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(layout),
            vertex: wgpu::VertexState { module: scene, entry_point: Some(vs), compilation_options: Default::default(), buffers: bufs },
            fragment: Some(wgpu::FragmentState {
                module: scene,
                entry_point: Some(fs),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format: HDR, blend: if blend { Some(wgpu::BlendState::ALPHA_BLENDING) } else { None }, write_mask: wgpu::ColorWrites::ALL })],
            }),
            primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleList, cull_mode: if cull { Some(wgpu::Face::Back) } else { None }, ..Default::default() },
            depth_stencil: Some(wgpu::DepthStencilState { format: DEPTH_FORMAT, depth_write_enabled: depth_write, depth_compare: cmp, stencil: Default::default(), bias: Default::default() }),
            multisample: wgpu::MultisampleState { count: samples, mask: !0, alpha_to_coverage_enabled: false },
            multiview: None,
            cache: None,
        })
    };
    use wgpu::CompareFunction::GreaterEqual;
    // premultiplied alpha: smoke covers what is behind it, fire and glow add to it
    let pre = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha, operation: wgpu::BlendOperation::Add };
    let blast_bufs = [wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<BlastVert>() as u64, step_mode: wgpu::VertexStepMode::Vertex, attributes: &BLAST_ATTRS }];
    let blast = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("blast"),
        layout: Some(layout),
        vertex: wgpu::VertexState { module: scene, entry_point: Some("vs_blast"), compilation_options: Default::default(), buffers: &blast_bufs },
        fragment: Some(wgpu::FragmentState {
            module: scene,
            entry_point: Some("fs_blast"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState { format: HDR, blend: Some(wgpu::BlendState { color: pre, alpha: pre }), write_mask: wgpu::ColorWrites::ALL })],
        }),
        primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleList, cull_mode: None, ..Default::default() },
        depth_stencil: Some(wgpu::DepthStencilState { format: DEPTH_FORMAT, depth_write_enabled: false, depth_compare: GreaterEqual, stencil: Default::default(), bias: Default::default() }),
        multisample: wgpu::MultisampleState { count: samples, mask: !0, alpha_to_coverage_enabled: false },
        multiview: None,
        cache: None,
    });
    let mesh_bufs = [
        wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<Vertex>() as u64, step_mode: wgpu::VertexStepMode::Vertex, attributes: &MESH_ATTRS },
        wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<Instance>() as u64, step_mode: wgpu::VertexStepMode::Instance, attributes: &INST_ATTRS },
    ];
    let terrain_bufs = [wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<nature::TerrainVert>() as u64, step_mode: wgpu::VertexStepMode::Vertex, attributes: &TERRAIN_ATTRS }];
    let plant_bufs = [
        wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<Vertex>() as u64, step_mode: wgpu::VertexStepMode::Vertex, attributes: &MESH_ATTRS },
        wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<nature::PlantInst>() as u64, step_mode: wgpu::VertexStepMode::Instance, attributes: &PLANT_ATTRS },
    ];
    let dust_bufs = [wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<DustVert>() as u64, step_mode: wgpu::VertexStepMode::Vertex, attributes: &DUST_ATTRS }];
    let patch_bufs = [wgpu::VertexBufferLayout { array_stride: 12, step_mode: wgpu::VertexStepMode::Vertex, attributes: &wgpu::vertex_attr_array![0 => Float32x3] }];
    ScenePipes {
        samples,
        sky: mk("sky", "vs_sky", "fs_sky", &[], GreaterEqual, false, false, false),
        terrain: mk("terrain", "vs_terrain", "fs_terrain", &terrain_bufs, GreaterEqual, true, false, false),
        terrain_far: mk("terrain far", "vs_terrain", "fs_patch", &terrain_bufs, GreaterEqual, true, false, false),
        plant: mk("plant", "vs_plant", "fs_plant", &plant_bufs, GreaterEqual, true, false, false),
        dust: mk("dust", "vs_dust", "fs_dust", &dust_bufs, GreaterEqual, false, true, false),
        blast,
        patch: mk("patch", "vs_patch", "fs_patch", &patch_bufs, GreaterEqual, true, false, false),
        rain: mk("rain", "vs_rain", "fs_rain", &[], GreaterEqual, false, true, false),
        glass: mk("glass", "vs_mesh", "fs_mesh", &mesh_bufs, GreaterEqual, true, true, true),
        ghost: mk("ghost", "vs_mesh", "fs_ghost", &mesh_bufs, GreaterEqual, false, true, true),
        mesh: mk("mesh", "vs_mesh", "fs_mesh", &mesh_bufs, GreaterEqual, true, false, true),
    }
}

/// Right-handed, reverse-Z (near -> 1, infinity -> 0), wgpu clip space.
fn proj_infinite_reverse(fov_y: f32, aspect: f32, near: f32) -> Mat4 {
    let f = 1.0 / (fov_y * 0.5).tan();
    Mat4::from_cols_array(&[f / aspect, 0.0, 0.0, 0.0, 0.0, f, 0.0, 0.0, 0.0, 0.0, 0.0, -1.0, 0.0, 0.0, near, 0.0])
}

fn look_at(eye: Vec3, target: Vec3) -> Mat4 {
    let f = (target - eye).try_normalize().unwrap_or(-Vec3::Z);
    let mut s = f.cross(Vec3::Y);
    if s.length_squared() < 1e-8 {
        s = Vec3::X;
    }
    let s = s.normalize();
    let u = s.cross(f);
    Mat4::from_cols_array(&[s.x, u.x, -f.x, 0.0, s.y, u.y, -f.y, 0.0, s.z, u.z, -f.z, 0.0, -s.dot(eye), -u.dot(eye), f.dot(eye), 1.0])
}

/// Columns: right*tan*aspect, up*tan, forward — used by the sky shader to build view rays.
fn sky_basis(cam: &Camera, aspect: f32) -> Mat4 {
    let f = (cam.target - cam.eye).try_normalize().unwrap_or(-Vec3::Z);
    let mut r = f.cross(Vec3::Y);
    if r.length_squared() < 1e-8 {
        r = Vec3::X;
    }
    let r = r.normalize();
    let u = r.cross(f);
    let t = (cam.fov_y_deg.to_radians() * 0.5).tan();
    Mat4::from_cols((r * t * aspect).extend(0.0), (u * t).extend(0.0), f.extend(0.0), glam::Vec4::ZERO)
}

/// Where a steering wheel is held: the radius of the middle of its rim, and how far the rim
/// stands towards the driver from the hub.
fn rim(wheel: &MeshBuilder) -> (f32, f32) {
    let reach = |v: &Vertex| v.pos[0].hypot(v.pos[1]);
    let most = wheel.verts.iter().map(reach).fold(0.0, f32::max);
    let outer: Vec<f32> = wheel.verts.iter().filter(|v| reach(v) > most - 0.025).map(|v| v.pos[2]).collect();
    let depth = outer.iter().sum::<f32>() / outer.len().max(1) as f32;
    (most.clamp(0.14, 0.24) - 0.017, depth.clamp(-0.08, 0.08))
}

/// A mesh of the player's own car: on the van, with the driver door cut out so that it can swing.
fn car_mesh(device: &wgpu::Device, def: &CarDef, mut mb: MeshBuilder, label: &str) -> GpuMesh {
    let mut panels = Vec::new();
    if def.body.style == crate::car_def::BodyStyle::Van {
        let at = van::door_place(def);
        panels.extend([door::Panel::Door, door::Panel::Gate].into_iter().filter_map(|p| door::cut(&mut mb, p, at)));
    }
    let usage = wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST;
    let vb = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some(label), contents: bytemuck::cast_slice(&mb.verts), usage });
    GpuMesh { vb, panels, ..mesh_to_gpu(device, &MeshBuilder { verts: Vec::new(), idx: mb.idx }, label) }
}

fn mesh_to_gpu(device: &wgpu::Device, mb: &MeshBuilder, label: &str) -> GpuMesh {
    GpuMesh {
        panels: Vec::new(),
        vb: device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some(label), contents: bytemuck::cast_slice(&mb.verts), usage: wgpu::BufferUsages::VERTEX }),
        ib: device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some(label), contents: bytemuck::cast_slice(&mb.idx), usage: wgpu::BufferUsages::INDEX }),
        n: mb.idx.len() as u32,
    }
}

/// A lighter copy of the car on the GPU (see `car::build_lods`).
struct CarLodGpu {
    body: GpuMesh,
    interior: GpuMesh,
    interior_lite: GpuMesh,
    steering: GpuMesh,
    wheel: GpuMesh,
}
fn car_lods_to_gpu(device: &wgpu::Device, def: &CarDef) -> Vec<CarLodGpu> {
    car::build_lods(def)
        .into_iter()
        .map(|l| CarLodGpu {
            body: car_mesh(device, def, l.body, "body lod"),
            interior: car_mesh(device, def, l.interior, "interior lod"),
            interior_lite: car_mesh(device, def, l.interior_lite, "interior lite lod"),
            steering: mesh_to_gpu(device, &l.steering, "steering lod"),
            wheel: mesh_to_gpu(device, &l.wheel, "wheel lod"),
        })
        .collect()
}
/// How much lighter than the full car (0) to draw one `dist` metres away.
fn car_lod(preset_lod: usize, dist: f32) -> usize {
    preset_lod.max(if dist > 30.0 { 2 } else if dist > 12.0 { 1 } else { 0 })
}

/// The painted triangles of a body mesh.
fn paint_tris(mb: &MeshBuilder) -> Vec<[Vec3; 3]> {
    mb.idx
        .chunks_exact(3)
        .filter(|t| t.iter().all(|&i| {
            let m = mb.verts[i as usize].col[3];
            m < 0.5 || (m > 7.5 && m < 8.5)
        }))
        .map(|t| [0, 1, 2].map(|k| Vec3::from(mb.verts[t[k] as usize].pos)))
        .collect()
}

fn inst_buf(device: &wgpu::Device, v: &[Instance], label: &str) -> (wgpu::Buffer, u32) {
    let data: &[Instance] = if v.is_empty() { &[Instance::new(Mat4::ZERO, [0.0; 4])] } else { v };
    (device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some(label), contents: bytemuck::cast_slice(data), usage: wgpu::BufferUsages::VERTEX }), v.len() as u32)
}

const MESH_ATTRS: [wgpu::VertexAttribute; 3] = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x4];
const INST_ATTRS: [wgpu::VertexAttribute; 5] = wgpu::vertex_attr_array![3 => Float32x4, 4 => Float32x4, 5 => Float32x4, 6 => Float32x4, 7 => Float32x4];
const TERRAIN_ATTRS: [wgpu::VertexAttribute; 2] = wgpu::vertex_attr_array![0 => Float32x3, 1 => Snorm16x2];
const PLANT_ATTRS: [wgpu::VertexAttribute; 2] = wgpu::vertex_attr_array![3 => Float32x4, 4 => Float32x4];
const DUST_ATTRS: [wgpu::VertexAttribute; 2] = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x4];
const HUD_ATTRS: [wgpu::VertexAttribute; 4] = wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Unorm8x4, 3 => Float32];

/// 0 = software, 1 = integrated or unknown, 2 = discrete; set when the adapter is picked.
static GPU_CLASS: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(2);

/// The preset a fresh install should start on for the GPU in use: laptops with integrated
/// graphics (thin ultrabooks) get Performance, software rendering gets Potato.
pub fn suggested_preset() -> Preset {
    match GPU_CLASS.load(std::sync::atomic::Ordering::Relaxed) {
        0 => Preset::Potato,
        1 => Preset::Performance,
        _ => Preset::default_for_build(),
    }
}

impl Renderer {
    pub fn new(window: Arc<Window>, car: &CarDef, world: &crate::world::World) -> Self {
        // Vulkan where there is a real GPU for it, otherwise OpenGL (old PCs often only have GL).
        // WGPU_BACKEND=gl or =vulkan forces one.
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor::from_env_or_default());
        let surface = instance.create_surface(window.clone()).expect("create surface");
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
        }))
        .expect("no suitable GPU adapter");
        let info = adapter.get_info();
        eprintln!("[apex] GPU: {} ({:?}, {:?})", info.name, info.backend, info.device_type);
        #[cfg(not(test))]
        if let Ok(exe) = std::env::current_exe() {
            use std::io::Write;
            if let Ok(mut f) = std::fs::OpenOptions::new().append(true).open(exe.with_file_name("apex_log.txt")) {
                let _ = writeln!(f, "GPU: {} ({:?}, {:?}), driver {} {}", info.name, info.backend, info.device_type, info.driver, info.driver_info);
            }
        }
        GPU_CLASS.store(match info.device_type { wgpu::DeviceType::DiscreteGpu => 2, wgpu::DeviceType::Cpu => 0, _ => 1 }, std::sync::atomic::Ordering::Relaxed);
        // older GPUs (OpenGL 3.3 / GLES 3) cannot meet the default limits; ask for what they have
        let limits = if adapter.get_downlevel_capabilities().is_webgpu_compliant() {
            wgpu::Limits::default().using_resolution(adapter.limits())
        } else {
            wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits())
        };
        let (device, queue) = pollster::block_on(adapter.request_device(
            &wgpu::DeviceDescriptor {
                label: Some("apex device"),
                // only to time the passes for the F3 readout
                required_features: adapter.features() & wgpu::Features::TIMESTAMP_QUERY,
                required_limits: limits,
                memory_hints: wgpu::MemoryHints::Performance,
            },
            None,
        ))
        .expect("request device");
        device.on_uncaptured_error(Box::new(|e| eprintln!("[wgpu error] {e}")));

        let caps = surface.get_capabilities(&adapter);
        let format = caps.formats.iter().copied().find(|f| f.is_srgb()).unwrap_or(caps.formats[0]);
        let size = window.inner_size();
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: size.width.max(1),
            height: size.height.max(1),
            present_mode: wgpu::PresentMode::Fifo,
            desired_maximum_frame_latency: 2,
            alpha_mode: caps.alpha_modes[0],
            view_formats: vec![],
        };
        surface.configure(&device, &config);

        // ---- bind groups / layouts
        let globals_buf = device.create_buffer(&wgpu::BufferDescriptor { label: Some("globals"), size: std::mem::size_of::<Globals>() as u64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let tods = nature::tods();
        let styles = nature::styles();
        let sun = tods[0].sun;
        let vf = wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT;
        let fr = wgpu::ShaderStages::FRAGMENT;
        let uni = wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None };
        let tex2d = wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false };
        let ent = |binding: u32, visibility: wgpu::ShaderStages, ty: wgpu::BindingType| wgpu::BindGroupLayoutEntry { binding, visibility, ty, count: None };
        let filt = wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering);
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("globals bgl"),
            entries: &[
                ent(0, vf, uni),
                ent(1, vf, tex2d),
                ent(2, vf, filt),
                ent(3, vf, wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Depth, view_dimension: wgpu::TextureViewDimension::D2Array, multisampled: false }),
                ent(4, vf, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison)),
                ent(5, fr, tex2d),
                ent(6, vf, wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: false }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }),
                ent(7, vf, tex2d),
                ent(8, fr, wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2Array, multisampled: false }),
                ent(9, vf, wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2Array, multisampled: false }),
                ent(10, fr, wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2Array, multisampled: false }),
                ent(11, vf, filt),
                ent(12, fr, tex2d),
            ],
        });
        let tex = |label: &str, w: u32, h: u32, format: wgpu::TextureFormat, data: &[u8]| {
            device
                .create_texture_with_data(
                    &queue,
                    &wgpu::TextureDescriptor { label: Some(label), size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 }, mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format, usage: wgpu::TextureUsages::TEXTURE_BINDING, view_formats: &[] },
                    wgpu::util::TextureDataOrder::LayerMajor,
                    data,
                )
                .create_view(&Default::default())
        };
        let blank = |label: &str, w: u32, h: u32, format: wgpu::TextureFormat| {
            device.create_texture(&wgpu::TextureDescriptor { label: Some(label), size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 }, mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format, usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST, view_formats: &[] })
        };
        let sky_tex = blank("sky table", nature::SKY_W, nature::SKY_H, HDR);
        let sky_view = sky_tex.create_view(&Default::default());
        let rut_px = (RUT_SLOTS * crate::deform::TILE) as u32;
        let rut_tex = blank("ruts", rut_px, rut_px, wgpu::TextureFormat::Rg16Float);
        let rut_view = rut_tex.create_view(&Default::default());
        let gn = world.grid_n() as u32;
        let base_view = tex("base height", gn, gn, wgpu::TextureFormat::R32Float, bytemuck::cast_slice(world.height_grid()));
        let ground_view = tex("ground map", gn, gn, wgpu::TextureFormat::Rgba8Unorm, &nature::build_ground_map(world, sun));
        // the two common sizes exist up front so quality can change without rebuilding anything big;
        // Ultra's 4096 map is made the first time it is picked
        let (shadow_all, shadow_v0) = make_shadow_tex(&device, 1024);
        let (shadow_all2, shadow_v1) = make_shadow_tex(&device, 2048);
        let shadow_views = vec![shadow_v0, shadow_v1];
        let linear = wgpu::FilterMode::Linear;
        let sky_samp = device.create_sampler(&wgpu::SamplerDescriptor { mag_filter: linear, min_filter: linear, address_mode_u: wgpu::AddressMode::Repeat, address_mode_v: wgpu::AddressMode::Repeat, ..Default::default() });
        let cmp_samp = device.create_sampler(&wgpu::SamplerDescriptor { mag_filter: linear, min_filter: linear, compare: Some(wgpu::CompareFunction::LessEqual), ..Default::default() });
        let lin_clamp = device.create_sampler(&wgpu::SamplerDescriptor { mag_filter: linear, min_filter: linear, ..Default::default() });
        let decal_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("decals"),
            size: wgpu::Extent3d { width: DECAL_PX, height: DECAL_PX, depth_or_array_layers: DECAL_LAYERS },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let decal_view = decal_tex.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() });
        let ocean = ocean::Ocean::new(&device, &queue);
        let ocean_samp = device.create_sampler(&wgpu::SamplerDescriptor { label: Some("ocean sampler"), address_mode_u: wgpu::AddressMode::Repeat, address_mode_v: wgpu::AddressMode::Repeat, mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, mipmap_filter: wgpu::FilterMode::Linear, anisotropy_clamp: 8, ..Default::default() });
        let mirror_tex = |label: &str, format: wgpu::TextureFormat, (w, h): (u32, u32)| {
            device.create_texture(&wgpu::TextureDescriptor { label: Some(label), size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 }, mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format, usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING, view_formats: &[] }).create_view(&Default::default())
        };
        let mirror_view = mirror_tex("mirror view", HDR, (MIRROR_W, MIRROR_H));
        let mirror_depth = mirror_tex("mirror depth", DEPTH_FORMAT, (MIRROR_W, MIRROR_H));
        let mirror_blank = mirror_tex("mirror blank", HDR, (1, 1));
        let mirror_globals_buf = device.create_buffer(&wgpu::BufferDescriptor { label: Some("mirror globals"), size: std::mem::size_of::<Globals>() as u64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let globals_res = GlobalsRes { bgl, sky_view, sky_samp, cmp_samp, ground_view, base_view, rut_view, decal_view, ocean_disp: ocean.read_v.clone(), ocean_deriv: ocean.deriv_v.clone(), ocean_samp, mirror_view: mirror_view.clone(), mirror_blank };
        let bind_groups = vec![globals_res.bind_group(&device, &globals_buf, &shadow_all, true), globals_res.bind_group(&device, &globals_buf, &shadow_all2, true)];
        let mirror_bgs = vec![globals_res.bind_group(&device, &mirror_globals_buf, &shadow_all, false), globals_res.bind_group(&device, &mirror_globals_buf, &shadow_all2, false)];
        let bgl = &globals_res.bgl;
        let light_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("light bgl"), entries: &[ent(0, wgpu::ShaderStages::VERTEX, uni)] });
        let light_bufs = [0, 1].map(|_| device.create_buffer(&wgpu::BufferDescriptor { label: Some("light"), size: std::mem::size_of::<LightU>() as u64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false }));
        let light_bgs = [0, 1].map(|i: usize| device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("light bg"), layout: &light_bgl, entries: &[wgpu::BindGroupEntry { binding: 0, resource: light_bufs[i].as_entire_binding() }] }));
        let bloom_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("bloom bgl"), entries: &[ent(0, fr, tex2d), ent(1, fr, filt)] });
        let post_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("post bgl"), entries: &[ent(0, fr, tex2d), ent(1, fr, tex2d), ent(2, fr, filt), ent(3, fr, tex2d)] });
        let ao_bgls = [false, true].map(|multisampled| {
            let ty = wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Depth, view_dimension: wgpu::TextureViewDimension::D2, multisampled };
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("ao bgl"), entries: &[ent(0, fr, ty)] })
        });
        let preset = Preset::default_for_build();
        let quality = preset.settings_for(config.width, config.height);
        let scaler = Scaler::new(&quality);
        let scale = scaler.scale(&quality);
        let targets = Self::make_targets(&device, &config, &bloom_bgl, &post_bgl, &ao_bgls, &lin_clamp, scale, &quality, preset.limits().1);

        let hud_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("hud bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry { binding: 0, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }, count: None },
                wgpu::BindGroupLayoutEntry { binding: 1, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
                wgpu::BindGroupLayoutEntry { binding: 2, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }, count: None },
            ],
        });

        // ---- stage pictures for the menus
        let pics_tex = device.create_texture_with_data(
            &queue,
            &wgpu::TextureDescriptor {
                label: Some("stage pictures"),
                size: wgpu::Extent3d { width: pics::ATLAS_W, height: pics::ATLAS_H, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            &pics::build_atlas(),
        );

        // ---- font atlas
        let atlas = hud::build_atlas();
        let atlas_tex = device.create_texture_with_data(
            &queue,
            &wgpu::TextureDescriptor {
                label: Some("glyph atlas"),
                size: wgpu::Extent3d { width: hud::ATLAS_W, height: hud::ATLAS_H, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::R8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            &atlas.pixels,
        );
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor { mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, address_mode_u: wgpu::AddressMode::ClampToEdge, address_mode_v: wgpu::AddressMode::ClampToEdge, ..Default::default() });
        let hud_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("hud bg"),
            layout: &hud_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&atlas_tex.create_view(&Default::default())) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&sampler) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&pics_tex.create_view(&Default::default())) },
            ],
        });

        // ---- just enough to draw the loading screen, so the slow steps below can show progress
        let common = include_str!("render/common.wgsl");
        let hud_src = format!("{}\n{}", common, include_str!("render/hud.wgsl"));
        let hud_sm = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("hud"), source: wgpu::ShaderSource::Wgsl(hud_src.into()) });
        let hud_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("hud layout"), bind_group_layouts: &[bgl, &hud_bgl], push_constant_ranges: &[] });
        let hud_bufs = [wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<hud::HudVert>() as u64, step_mode: wgpu::VertexStepMode::Vertex, attributes: &HUD_ATTRS }];
        let bloom_sm = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("bloom"), source: wgpu::ShaderSource::Wgsl(include_str!("render/bloom.wgsl").into()) });
        let bloom_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("bloom layout"), bind_group_layouts: &[&bloom_bgl], push_constant_ranges: &[] });
        let mk2 = |label: &str, layout: &wgpu::PipelineLayout, sm: &wgpu::ShaderModule, vs: &str, fs: &str, bufs: &[wgpu::VertexBufferLayout], fmt: wgpu::TextureFormat, samples: u32, blend: Option<wgpu::BlendState>| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(layout),
                vertex: wgpu::VertexState { module: sm, entry_point: Some(vs), compilation_options: Default::default(), buffers: bufs },
                fragment: Some(wgpu::FragmentState { module: sm, entry_point: Some(fs), compilation_options: Default::default(), targets: &[Some(wgpu::ColorTargetState { format: fmt, blend, write_mask: wgpu::ColorWrites::ALL })] }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState { count: samples, ..Default::default() },
                multiview: None,
                cache: None,
            })
        };
        let premul = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha, operation: wgpu::BlendOperation::Add };
        let p_hud = mk2("hud", &hud_layout, &hud_sm, "vs_hud", "fs_hud", &hud_bufs, format, HUD_MSAA, Some(wgpu::BlendState { color: premul, alpha: premul }));
        let p_comp = mk2("hud composite", &bloom_layout, &bloom_sm, "vs", "fs_copy", &[], format, 1, Some(wgpu::BlendState { color: premul, alpha: premul }));
        let hud_cap = 400_000;
        let hud_vb = device.create_buffer(&wgpu::BufferDescriptor { label: Some("hud vb"), size: (hud_cap * std::mem::size_of::<hud::HudVert>()) as u64, usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let srgb = format.is_srgb();
        let mut lb = hud::HudBuilder::new(&atlas);
        let load_start = Instant::now();
        let mut loading = |step: &str, frac: f32| {
            let (w, h) = (config.width as f32, config.height as f32);
            lb.clear();
            hud::draw_loading(&mut lb, w, h, step, frac, load_start.elapsed().as_secs_f32());
            for u in lb.take_uploads() {
                queue.write_texture(
                    wgpu::TexelCopyTextureInfo { texture: &atlas_tex, mip_level: 0, origin: wgpu::Origin3d { x: u.x, y: u.y, z: 0 }, aspect: wgpu::TextureAspect::All },
                    &u.data,
                    wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(u.w), rows_per_image: None },
                    wgpu::Extent3d { width: u.w, height: u.h, depth_or_array_layers: 1 },
                );
            }
            let g = Globals { screen: [w, h, if srgb { 1.0 } else { 0.0 }, 0.0], ..Zeroable::zeroed() };
            queue.write_buffer(&globals_buf, 0, bytemuck::bytes_of(&g));
            let nv = lb.verts.len().min(hud_cap);
            queue.write_buffer(&hud_vb, 0, bytemuck::cast_slice(&lb.verts[..nv]));
            let Ok(frame) = surface.get_current_texture() else { return };
            let view = frame.texture.create_view(&Default::default());
            let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("loading") });
            {
                let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("loading hud"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &targets.hud_msaa, resolve_target: Some(&targets.hud_tex), ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Discard } })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                });
                pass.set_pipeline(&p_hud);
                pass.set_bind_group(0, &bind_groups[0], &[]);
                pass.set_bind_group(1, &hud_bind, &[]);
                pass.set_vertex_buffer(0, hud_vb.slice(..(nv * std::mem::size_of::<hud::HudVert>()) as u64));
                pass.draw(0..nv as u32, 0..1);
            }
            {
                let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("loading"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &view, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color { r: 0.006, g: 0.006, b: 0.010, a: 1.0 }), store: wgpu::StoreOp::Store } })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                });
                pass.set_pipeline(&p_comp);
                pass.set_bind_group(0, &targets.bg_hud, &[]);
                pass.draw(0..3, 0..1);
            }
            queue.submit([enc.finish()]);
            frame.present();
        };
        loading("STARTING UP", 0.03);


        // ---- shaders / pipelines
        loading("COMPILING SHADERS", 0.10);
        let scene_src = format!("{}\n{}", common, format!("{}\n{}\n{}\n{}", include_str!("render/scene.wgsl"), include_str!("render/car.wgsl"), include_str!("render/sway.wgsl"), include_str!("render/nature.wgsl")) + "\n" + include_str!("render/blast.wgsl"));
        let scene = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("scene"), source: wgpu::ShaderSource::Wgsl(scene_src.into()) });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("layout"), bind_group_layouts: &[bgl], push_constant_ranges: &[] });

        let mesh_bufs = [
            wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<Vertex>() as u64, step_mode: wgpu::VertexStepMode::Vertex, attributes: &MESH_ATTRS },
            wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<Instance>() as u64, step_mode: wgpu::VertexStepMode::Instance, attributes: &INST_ATTRS },
        ];
        let plant_bufs = [
            wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<Vertex>() as u64, step_mode: wgpu::VertexStepMode::Vertex, attributes: &MESH_ATTRS },
            wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<nature::PlantInst>() as u64, step_mode: wgpu::VertexStepMode::Instance, attributes: &PLANT_ATTRS },
        ];
        let pipes0 = build_scene_pipes(&device, &layout, &scene, quality.msaa);
        loading("COMPILING SHADERS", 0.32);

        // sun shadow maps: depth only
        let sh_src = format!("{}\n{}", include_str!("render/sway.wgsl"), include_str!("render/shadow.wgsl"));
        let sh_sm = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("shadow"), source: wgpu::ShaderSource::Wgsl(sh_src.into()) });
        let sh_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("shadow layout"), bind_group_layouts: &[&light_bgl], push_constant_ranges: &[] });
        let mk_shadow = |vs: &str, bufs: &[wgpu::VertexBufferLayout]| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("shadow"),
                layout: Some(&sh_layout),
                vertex: wgpu::VertexState { module: &sh_sm, entry_point: Some(vs), compilation_options: Default::default(), buffers: bufs },
                fragment: None,
                primitive: Default::default(),
                depth_stencil: Some(wgpu::DepthStencilState { format: DEPTH_FORMAT, depth_write_enabled: true, depth_compare: wgpu::CompareFunction::LessEqual, stencil: Default::default(), bias: wgpu::DepthBiasState { constant: 2, slope_scale: 2.0, clamp: 0.0 } }),
                multisample: Default::default(),
                multiview: None,
                cache: None,
            })
        };
        let p_sh_mesh = mk_shadow("vs_mesh", &mesh_bufs);
        let p_sh_plant = mk_shadow("vs_plant", &plant_bufs);

        // full-screen passes and the HUD (no depth)
        let post_sm = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("post"), source: wgpu::ShaderSource::Wgsl(format!("{}\n{}", common, include_str!("render/post.wgsl")).into()) });
        let post_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("post layout"), bind_group_layouts: &[bgl, &post_bgl], push_constant_ranges: &[] });
        let add_c = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add };
        let p_first = mk2("bloom first", &bloom_layout, &bloom_sm, "vs", "fs_first", &[], HDR, 1, None);
        let p_down = mk2("bloom down", &bloom_layout, &bloom_sm, "vs", "fs_down", &[], HDR, 1, None);
        let p_up = mk2("bloom up", &bloom_layout, &bloom_sm, "vs", "fs_up", &[], HDR, 1, Some(wgpu::BlendState { color: add_c, alpha: add_c }));
        let p_post = mk2("post", &post_layout, &post_sm, "vs_post", "fs_post", &[], format, 1, None);
        let p_ao = [0usize, 1].map(|k| {
            let ty = if k == 1 { "texture_depth_multisampled_2d" } else { "texture_depth_2d" };
            let src = format!("{}\n{}", common, include_str!("render/ao.wgsl").replace("DEPTH_T", ty));
            let sm = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("ao"), source: wgpu::ShaderSource::Wgsl(src.into()) });
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("ao layout"), bind_group_layouts: &[bgl, &ao_bgls[k]], push_constant_ranges: &[] });
            mk2("ao", &layout, &sm, "vs_ao", "fs_ao", &[], AO_FORMAT, 1, None)
        });
        let ao_blur_sm = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("ao blur"), source: wgpu::ShaderSource::Wgsl(include_str!("render/ao_blur.wgsl").into()) });
        let p_ao_blur = mk2("ao blur", &bloom_layout, &ao_blur_sm, "vs_ao", "fs_ao_blur", &[], AO_FORMAT, 1, None);

        loading("PAINTING THE SKY", 0.40);
        // all times of day are worked out up front so switching is instant
        let skies: Vec<nature::Sky> = std::thread::scope(|sc| {
            let jobs: Vec<_> = tods.iter().chain(styles.iter()).map(|t| sc.spawn(move || nature::build_sky(t))).collect();
            jobs.into_iter().map(|j| j.join().unwrap()).collect()
        });
        // ---- geometry
        loading("BUILDING THE CAR", 0.52);
        let body_mb = car::build_body(car);
        let body_tris = paint_tris(&body_mb);
        let body = car_mesh(&device, car, body_mb, "body");
        let glass = car_mesh(&device, car, car::build_glass(car), "glass");
        let interior = car_mesh(&device, car, car::build_interior(car), "interior");
        let lightpod = mesh_to_gpu(&device, &car::build_lightpod(car), "lightpod");
        let interior_lite = car_mesh(&device, car, car::build_interior_lite(car), "interior lite");
        let flap = mesh_to_gpu(&device, &car::build_flap(car), "flap");
        let steering = mesh_to_gpu(&device, &car::build_steering_wheel(car), "steering");
        let wheel = mesh_to_gpu(&device, &car::build_wheel(car), "wheel");
        let car_lods = car_lods_to_gpu(&device, car);
        let stone = {
            let mut mb = geom::MeshBuilder::default();
            mb.add_box(Vec3::ZERO, Vec3::new(1.0, 0.7, 0.85), Quat::from_rotation_y(0.5), [0.20, 0.17, 0.14], 7.0);
            mesh_to_gpu(&device, &mb, "stone")
        };
        let shard = mesh_to_gpu(&device, &car::build_shard(), "shard");
        let shard_inst = device.create_buffer(&wgpu::BufferDescriptor { label: Some("shards"), size: (MAX_SHARDS * std::mem::size_of::<Instance>()) as u64, usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let stone_inst = device.create_buffer(&wgpu::BufferDescriptor { label: Some("stones"), size: (MAX_STONES * std::mem::size_of::<Instance>()) as u64, usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let post = mesh_to_gpu(&device, &geom::build_post(), "post");
        let figure = figure::Figure::load();
        let fig_skin = GpuMesh {
            panels: Vec::new(),
            vb: device.create_buffer(&wgpu::BufferDescriptor { label: Some("figure skin"), size: (figure.vertex_count() * std::mem::size_of::<Vertex>()) as u64, usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false }),
            ib: device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("figure skin"), contents: bytemuck::cast_slice(&figure.indices), usage: wgpu::BufferUsages::INDEX }),
            n: figure.indices.len() as u32,
        };
        let fig_parts: Vec<GpuMesh> = figure.parts.iter().map(|(_, m)| mesh_to_gpu(&device, m, "figure part")).collect();
        let fig_lite: Vec<GpuMesh> = figure.lite.iter().map(|m| mesh_to_gpu(&device, m, "figure part, far")).collect();
        let fig_inst = device.create_buffer(&wgpu::BufferDescriptor { label: Some("figure"), size: ((1 + fig_parts.len()) * std::mem::size_of::<Instance>()) as u64, usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let garage_shell = mesh_to_gpu(&device, &garage::place(garage::build_shell()), "garage");
        let garage_props = mesh_to_gpu(&device, &garage::place(garage::build_props()), "garage props");
        let garage_inst = inst_buf(&device, &[Instance::new(Mat4::IDENTITY, [1.0; 4])], "garage inst").0;
        let gate = mesh_to_gpu(&device, &nature::build_gate(), "gate");
        let structures_mb = nature::build_structures(world);
        let structures = mesh_to_gpu(&device, &structures_mb, "structures");
        let world_inst = inst_buf(&device, &[Instance::new(Mat4::IDENTITY, [1.0; 4])], "world inst");
        let (posts_i, gates_i) = nature::stage_instances(world);
        let posts = inst_buf(&device, &posts_i, "posts");
        let gates = inst_buf(&device, &gates_i, "gate inst");
        loading("SHAPING THE TERRAIN", 0.60);
        let ter = nature::build_terrain(world);
        let terrain = GpuMesh {
            panels: Vec::new(),
            vb: device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("terrain vb"), contents: bytemuck::cast_slice(&ter.verts), usage: wgpu::BufferUsages::VERTEX }),
            ib: device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("terrain ib"), contents: bytemuck::cast_slice(&ter.idx), usage: wgpu::BufferUsages::INDEX }),
            n: ter.idx.len() as u32,
        };
        loading("PLANTING THE FOREST", 0.72);
        let plants: Vec<SpeciesGpu> = nature::build_plants(world)
            .into_iter()
            .map(|sp| SpeciesGpu {
                hi: mesh_to_gpu(&device, &sp.hi, "plant hi"),
                lo: sp.lo.as_ref().map(|m| mesh_to_gpu(&device, m, "plant lo")),
                inst: device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("plant inst"), contents: bytemuck::cast_slice(&sp.insts), usage: wgpu::BufferUsages::VERTEX }),
                chunks: sp.chunks,
                thin: sp.thin,
                lod_dist: sp.lod_dist,
                max_dist: sp.max_dist,
                shadow_dist: sp.shadow_dist,
            })
            .collect();
        let blast_vb = device.create_buffer(&wgpu::BufferDescriptor { label: Some("blast"), size: (MAX_BLAST * 6 * std::mem::size_of::<BlastVert>()) as u64, usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let dust_vb = device.create_buffer(&wgpu::BufferDescriptor { label: Some("dust"), size: (MAX_DUST * 6 * std::mem::size_of::<DustVert>()) as u64, usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let car_inst = device.create_buffer(&wgpu::BufferDescriptor { label: Some("car instances"), size: ((CAR_INSTS + MAX_OTHERS) * std::mem::size_of::<Instance>()) as u64, usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let player_inst = device.create_buffer(&wgpu::BufferDescriptor { label: Some("player instances"), size: (5 * MAX_OTHERS * std::mem::size_of::<Instance>()) as u64, usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });

        loading("ALMOST READY", 0.96);
        drop(loading);
        let hud_obj = hud::Hud::new(&atlas, hud::HudCar { name: car.name.clone(), redline: car.engine.redline_rpm, limiter: car.engine.limiter_rpm, nominal_load: car.tires.nominal_load });

        let (pv, pi) = nature::build_patch();
        let patch = GpuMesh {
            panels: Vec::new(),
            vb: device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("patch vb"), contents: bytemuck::cast_slice(&pv), usage: wgpu::BufferUsages::VERTEX }),
            ib: device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("patch ib"), contents: bytemuck::cast_slice(&pi), usage: wgpu::BufferUsages::INDEX }),
            n: pi.len() as u32,
        };
        let mut this = Renderer {
            gpu_name: format!("{} ({:?})", info.name, info.backend),
            perf: perf::Perf::new(&device, &queue),
            game_ms: 0.0,
            fx: SceneFx::default(),
            others: Vec::new(),
            players: Vec::new(),
            damage: [0.0; 2],
            _window: window,
            surface,
            device,
            queue,
            srgb,
            minimized: size.width == 0 || size.height == 0,
            config,
            targets,
            bloom_bgl,
            post_bgl,
            ao_bgls,
            lin_clamp,
            globals_buf,
            bind_groups,
            hud_bind,
            atlas_tex,
            p_comp,
            glass,
            interior,
            lightpod,
            interior_lite,
            flap,
            flaps: car::flap_hinges(car),
            flap_swing: [(0.0, 0.0); 4],
            prev_vel: Vec3::ZERO,
            car_wet: 0.0,
            steering,
            car_lods,
            car_def: car.clone(),
            p_sh_mesh,
            p_sh_plant,
            p_first,
            p_down,
            p_up,
            p_post,
            p_ao,
            p_ao_blur,
            p_hud,
            scene_layout: layout,
            scene_module: scene,
            pipes: vec![pipes0],
            mirror_bgs,
            mirror_globals_buf,
            mirror_view,
            mirror_depth,
            preset,
            quality,
            scaler,
            scale,
            shadow_px_idx: 0,
            shadow_sizes: vec![1024, 2048],
            globals_res,
            body,
            wheel,
            post,
            figure,
            fig_skin,
            fig_parts,
            fig_lite,
            fig_verts: Vec::new(),
            driving: false,
            wheel_rim: rim(&car::build_steering_wheel(car)),
            shift: (0, -10.0),
            fig_inst,
            walker: None,
            climb: None,
            doors_open: (0.0, 0.0),
            gate,
            structures,
            world_inst,
            terrain,
            terrain_lods: ter.lods,
            terrain_chunks: ter.chunks,
            plants,
            skies,
            tod: 0,
            style: 0,
            sky_tex,
            rut_tex,
            rut_owner: vec![(i32::MIN, i32::MIN); RUT_SLOTS * RUT_SLOTS],
            patch,
            front_z: -car.body.cg_to_front_axle + car.body.wheelbase * 0.5 - car.body.size[2] * 0.5,
            sun,
            shadow_views,
            light_bufs,
            light_bgs,
            dust_vb,
            blast: Vec::new(),
            blast_vb,
            dust: Vec::with_capacity(MAX_DUST),
            dust_acc: 0.0,
            brake_heat: 0.0,
            car_mud: 0.0,
            snow: world.snow as u8 as f32,
            plain: world.plain as u8 as f32,
            sea: world.coast.is_some() as u8 as f32,
            ocean,
            has_water: world.has_water(),
            wakes: Vec::new(),
            wake_acc: 0.0,
            wheel_water: [f32::NEG_INFINITY; 4],
            ocean_t: 0.0,
            grid: (world.half(), world.grid_cell()),
            stones: Vec::new(),
            stone,
            stone_inst,
            panes: car::glass_panes(car),
            glass_state: Default::default(),
            shard,
            shard_inst,
            shards: Vec::new(),
            ground_y: 0.0,
            rng: 0x1234_5677,
            car_inst,
            player_inst,
            posts,
            gates,
            hud_vb,
            hud_cap,
            hud: hud_obj,
            tire_r: car.tires.radius,
            tire_w: car.tires.width,
            cg_height: car.body.cg_height,
            body_size: car.body.size,
            body_zc: -car.body.cg_to_front_axle + car.body.wheelbase * 0.5,
            car_color: car.body.color,
            start: Instant::now(),
            last_frame: Instant::now(),
            last_present: Instant::now(),
            garage_shell,
            garage_props,
            garage_inst,
            garage: false,
            void_road: None,
            no_hud: false,
            body_tris,
            decal_tex,
            decal_rows: [[0.0, 0.0, 0.0, 0.0], [0.0, 0.0, 0.0, -1.0], [0.0; 4]].repeat(DECALS).try_into().unwrap(),
            pics_tex,
            fps: 60.0,
            last_dt: 1.0 / 60.0,
            ui_blur: [0.0; 2],
        };
        this.set_tod(0);
        this
    }

    #[allow(clippy::too_many_arguments)]
    fn make_targets(device: &wgpu::Device, config: &wgpu::SurfaceConfiguration, bloom_bgl: &wgpu::BindGroupLayout, post_bgl: &wgpu::BindGroupLayout, ao_bgls: &[wgpu::BindGroupLayout; 2], samp: &wgpu::Sampler, scale: f32, q: &Quality, hud_width: u32) -> Targets {
        let rt = wgpu::TextureUsages::RENDER_ATTACHMENT;
        let mk = |label: &str, w: u32, h: u32, samples: u32, format: wgpu::TextureFormat, usage: wgpu::TextureUsages| {
            device
                .create_texture(&wgpu::TextureDescriptor { label: Some(label), size: wgpu::Extent3d { width: w.max(1), height: h.max(1), depth_or_array_layers: 1 }, mip_level_count: 1, sample_count: samples, dimension: wgpu::TextureDimension::D2, format, usage, view_formats: &[] })
                .create_view(&Default::default())
        };
        // the 3D scene may render below window resolution; the post pass scales it up and the HUD stays sharp
        // (above 1 on Ultra: supersampled, and the post pass filters it down)
        let max_px = device.limits().max_texture_dimension_2d;
        let w = ((config.width as f32 * scale).round() as u32).clamp(64, max_px);
        let h = ((config.height as f32 * scale).round() as u32).clamp(64, max_px);
        let sampled = rt | wgpu::TextureUsages::TEXTURE_BINDING;
        let hdr = mk("hdr", w, h, 1, HDR, sampled);
        let bloom: Vec<_> = (1..=q.bloom_levels.clamp(1, MAX_BLOOM)).map(|k| mk("bloom", w >> k, h >> k, 1, HDR, sampled)).collect();
        let depth = mk("depth", w, h, q.msaa, DEPTH_FORMAT, sampled);
        let ao_raw = mk("ao raw", (w / 2).max(1), (h / 2).max(1), 1, AO_FORMAT, sampled);
        let ao = mk("ao", (w / 2).max(1), (h / 2).max(1), 1, AO_FORMAT, sampled);
        let bg_ao = device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("ao bg"), layout: &ao_bgls[(q.msaa > 1) as usize], entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&depth) }] });
        let bg1 = |v: &wgpu::TextureView| {
            device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("bloom bg"), layout: bloom_bgl, entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(v) }, wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(samp) }] })
        };
        let bg_post = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("post bg"),
            layout: post_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&hdr) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&bloom[0]) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(samp) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&ao) },
            ],
        });
        // the HUD layer is always window-sized
        let (hud_w, hud_h) = if config.width > hud_width { (hud_width, (config.height as u64 * hud_width as u64 / config.width as u64) as u32) } else { (config.width, config.height) };
        let hud_msaa = mk("hud msaa", hud_w, hud_h, HUD_MSAA, config.format, rt);
        let hud_tex = mk("hud layer", hud_w, hud_h, 1, config.format, sampled);
        let bg_hud = bg1(&hud_tex);
        Targets {
            hud_msaa,
            hud_tex,
            bg_hud,
            depth,
            bg_ao_raw: bg1(&ao_raw),
            ao_raw,
            ao,
            bg_ao,
            msaa_hdr: if q.msaa > 1 { Some(mk("msaa hdr", w, h, q.msaa, HDR, rt)) } else { None },
            bg_hdr: bg1(&hdr),
            bg_bloom: bloom.iter().map(|v| bg1(v)).collect(),
            bg_post,
            hdr,
            bloom,
        }
    }

    // ------------------------------------------------------------------ public API
    pub fn resize(&mut self, w: u32, h: u32) {
        if w == 0 || h == 0 {
            self.minimized = true;
            return;
        }
        self.minimized = false;
        if w == self.config.width && h == self.config.height {
            return;
        }
        self.config.width = w;
        self.config.height = h;
        self.surface.configure(&self.device, &self.config);
        // the pixel cap depends on the window's size
        self.set_preset(self.preset);
    }

    /// Out in the void: draw this road (centreline `pts`, headings `dirs`, `half` wide) in space
    /// instead of the stage; `None` brings the stage back.
    pub fn set_void(&mut self, road: Option<(&[Vec3], &[Vec3], f32)>) {
        self.void_road = road.map(|(p, d, h)| mesh_to_gpu(&self.device, &voidroad::build(p, d, h), "void road"));
    }

    pub fn in_void(&self) -> bool {
        self.void_road.is_some()
    }

    /// Show the garage (and none of the stage) around the car, which must then stand in it (see
    /// [`garage::ORIGIN`]).
    pub fn set_garage(&mut self, on: bool) {
        self.garage = on;
    }

    /// Draw the car `s` in the garage, seen from `cam`, as menu picture `slot` (see `pics`).
    pub fn draw_thumb(&mut self, slot: usize, s: &VehicleState, cam: &Camera) {
        let (tw, th) = (pics::THUMB_W, pics::THUMB_H);
        let saved = (self.config.width, self.config.height, self.ui_blur, self.garage, self.scale);
        // drawn at twice the size and shrunk, for smooth edges whatever the preset
        self.config.width = tw * 2;
        self.config.height = th * 2;
        self.ui_blur = [0.0; 2];
        self.garage = true;
        self.no_hud = true;
        self.scale = 1.0;
        self.rebuild_targets();
        let (_, _, px) = self.capture(s, cam);
        (self.config.width, self.config.height, self.ui_blur, self.garage, self.scale) = saved;
        self.no_hud = false;
        self.rebuild_targets();
        let mut out = vec![0u8; (tw * th * 4) as usize];
        let src_w = (tw * 2) as usize;
        for y in 0..th as usize {
            for x in 0..tw as usize {
                for c in 0..3 {
                    let at = |dx: usize, dy: usize| px[((2 * y + dy) * src_w + 2 * x + dx) * 4 + c] as u32;
                    out[(y * tw as usize + x) * 4 + c] = ((at(0, 0) + at(1, 0) + at(0, 1) + at(1, 1) + 2) / 4) as u8;
                }
                out[(y * tw as usize + x) * 4 + 3] = 255;
            }
        }
        let (x, y) = pics::thumb_at(slot);
        self.put_pic(x, y, tw, th, &out);
    }

    /// Where a ray (body space) first meets our car's paint: the point and the panel's outward normal.
    pub fn pick_body(&self, o: Vec3, d: Vec3) -> Option<(Vec3, Vec3)> {
        let mut best: Option<(f32, Vec3)> = None;
        for [a, b, c] in &self.body_tris {
            let (e1, e2) = (*b - *a, *c - *a);
            let p = d.cross(e2);
            let det = e1.dot(p);
            if det.abs() < 1e-9 {
                continue;
            }
            let inv = 1.0 / det;
            let t0 = o - *a;
            let u = t0.dot(p) * inv;
            if !(0.0..=1.0).contains(&u) {
                continue;
            }
            let q = t0.cross(e1);
            let v = d.dot(q) * inv;
            if v < 0.0 || u + v > 1.0 {
                continue;
            }
            let t = e2.dot(q) * inv;
            if t > 0.0 && best.is_none_or(|(bt, _)| t < bt) {
                let mut n = e1.cross(e2).normalize_or_zero();
                if n.dot(d) > 0.0 {
                    n = -n;
                }
                best = Some((t, n));
            }
        }
        best.map(|(t, n)| (o + d * t, n))
    }

    /// Picture `layer` for decals: DECAL_PX square, RGBA (sRGB).
    pub fn set_decal_image(&mut self, layer: usize, rgba: &[u8]) {
        if layer as u32 >= DECAL_LAYERS || rgba.len() != (DECAL_PX * DECAL_PX * 4) as usize {
            return;
        }
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &self.decal_tex, mip_level: 0, origin: wgpu::Origin3d { x: 0, y: 0, z: layer as u32 }, aspect: wgpu::TextureAspect::All },
            rgba,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(DECAL_PX * 4), rows_per_image: None },
            wgpu::Extent3d { width: DECAL_PX, height: DECAL_PX, depth_or_array_layers: 1 },
        );
    }

    /// The decals on our car: (centre, normal, right along the panel, width, picture layer), body space.
    pub fn set_decals(&mut self, list: &[(Vec3, Vec3, Vec3, f32, usize)]) {
        for k in 0..DECALS {
            self.decal_rows[k * 3 + 1][3] = -1.0;
        }
        for (k, (c, n, t, size, layer)) in list.iter().take(DECALS).enumerate() {
            self.decal_rows[k * 3] = [c.x, c.y, c.z, *size];
            self.decal_rows[k * 3 + 1] = [n.x, n.y, n.z, *layer as f32];
            self.decal_rows[k * 3 + 2] = [t.x, t.y, t.z, 0.0];
        }
    }

    /// A decal's picture as menu icon `slot`: ICON x ICON RGBA, see-through parts on the dark of the menus.
    pub fn set_icon(&mut self, slot: usize, rgba: &[u8]) {
        let (x, y) = pics::icon_at(slot);
        self.put_pic(x, y, pics::ICON, pics::ICON, rgba);
    }

    fn put_pic(&self, x: u32, y: u32, w: u32, h: u32, rgba: &[u8]) {
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &self.pics_tex, mip_level: 0, origin: wgpu::Origin3d { x, y, z: 0 }, aspect: wgpu::TextureAspect::All },
            rgba,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: None },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
    }

    fn rebuild_targets(&mut self) {
        self.targets = Self::make_targets(&self.device, &self.config, &self.bloom_bgl, &self.post_bgl, &self.ao_bgls, &self.lin_clamp, self.scale, &self.quality, self.preset.limits().1);
        if !self.pipes.iter().any(|p| p.samples == self.quality.msaa) {
            self.pipes.push(build_scene_pipes(&self.device, &self.scene_layout, &self.scene_module, self.quality.msaa));
        }
        // a GPU that cannot make a texture that big gets the biggest one it can
        let max_px = self.device.limits().max_texture_dimension_2d;
        let mut px = self.quality.shadow_px;
        while px > 1024 && px > max_px {
            px /= 2;
        }
        self.quality.shadow_px = px;
        self.shadow_px_idx = match self.shadow_sizes.iter().position(|&s| s == px) {
            Some(i) => i,
            None => {
                let (all, views) = make_shadow_tex(&self.device, px);
                self.bind_groups.push(self.globals_res.bind_group(&self.device, &self.globals_buf, &all, true));
                self.mirror_bgs.push(self.globals_res.bind_group(&self.device, &self.mirror_globals_buf, &all, false));
                self.shadow_views.push(views);
                self.shadow_sizes.push(px);
                self.shadow_sizes.len() - 1
            }
        };
    }

    pub fn preset(&self) -> Preset {
        self.preset
    }
    pub fn set_preset(&mut self, p: Preset) {
        self.preset = p;
        self.quality = p.settings_for(self.config.width, self.config.height);
        self.scaler.reset(&self.quality);
        self.scale = self.scaler.scale(&self.quality);
        self.rebuild_targets();
    }
    /// Current 3D resolution as a percentage of the window.
    pub fn render_percent(&self) -> u32 {
        (self.scale * 100.0).round() as u32
    }

    /// Switch time of day; returns its name.
    pub fn set_tod(&mut self, i: usize) -> &'static str {
        self.tod = i % 4;
        self.upload_sky();
        nature::tods()[self.tod].name
    }
    /// Switch the graphics style; returns its name.
    pub fn set_style(&mut self, i: usize) -> &'static str {
        self.style = i % nature::STYLE_NAMES.len();
        self.upload_sky();
        nature::STYLE_NAMES[self.style]
    }
    /// The sky table in use: a style's own, or the time of day's for the classic look.
    fn sky_index(&self) -> usize {
        if self.style == 0 { self.tod } else { 3 + self.style }
    }
    fn upload_sky(&mut self) {
        self.sun = if self.style == 0 { nature::tods()[self.tod].sun } else { nature::styles()[self.style - 1].sun };
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &self.sky_tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            bytemuck::cast_slice(&self.skies[self.sky_index()].texels),
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(nature::SKY_W * 8), rows_per_image: None },
            wgpu::Extent3d { width: nature::SKY_W, height: nature::SKY_H, depth_or_array_layers: 1 },
        );
    }
    pub fn night(&self) -> f32 {
        if self.style == 0 { nature::tods()[self.tod].night } else { 0.0 }
    }
    pub fn hud_mut(&mut self) -> &mut hud::Hud {
        &mut self.hud
    }
    pub fn stage_hud(&mut self) -> &mut hud::StageHud {
        &mut self.hud.stage
    }

    /// Copy changed tyre ruts around `centre` to the GPU. Call once per frame.
    pub fn sync_ground(&mut self, d: &mut crate::deform::Deform, centre: Vec3) {
        use crate::deform::{ORIGIN, TILE, TILE_M};
        let tc = |v: f32| ((v + ORIGIN) / TILE_M).floor() as i32;
        let half = RUT_SLOTS as i32 / 2;
        let (cx, cz) = (tc(centre.x), tc(centre.z));
        let dirty: std::collections::HashSet<(i32, i32)> = d.dirty.drain(..).collect();
        for tz in cz - half..cz + half {
            for tx in cx - half..cx + half {
                let (sx, sz) = (tx.rem_euclid(RUT_SLOTS as i32) as usize, tz.rem_euclid(RUT_SLOTS as i32) as usize);
                let owner = &mut self.rut_owner[sz * RUT_SLOTS + sx];
                if *owner == (tx, tz) && !dirty.contains(&(tx, tz)) {
                    continue;
                }
                *owner = (tx, tz);
                let px: Vec<[u16; 2]> = match d.tile(tx, tz) {
                    Some(t) => t.px.iter().map(|p| [nature::f16s(p[0]), nature::f16s(p[1])]).collect(),
                    None => vec![[0; 2]; TILE * TILE],
                };
                self.queue.write_texture(
                    wgpu::TexelCopyTextureInfo { texture: &self.rut_tex, mip_level: 0, origin: wgpu::Origin3d { x: (sx * TILE) as u32, y: (sz * TILE) as u32, z: 0 }, aspect: wgpu::TextureAspect::All },
                    bytemuck::cast_slice(&px),
                    wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(TILE as u32 * 4), rows_per_image: None },
                    wgpu::Extent3d { width: TILE as u32, height: TILE as u32, depth_or_array_layers: 1 },
                );
            }
        }
    }

    /// Toggle the diagnostics panel (per-wheel load/slip etc.).
    pub fn set_debug(&mut self, on: bool) {
        self.hud.debug = on;
    }
    /// Replaces the title line (defaults to the car name).
    pub fn set_hud_extra(&mut self, text: &str) {
        self.hud.extra.clear();
        self.hud.extra.push_str(text);
    }
    /// Raw driver inputs for the pedal / steering widgets: throttle 0..1, brake 0..1, steer -1..1.
    pub fn set_hud_input(&mut self, throttle: f32, brake: f32, steer: f32) {
        self.hud.throttle = throttle;
        self.hud.brake = brake;
        self.hud.steer = steer;
    }
    /// Where a world point lands on screen in pixels, or None behind the camera.
    pub fn project(&self, cam: &Camera, p: Vec3) -> Option<[f32; 2]> {
        let (w, h) = (self.config.width as f32, self.config.height as f32);
        let c = proj_infinite_reverse(cam.fov_y_deg.to_radians(), w / h, 0.1) * look_at(cam.eye, cam.target) * p.extend(1.0);
        if c.w <= 1e-3 {
            return None;
        }
        Some([(c.x / c.w * 0.5 + 0.5) * w, (0.5 - c.y / c.w * 0.5) * h])
    }
    pub fn hud(&self) -> &hud::Hud {
        &self.hud
    }
    /// Draw the loading screen straight to the window (used while a new stage is generated).
    pub fn show_loading(&mut self, step: &str, frac: f32) {
        let (w, h) = (self.config.width as f32, self.config.height as f32);
        let b = &mut self.hud.b;
        b.clear();
        hud::draw_loading(b, w, h, step, frac, self.start.elapsed().as_secs_f32());
        for u in b.take_uploads() {
            self.queue.write_texture(
                wgpu::TexelCopyTextureInfo { texture: &self.atlas_tex, mip_level: 0, origin: wgpu::Origin3d { x: u.x, y: u.y, z: 0 }, aspect: wgpu::TextureAspect::All },
                &u.data,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(u.w), rows_per_image: None },
                wgpu::Extent3d { width: u.w, height: u.h, depth_or_array_layers: 1 },
            );
        }
        let g = Globals { screen: [w, h, if self.srgb { 1.0 } else { 0.0 }, 0.0], ..Zeroable::zeroed() };
        self.queue.write_buffer(&self.globals_buf, 0, bytemuck::bytes_of(&g));
        let nv = b.verts.len().min(self.hud_cap);
        self.queue.write_buffer(&self.hud_vb, 0, bytemuck::cast_slice(&b.verts[..nv]));
        let Ok(frame) = self.surface.get_current_texture() else { return };
        let view = frame.texture.create_view(&Default::default());
        let mut enc = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("loading") });
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("loading hud"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &self.targets.hud_msaa, resolve_target: Some(&self.targets.hud_tex), ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Discard } })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_pipeline(&self.p_hud);
            pass.set_bind_group(0, &self.bind_groups[0], &[]);
            pass.set_bind_group(1, &self.hud_bind, &[]);
            pass.set_vertex_buffer(0, self.hud_vb.slice(..(nv * std::mem::size_of::<hud::HudVert>()) as u64));
            pass.draw(0..nv as u32, 0..1);
        }
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("loading"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &view, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color { r: 0.006, g: 0.006, b: 0.010, a: 1.0 }), store: wgpu::StoreOp::Store } })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_pipeline(&self.p_comp);
            pass.set_bind_group(0, &self.targets.bg_hud, &[]);
            pass.draw(0..3, 0..1);
        }
        self.queue.submit([enc.finish()]);
        frame.present();
    }

    /// The outline of the van's door or liftgate in body space, as far open as it is drawn now.
    pub fn panel_outline(&self, panel: Panel) -> Vec<Vec3> {
        let open = if panel == Panel::Door { self.doors_open.0 } else { self.doors_open.1 };
        door::outline(panel, van::door_place(&self.car_def), open)
    }

    /// Swing the van's driver door and liftgate: 0 shut, 1 wide open. Cheap when nothing changes.
    pub fn set_doors(&mut self, door: f32, gate: f32) {
        if (door, gate) == self.doors_open {
            return;
        }
        self.doors_open = (door, gate);
        let lods = self.car_lods.iter().flat_map(|l| [&l.body, &l.interior, &l.interior_lite]);
        for mesh in [&self.body, &self.glass, &self.interior, &self.interior_lite].into_iter().chain(lods) {
            for p in &mesh.panels {
                let open = if p.panel == door::Panel::Door { door } else { gate };
                let at = (p.first * std::mem::size_of::<Vertex>()) as u64;
                self.queue.write_buffer(&mesh.vb, at, bytemuck::cast_slice(&p.swung(open)));
            }
        }
    }

    /// Swap in a different car: its meshes, proportions and HUD details.
    pub fn set_car(&mut self, car: &CarDef) {
        let d = &self.device;
        let body_mb = car::build_body(car);
        self.body_tris = paint_tris(&body_mb);
        self.body = car_mesh(d, car, body_mb, "body");
        self.glass = car_mesh(d, car, car::build_glass(car), "glass");
        self.interior = car_mesh(d, car, car::build_interior(car), "interior");
        self.lightpod = mesh_to_gpu(d, &car::build_lightpod(car), "lightpod");
        self.interior_lite = car_mesh(d, car, car::build_interior_lite(car), "interior lite");
        self.flap = mesh_to_gpu(d, &car::build_flap(car), "flap");
        self.flaps = car::flap_hinges(car);
        self.panes = car::glass_panes(car);
        self.glass_state = Default::default();
        let wheel = car::build_steering_wheel(car);
        self.wheel_rim = rim(&wheel);
        self.steering = mesh_to_gpu(d, &wheel, "steering");
        self.wheel = mesh_to_gpu(d, &car::build_wheel(car), "wheel");
        self.car_lods = car_lods_to_gpu(d, car);
        self.car_def = car.clone();
        self.doors_open = (0.0, 0.0);
        self.front_z = -car.body.cg_to_front_axle + car.body.wheelbase * 0.5 - car.body.size[2] * 0.5;
        self.tire_r = car.tires.radius;
        self.tire_w = car.tires.width;
        self.cg_height = car.body.cg_height;
        self.body_size = car.body.size;
        self.body_zc = -car.body.cg_to_front_axle + car.body.wheelbase * 0.5;
        self.car_color = car.body.color;
        self.hud.car = hud::HudCar { name: car.name.clone(), redline: car.engine.redline_rpm, limiter: car.engine.limiter_rpm, nominal_load: car.tires.nominal_load };
    }
    /// How much to blur the game behind the menus, 0..1. It eases there over a few frames.
    pub fn set_ui_blur(&mut self, v: f32) {
        self.ui_blur[1] = v.clamp(0.0, 1.0);
    }
    /// Body colour (linear RGB); None for the car's own.
    pub fn set_paint(&mut self, c: Option<[f32; 3]>) {
        self.car_color = c.unwrap_or(self.car_def.body.color);
    }
    pub fn set_controls_visible(&mut self, on: bool) {
        self.hud.controls_visible = on;
    }
    pub fn controls_visible(&self) -> bool {
        self.hud.controls_visible
    }
    /// Replaces the key list shown in the F1 overlay: (keys, description).
    pub fn set_controls(&mut self, rows: &[(&str, &str)]) {
        self.hud.controls = rows.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
    }

    pub fn render(&mut self, s: &VehicleState, cam: &Camera) {
        if self.minimized {
            return;
        }
        self.step_effects(s);
        // After the game thread stalls (a long frame, a dragged window, a GPU hiccup) the swap
        // chain on Windows can stop handing out images: every acquire then waits out its timeout,
        // the game crawls and nothing changes until a resize sets the surface up again. Set it up
        // again ourselves, the same way, after any long gap and whenever an acquire fails.
        if self.last_present.elapsed().as_secs_f32() > 0.5 {
            self.surface.configure(&self.device, &self.config);
        }
        let asked = Instant::now();
        let frame = match self.surface.get_current_texture() {
            Ok(f) => f,
            Err(wgpu::SurfaceError::OutOfMemory) => panic!("GPU out of memory"),
            Err(_) => {
                self.surface.configure(&self.device, &self.config);
                self.last_present = Instant::now();
                return;
            }
        };
        let wait_ms = asked.elapsed().as_secs_f32() * 1000.0;
        let view = frame.texture.create_view(&Default::default());
        self.perf.begin(&self.device);
        let cmd = self.record(&view, s, cam);
        self.queue.submit([cmd]);
        self.perf.end(self.last_present.elapsed().as_secs_f32() * 1000.0, self.game_ms, wait_ms);
        let subopt = frame.suboptimal;
        frame.present();
        self.last_present = Instant::now();
        if subopt {
            self.surface.configure(&self.device, &self.config);
        }
    }

    /// Updates skid marks / HUD timing without drawing (render() does this itself).
    pub fn step_effects_dt(&mut self, s: &VehicleState, dt: f32) {
        self.last_dt = dt;
        self.update_dust(s);
    }
    /// A ring on the water at (x, z), `strength` 0..1; spaced out so the 32 slots cover a few seconds.
    /// The wave clock the GPU ocean is running on (None while the FFT waves are off).
    pub fn wave_clock(&self) -> Option<f32> {
        (self.has_water && self.quality.water && self.ocean_t > 0.0).then_some(self.ocean_t)
    }

    pub fn add_wake(&mut self, x: f32, z: f32, strength: f32, dt: f32) {
        self.wake_acc += dt;
        if self.wake_acc < 0.12 || strength < 0.05 {
            return;
        }
        self.wake_acc = 0.0;
        if self.wakes.len() >= WAKES {
            self.wakes.remove(0);
        }
        self.wakes.push([x, z, 0.0, strength]);
    }

    pub fn step_effects(&mut self, s: &VehicleState) {
        let now = Instant::now();
        let dt = (now - self.last_frame).as_secs_f32();
        self.last_frame = now;
        self.last_dt = dt.clamp(1e-4, 0.1);
        for w in self.wakes.iter_mut() {
            w[2] += self.last_dt;
        }
        self.wakes.retain(|w| w[2] < 6.0);
        if dt > 0.0 && dt < 1.0 {
            self.fps += (1.0 / dt - self.fps) * (1.0 - (-dt / 0.4).exp());
            if self.scaler.update(dt, &self.quality) {
                self.scale = self.scaler.scale(&self.quality);
                self.rebuild_targets();
            }
        }
        self.update_dust(s);
    }

    /// Renders one frame offscreen and returns (width, height, RGBA8 sRGB-encoded pixels).
    pub fn capture(&mut self, s: &VehicleState, cam: &Camera) -> (u32, u32, Vec<u8>) {
        self.last_dt = 1.0 / 60.0;
        let (w, h) = (self.config.width, self.config.height);
        let tex = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("capture"),
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.config.format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = tex.create_view(&Default::default());
        let mut cmd_enc = self.record_encoder(&view, s, cam);
        let bpr = (w * 4 + 255) / 256 * 256;
        let buf = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("readback"), size: (bpr * h) as u64, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
        cmd_enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo { texture: &tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            wgpu::TexelCopyBufferInfo { buffer: &buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(bpr), rows_per_image: Some(h) } },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        self.queue.submit([cmd_enc.finish()]);
        let slice = buf.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        self.device.poll(wgpu::Maintain::Wait);
        let data = slice.get_mapped_range();
        let bgra = matches!(self.config.format, wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb);
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h as usize {
            let row = &data[y * bpr as usize..y * bpr as usize + (w * 4) as usize];
            for px in row.chunks_exact(4) {
                if bgra {
                    out.extend_from_slice(&[px[2], px[1], px[0], 255]);
                } else {
                    out.extend_from_slice(&[px[0], px[1], px[2], 255]);
                }
            }
        }
        drop(data);
        buf.unmap();
        (w, h, out)
    }

    // ------------------------------------------------------------------ dust
    fn rnd(&mut self) -> f32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        (self.rng & 0x00FF_FFFF) as f32 / 16_777_216.0
    }

    /// Advance the dust cloud and throw up more behind every wheel that is moving on the ground.
    fn update_dust(&mut self, s: &VehicleState) {
        let dt = self.last_dt;
        if self.car_def.body.style == crate::car_def::BodyStyle::Super {
            let speed = s.vel.length();
            let heating = s.brake.clamp(0.0, 1.0) * (speed / 32.0).clamp(0.0, 1.5) * 0.24;
            let cooling = 0.035 + speed * 0.0025;
            self.brake_heat = (self.brake_heat + dt * (heating - cooling * self.brake_heat)).clamp(0.0, 1.0);
        } else {
            self.brake_heat = 0.0;
        }
        for d in &mut self.dust {
            d.age += dt;
            if d.seed <= -3.0 && d.seed > -5.0 {
                // a droplet: ballistic
                d.vel.y -= 9.8 * dt;
                d.vel *= (-0.35 * dt).exp();
                d.pos += d.vel * dt;
                continue;
            }
            if d.seed <= -5.0 {
                // mist: drifts up and spreads
                d.vel *= (-1.2 * dt).exp();
                d.vel.y += 0.35 * dt;
                d.pos += (d.vel + Vec3::new(0.5, 0.0, 0.2)) * dt;
                continue;
            }
            let flame = d.seed < -1.5;
            let smoke = d.seed < 0.0 && !flame;
            d.vel *= ((if smoke { -2.8 } else { -1.6 }) * dt).exp();
            d.vel.y += (if smoke { 1.1 } else if flame { 0.12 } else { 0.25 }) * dt;
            d.pos += (d.vel + Vec3::new(0.5, 0.0, 0.2)) * dt;
        }
        self.dust.retain(|d| d.age < d.life);
        // stones: ballistic, gone after a second and a bit
        for st in &mut self.stones {
            st.3 += dt;
            st.1.y -= 9.81 * dt;
            st.0 += st.1 * dt;
        }
        self.stones.retain(|st| st.3 < 1.3);
        // mud sticks to the car when a wheel churns through it, and only slowly dries and drops off
        // (rain washes it faster)
        let v = s.vel.length();
        for w in &s.wheels {
            if w.on_ground && w.surface == crate::world::SURF_MUD {
                self.car_mud += dt * (0.010 + 0.004 * v.min(25.0) + 0.012 * w.slip_speed.min(10.0));
            }
        }
        self.car_mud = (self.car_mud - dt * (0.002 + 0.010 * self.fx.rain) * (0.3 + v.min(30.0) / 30.0)).clamp(0.0, 1.0);
        self.update_wet_and_flaps(s, dt);
        self.update_glass(s, dt);
        // a road of light in space throws up no dust
        if self.void_road.is_some() {
            self.dust.clear();
            self.stones.clear();
            return;
        }
        let back = s.rot * Vec3::Z;
        for w in &s.wheels {
            let rate = (w.slip_speed * 9.0 + (v - 8.0).max(0.0) * 0.8).min(70.0);
            if !w.on_ground || (w.surface > 1 && w.surface != crate::world::SURF_MUD) || self.stones.len() >= MAX_STONES || self.rnd() > rate * dt {
                continue;
            }
            let (a, b, c, d) = (self.rnd() - 0.5, self.rnd(), self.rnd() - 0.5, self.rnd());
            let throw = back * (0.12 * v + 0.45 * w.slip_speed) * (0.4 + 0.8 * b);
            let vel = s.vel * 0.45 + throw + Vec3::new(a * 2.4, 1.2 + 2.6 * d * (0.4 + 0.05 * v.min(20.0)), c * 2.4);
            self.stones.push((w.pos - Vec3::Y * (self.tire_r * 0.9) + back * self.tire_r * 0.6, vel, 0.008 + 0.018 * b * b, 0.0));
        }
        // spray: droplets thrown up and a mist hanging over the wake, from every wheel in the water
        if self.quality.water {
            let speed = s.vel.length();
            for i in 0..4 {
                let level = self.wheel_water[i];
                let w = &s.wheels[i];
                if level == f32::NEG_INFINITY || speed < 1.5 || w.pos.y - self.tire_r * 0.9 > level + 0.05 {
                    continue;
                }
                let n_drops = (speed * 14.0 * dt + self.rnd()) as usize;
                for _ in 0..n_drops.min(40) {
                    if self.dust.len() >= MAX_DUST { break; }
                    let (a, b, c, e) = (self.rnd() - 0.5, self.rnd(), self.rnd() - 0.5, self.rnd());
                    let out = s.rot * Vec3::new(if i % 2 == 0 { -1.0 } else { 1.0 }, 0.0, 0.0);
                    self.dust.push(Dust { pos: Vec3::new(w.pos.x, level + 0.03, w.pos.z) + out * 0.35, vel: s.vel * 0.35 + out * (1.5 + 3.5 * b) * (0.4 + speed * 0.05).min(2.0) + Vec3::new(a * 2.0, 1.5 + 4.5 * c.abs() * (0.4 + speed * 0.04).min(1.8), c * 2.0), age: 0.0, life: 0.6 + 0.9 * e, size: 0.012 + 0.032 * b * b, alpha: 0.85, spin: 0.0, seed: -3.0 - e.max(0.01) });
                }
                if self.rnd() < speed * 1.6 * dt && self.dust.len() < MAX_DUST {
                    let (a, c, e) = (self.rnd() - 0.5, self.rnd() - 0.5, self.rnd());
                    self.dust.push(Dust { pos: Vec3::new(w.pos.x, level + 0.1, w.pos.z), vel: s.vel * 0.25 + Vec3::new(a * 1.5, 0.6 + e, c * 1.5), age: 0.0, life: 1.4 + 1.2 * e, size: 0.35 + 0.3 * e, alpha: 0.16 + 0.1 * (speed / 20.0).min(1.0), spin: e * 6.28, seed: -5.0 - e.max(0.01) });
                }
            }
        }
        self.dust_acc += dt * 45.0; // up to 45 emission slots per wheel per second
        let slots = (self.dust_acc as u32).min(6);
        self.dust_acc -= self.dust_acc.floor();
        for _ in 0..slots {
            for w in &s.wheels {
                let slip = (w.slip_ratio.abs() * 2.5 + w.slip_angle.abs() * 2.0).min(1.5);
                let spinning = w.slip_ratio.abs() > 0.2;
                let speed = s.vel.length();
                let tire_smoke = w.surface == crate::world::SURF_ASPHALT && speed > 8.0 && (w.slip_angle.abs() > 0.12 || w.slip_ratio.abs() > 0.18);
                let power = ((speed - 3.0) / 22.0).clamp(0.0, 1.0) * 0.45 + slip * 0.5 * if spinning { 1.0 } else { (speed / 8.0).min(1.0) };
                if !w.on_ground || (w.surface == crate::world::SURF_ASPHALT && !tire_smoke) || self.dust.len() >= MAX_DUST || self.rnd() > power {
                    continue;
                }
                let j = Vec3::new(self.rnd() - 0.5, self.rnd(), self.rnd() - 0.5);
                let kick = s.rot * Vec3::Z * (w.slip_ratio.max(0.0) * 4.0);
                let (a, b, c, e) = (self.rnd(), self.rnd(), self.rnd(), self.rnd());
                self.dust.push(Dust {
                    pos: w.pos - Vec3::Y * (self.tire_r * 0.75) + j * 0.25,
                    vel: s.vel * if tire_smoke { 0.06 } else { 0.22 } + kick + Vec3::new(j.x * 1.8, (if tire_smoke { 1.0 } else { 0.5 }) + j.y * 1.2, j.z * 1.8),
                    age: 0.0,
                    life: if tire_smoke { 0.55 + a * 0.55 } else { 0.9 + a * 1.5 },
                    size: if tire_smoke { 0.22 + b * 0.20 } else { 0.30 + b * 0.25 },
                    alpha: (if tire_smoke { 0.15 + 0.25 * power.min(1.0) } else { 0.10 + 0.22 * power.min(1.0) }) * (0.7 + 0.6 * c),
                    spin: e * 6.28,
                    seed: if tire_smoke { -e.max(0.001) } else { e },
                });
            }
        }
        // Short exhaust backfires at high rpm on throttle lifts and limiter cuts.
        if self.car_def.body.style == crate::car_def::BodyStyle::Super && self.dust.len() + 2 < MAX_DUST {
            let limiter = self.car_def.engine.limiter_rpm;
            let popping = s.rpm > limiter * 0.78 && (s.throttle < 0.30 || s.on_limiter) && v > 10.0;
            if popping && self.rnd() < 22.0 * dt {
                let body = Mat4::from_rotation_translation(s.rot, s.pos);
                for x in [-0.15f32, 0.15] {
                    let local = Vec3::new(x, 0.43, 3.70);
                    let (life, size, spin) = (0.07 + self.rnd() * 0.055, 0.055 + self.rnd() * 0.045, self.rnd() * 6.28);
                    self.dust.push(Dust {
                        pos: body.transform_point3(local),
                        vel: s.vel * 0.28 + s.rot * Vec3::new(0.0, 0.15, 4.5),
                        age: 0.0,
                        life,
                        size,
                        alpha: 0.82,
                        spin,
                        seed: -2.0,
                    });
                }
            }
        }
    }

    /// Hits crack the windows. The laminated windscreen crazes outwards from where it was struck and
    /// stays in its frame; the toughened side and rear windows take a knock and then burst all at once
    /// into a shower of little pieces.
    fn update_glass(&mut self, s: &VehicleState, dt: f32) {
        // a repaired car (new stage, reset, new car) has new glass
        if self.damage[0] <= 0.0 && self.glass_state.iter().any(|g| g.crack > 0.0) {
            self.glass_state = Default::default();
        }
        self.ground_y = s.wheels.iter().map(|w| w.pos.y).sum::<f32>() * 0.25 - self.tire_r;
        if s.impact > 3.0 {
            let hit = s.impact - 3.0;
            for i in 0..car::GLASS_SLOTS {
                let Some(p) = self.panes[i] else { continue };
                let g = &mut self.glass_state[i];
                if i != 0 && g.crack >= 1.0 {
                    continue;
                }
                let near = (-s.impact_at.distance(p.centre) / 1.1).exp();
                let add = hit * near * if i == 0 { 0.09 } else { 0.10 };
                if add < 0.02 {
                    continue;
                }
                // the crack starts where the blow came closest, kept inside the glass
                if add > g.strongest {
                    g.strongest = add;
                    let on = s.impact_at - p.normal * (s.impact_at - p.centre).dot(p.normal);
                    let off = (on - p.centre).clamp_length_max(p.radius * 0.55);
                    g.origin = p.centre + off;
                }
                g.crack = (g.crack + add).min(if i == 0 { 1.6 } else { 1.0 });
                if i != 0 && g.crack >= 1.0 {
                    self.burst(s, p);
                }
            }
        }
        // pieces of glass: tumble, bounce once or twice, and are gone
        let gy = self.ground_y;
        for sh in &mut self.shards {
            sh.age += dt;
            sh.vel.y -= 9.81 * dt;
            sh.vel *= (-0.4 * dt).exp();
            sh.pos += sh.vel * dt;
            if sh.pos.y < gy + 0.01 && sh.vel.y < 0.0 {
                sh.pos.y = gy + 0.01;
                sh.vel = Vec3::new(sh.vel.x * 0.4, -sh.vel.y * 0.25, sh.vel.z * 0.4);
                sh.spin *= 0.3;
            }
            sh.rot = Quat::from_scaled_axis(sh.spin * dt) * sh.rot;
        }
        self.shards.retain(|sh| sh.age < 2.6);
    }

    /// A toughened window lets go: pieces over the whole pane, thrown out by the blow and the car's speed.
    fn burst(&mut self, s: &VehicleState, p: car::Pane) {
        let n_world = s.rot * p.normal;
        let tangent = p.normal.cross(Vec3::Y).normalize_or(Vec3::X);
        let up = tangent.cross(p.normal);
        for _ in 0..70 {
            if self.shards.len() >= MAX_SHARDS {
                break;
            }
            let (a, b, c, d, e) = (self.rnd() - 0.5, self.rnd() - 0.5, self.rnd(), self.rnd(), self.rnd());
            let local = p.centre + tangent * (a * p.radius * 1.4) + up * (b * p.radius * 0.9);
            let pos = s.pos + s.rot * local;
            // most fall out and down, some are flung into the cabin
            let out = if c < 0.75 { 0.5 + 2.5 * d } else { -1.5 * d };
            let vel = s.vel * 0.9 + n_world * out + Vec3::new(e - 0.5, 0.4 * d, a) * 1.6;
            let spin = Vec3::new(self.rnd() - 0.5, self.rnd() - 0.5, self.rnd() - 0.5) * 40.0;
            let rot = Quat::from_scaled_axis(Vec3::new(a, b, c) * 6.0);
            self.shards.push(Shard { pos, vel, rot, spin, age: 0.0, size: 1.0 + 1.0 * e });
        }
    }

    /// The paint gets wet in rain, from spray off a wet road and from mud, and dries in the airflow.
    /// The mud flaps swing like pendulums under the body's accelerations, bumps and the wind.
    fn update_wet_and_flaps(&mut self, s: &VehicleState, dt: f32) {
        let v = s.vel.length();
        let fx = self.fx;
        let mut gain = 0.09 * fx.rain + 0.035 * fx.wet * (v / 20.0).min(1.0);
        for w in &s.wheels {
            if w.on_ground && w.surface == crate::world::SURF_MUD {
                gain += 0.03 * (0.3 + (v / 10.0).min(1.0));
            }
            if w.on_ground && w.surface == crate::world::SURF_SNOW {
                gain += 0.004 * (v / 15.0).min(1.0);
            }
        }
        let dry = (0.010 + 0.0012 * v.min(40.0)) * (1.0 - fx.rain).max(0.0) * (1.0 - 0.6 * fx.wet);
        self.car_wet = (self.car_wet + dt * (gain * (1.05 - self.car_wet) - dry)).clamp(0.0, 1.0);

        // ---- mud flaps
        let acc = ((s.vel - self.prev_vel) / dt.max(1e-3)).clamp_length_max(60.0);
        self.prev_vel = s.vel;
        let inv = s.rot.inverse();
        // what a hanging flap feels in the car's frame: gravity minus the body's acceleration
        let g_b = inv * (Vec3::new(0.0, -9.81, 0.0) - acc);
        let air = inv * -s.vel; // wind over the car, body space (+z = blowing towards the back)
        for i in 0..self.flaps.len().min(4) {
            let (mut th, mut om) = self.flap_swing[i];
            let l = (self.flaps[i].len * 0.55).max(0.05);
            let (sn, cs) = th.sin_cos();
            // tangent of the swing (bottom moving back): body (0, sin, cos)
            let tang = g_b.y * sn + g_b.z * cs;
            let wind = air.z.max(0.0).powi(2) * 0.0045 * cs * cs;
            // the tyre in front flings grit at it on loose ground
            let wh = &s.wheels[i.min(3)];
            let kick = if wh.on_ground && wh.surface != crate::world::SURF_ASPHALT { (self.rnd() - 0.5) * (wh.slip_speed.min(12.0) * 2.5 + v.min(30.0) * 0.6) } else { 0.0 };
            let alpha = tang / l + wind / l + kick - 2.6 * om;
            om += alpha * dt;
            th += om * dt;
            // the tyre stops it swinging forward, the bodywork stops it flying up too far
            if th < -0.35 {
                th = -0.35;
                om = om.abs() * 0.3;
            }
            if th > 1.2 {
                th = 1.2;
                om = -om.abs() * 0.3;
            }
            self.flap_swing[i] = (th, om);
        }
    }

    fn dust_mesh(&self, cam: &Camera) -> Vec<DustVert> {
        let f = (cam.target - cam.eye).normalize_or_zero();
        let r = f.cross(Vec3::Y).normalize_or_zero();
        let u = r.cross(f);
        let mut order: Vec<&Dust> = self.dust.iter().collect();
        order.sort_by(|a, b| b.pos.distance_squared(cam.eye).total_cmp(&a.pos.distance_squared(cam.eye)));
        let mut out = Vec::with_capacity(order.len() * 6);
        for d in order {
            let t = d.age / d.life;
            let drop = d.seed <= -3.0 && d.seed > -5.0;
            let size = if drop { d.size } else if d.seed <= -5.0 { d.size + t.sqrt() * 0.9 } else { d.size + t.sqrt() * 2.0 };
            // fade in, fade out, and fade right in front of the lens
            let near = ((d.pos.distance(cam.eye) - 1.5) / 3.0).clamp(0.0, 1.0);
            let alpha = if drop { d.alpha * (1.0 - t * t) * near.max(0.3) } else { d.alpha * (t * 8.0).min(1.0) * (1.0 - t) * (1.0 - t) * near };
            // puffs faded out at the lens, or behind it, would still be drawn (and blended) over
            // much of the screen for nothing: that was where the big dips came from when driving
            // through dust
            if alpha < 0.004 || (d.pos - cam.eye).dot(f) < -size {
                continue;
            }
            let (sn, cs) = (d.spin + t * 0.6).sin_cos();
            for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                let p = d.pos + (r * (x * cs - y * sn) + u * (x * sn + y * cs)) * size;
                out.push(DustVert { pos: p.to_array(), uva: [x, y, alpha, d.seed] });
            }
        }
        out
    }

    /// The blast's puffs as camera-facing quads, farthest first.
    fn blast_mesh(&self, cam: &Camera) -> Vec<BlastVert> {
        if self.blast.is_empty() {
            return Vec::new();
        }
        let f = (cam.target - cam.eye).normalize_or_zero();
        let r = f.cross(Vec3::Y).normalize_or_zero();
        let u = r.cross(f);
        let mut order: Vec<&blast::Puff> = self.blast.iter().filter(|p| (p.pos - cam.eye).dot(f) > -p.size).collect();
        // the hole is drawn over the glow round its own middle, but under the disc in front of it
        let key = |p: &blast::Puff| p.pos.distance(cam.eye) - if p.kind == blast::Kind::Solid { p.size } else { 0.0 };
        order.sort_by(|a, b| key(b).total_cmp(&key(a)));
        order.truncate(MAX_BLAST);
        let mut out = Vec::with_capacity(order.len() * 6);
        for p in order {
            // a puff the camera is inside of would fill the screen: thin it out instead
            let near = ((p.pos.distance(cam.eye) - p.size * 0.6) / (p.size * 0.6)).clamp(0.0, 1.0);
            let (sn, cs) = (p.seed * 6.283).sin_cos();
            let ctr = [p.pos.x, p.pos.y, p.pos.z, p.size];
            let alb = [p.alb.x, p.alb.y, p.alb.z, p.alpha * near];
            let emit = [p.emit.x * near, p.emit.y * near, p.emit.z * near, p.open];
            let kind = match p.kind {
                blast::Kind::Smoke => 0.0,
                blast::Kind::Glow => 1.0,
                blast::Kind::Solid => 2.0,
                blast::Kind::Rock => 3.0,
            };
            let half = p.stretch.length();
            if half > 0.01 {
                // a capsule: long along its axis, turned to face us across it
                let ax = p.stretch / half;
                let across = ax.cross(p.pos - cam.eye).normalize_or(r);
                let len = half + p.size;
                let ext = [len / p.size, 0.0, 0.0, 0.0];
                for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                    let q = across * x * p.size + ax * y * len;
                    out.push(BlastVert { pos: (p.pos + q).to_array(), ctr, uv: [x, y, p.seed, kind], alb, emit, ext });
                }
                continue;
            }
            for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                let q = (r * (x * cs - y * sn) + u * (x * sn + y * cs)) * p.size;
                out.push(BlastVert { pos: (p.pos + q).to_array(), ctr, uv: [x, y, p.seed, kind], alb, emit, ext: [1.0, 0.0, 0.0, 0.0] });
            }
        }
        out
    }

    /// Orthographic light matrix covering a disc of radius `r` around `c`, snapped to whole texels.
    fn light_matrix(&self, d: Vec3, c: Vec3, r: f32) -> Mat4 {
        let x = Vec3::Y.cross(d).normalize();
        let y = d.cross(x);
        let texel = 2.0 * r / self.quality.shadow_px as f32;
        let snap = |v: f32| (v / texel).round() * texel;
        let (cx, cy, cz) = (snap(x.dot(c)), snap(y.dot(c)), d.dot(c));
        let k = 1.0 / r;
        let z = 1.0 / 440.0;
        Mat4::from_cols_array(&[x.x * k, y.x * k, -d.x * z, 0.0, x.y * k, y.y * k, -d.y * z, 0.0, x.z * k, y.z * k, -d.z * z, 0.0, -cx * k, -cy * k, 0.5 + cz * z, 1.0])
    }

    // ------------------------------------------------------------------ frame recording
    fn record(&mut self, target: &wgpu::TextureView, s: &VehicleState, cam: &Camera) -> wgpu::CommandBuffer {
        self.record_encoder(target, s, cam).finish()
    }

    fn record_encoder(&mut self, target: &wgpu::TextureView, s: &VehicleState, cam: &Camera) -> wgpu::CommandEncoder {
        let (w, h) = (self.config.width as f32, self.config.height as f32);
        let proj = proj_infinite_reverse(cam.fov_y_deg.to_radians(), w / h, 0.1);
        let view = look_at(cam.eye, cam.target);
        let vp = proj * view;
        // in the garage the "sun" is the bank of ceiling lights, nearly straight overhead
        let in_garage = self.garage;
        let in_void = self.void_road.is_some() && !in_garage;
        let sun = if in_garage { GARAGE_LIGHT.normalize() } else { self.sun };
        let time = self.start.elapsed().as_secs_f32();
        let look = (cam.target - cam.eye).normalize_or_zero();
        let csm = [self.light_matrix(sun, s.pos + look * SHADOW_R[0] * 0.35, SHADOW_R[0]), self.light_matrix(sun, cam.eye + look * SHADOW_R[1] * 0.75, SHADOW_R[1])];
        for k in 0..2 {
            self.queue.write_buffer(&self.light_bufs[k], 0, bytemuck::bytes_of(&LightU { vp: csm[k].to_cols_array_2d(), time: [time, 0.0, 0.0, 0.0] }));
        }
        let ground_y = s.wheels.iter().map(|w| w.pos.y).sum::<f32>() * 0.25 - self.tire_r;

        // contact shadow
        let fwd = s.rot * -Vec3::Z;
        let f2 = glam::Vec2::new(fwd.x, fwd.z).try_normalize().unwrap_or(glam::Vec2::new(0.0, -1.0));
        let centre = s.pos + s.rot * Vec3::new(0.0, 0.0, self.body_zc);
        let (hw0, hl0) = (self.body_size[0] * 0.5, self.body_size[2] * 0.5);
        let height_fade = (1.0 - (s.pos.y - ground_y - self.cg_height).max(0.0) * 0.8).clamp(0.15, 1.0);
        let fx = self.fx;
        let sky = &self.skies[self.sky_index()];
        let (sun_light, sky_up, sky_down) = nature::style_light(self.style, sky.sun_color, sky.amb_up, sky.amb_down);
        let overcast = |c: Vec3| c.lerp(Vec3::new(0.85, 0.95, 1.08) * c.dot(Vec3::new(0.3, 0.5, 0.2)), fx.rain * 0.8);
        let patch_snap = |v: f32| (v / nature::PATCH_STEP).round() * nature::PATCH_STEP;
        let lamp = s.pos + s.rot * Vec3::new(0.0, 0.12, self.front_z - 0.15);
        let lamp_dir = s.rot * Vec3::new(0.0, -0.075, -1.0).normalize();
        let kb = 1.0 - (-self.last_dt * 9.0).exp();
        self.ui_blur[0] += (self.ui_blur[1] - self.ui_blur[0]) * kb;
        // the warp in screen terms: where the middle of it is, and how big the hole and the bubble look
        let (warp_a, warp_b) = {
            let n = &fx.nuke;
            let cp = vp * n.fire.extend(1.0);
            let d = n.fire.distance(cam.eye).max(1.0);
            let k = 1.0 / (2.0 * d * (cam.fov_y_deg.to_radians() * 0.5).tan());
            if cp.w > 1.0 && (n.lens > 0.0 || n.ripple > 0.0 || n.swirl > 0.0 || n.pull_blur > 0.0 || n.consume > 0.0) {
                let uv = [cp.x / cp.w * 0.5 + 0.5, 0.5 - cp.y / cp.w * 0.5];
                ([uv[0], uv[1], n.hole_r * k, n.lens], [n.bubble_r * k, n.ripple, n.swirl, n.pull_blur])
            } else {
                ([0.5, 0.5, 0.0, 0.0], [0.0; 4])
            }
        };
        // the mirror camera: looking back from behind the car; mirror glass
        // looks its reflected ray up in what this camera saw
        let mirrors_on = self.quality.ssao && !in_garage && !in_void && !fx.nuke.hide_car;
        // (it sits just off the tail at head height, so our own cabin and pillars don't fill the view)
        let head = car::driver_eye(&self.car_def);
        let tail_z = self.front_z + self.body_size[2] + 0.15;
        let mirror_eye = s.pos + s.rot * Vec3::new(0.0, head.y, tail_z);
        let mirror_cam = Camera { eye: mirror_eye, target: mirror_eye + s.rot * Vec3::new(0.0, -0.06, 1.0), fov_y_deg: MIRROR_FOV };
        let mirror_aspect = MIRROR_W as f32 / MIRROR_H as f32;
        let mirror_vp = proj_infinite_reverse(MIRROR_FOV.to_radians(), mirror_aspect, 0.1) * look_at(mirror_cam.eye, mirror_cam.target);
        let globals = Globals {
            view_proj: vp.to_cols_array_2d(),
            inv_view_proj: sky_basis(cam, w / h).to_cols_array_2d(),
            eye: [cam.eye.x, cam.eye.y, cam.eye.z, time],
            sun_dir: [sun.x, sun.y, sun.z, self.ui_blur[0]],
            sun_color: (sun_light * (1.0 - 0.82 * fx.rain)).extend(0.0).to_array(),
            car_color: [self.car_color[0], self.car_color[1], self.car_color[2], self.car_mud],
            shadow_a: [centre.x, centre.z, f2.x, f2.y],
            shadow_b: [self.damage[0], self.damage[1], ground_y, if fx.nuke.hide_car { 0.0 } else { 0.8 * height_fade }],
            shadow_c: [hw0, hl0, self.tire_r, self.snow],
            screen: [w, h, if self.srgb { 1.0 } else { 0.0 }, if self.preset == Preset::Potato { 0.0 } else { ((1.0 - self.scale) * 1.6).clamp(0.0, 0.8) }],
            amb_up: (overcast(sky_up) + Vec3::new(1.0, 1.1, 1.5) * fx.flash).extend(0.0).to_array(),
            amb_down: overcast(sky_down).extend(0.0).to_array(),
            csm: csm.map(|m| m.to_cols_array_2d()),
            wx: [fx.rain, fx.wet, self.night(), fx.flash],
            patch_c: [patch_snap(s.pos.x), patch_snap(s.pos.z), nature::PATCH_HALF, fx.inside as u8 as f32],
            lamp_p: [lamp.x, lamp.y, lamp.z, if fx.lights { if self.night() > 0.5 { 5.0 } else { 0.9 } } else { 0.0 }],
            lamp_d: lamp_dir.extend(self.car_wet).to_array(),
            mot: [fx.cam_vel.x, fx.cam_vel.y, fx.cam_vel.z, ((fx.cam_vel.length() - 18.0) / 30.0).clamp(0.0, 1.0)],
            qual: [1.0 / self.quality.shadow_px as f32, if !self.quality.shadows { -1.0 } else { self.quality.wide_pcf as u8 as f32 }, self.quality.shafts as u8 as f32, self.quality.speed_blur as u8 as f32],
            qual2: [self.quality.view, self.quality.soft_shadows as u8 as f32, self.scale, self.quality.bloom_boost as u8 as f32],
            sea: [crate::world::SEA_LEVEL, self.sea, self.grid.0, self.grid.1],
            glass: self.glass_state.map(|g| [g.origin.x, g.origin.y, g.origin.z, g.crack]),
            decals: self.decal_rows,
            blast_d: {
                let d = (fx.nuke.fire - cam.eye).normalize_or_zero();
                [d.x, d.y, d.z, fx.nuke.whiteout]
            },
            blast_c: fx.nuke.light_here.extend(0.0).to_array(),
            blast_o: fx.nuke.fire.extend(fx.nuke.fire_r).to_array(),
            blast_l: fx.nuke.light_1km.extend(fx.nuke.haze_clear).to_array(),
            cine: [fx.nuke.fringe, fx.nuke.grain, fx.nuke.armed, fx.nuke.fade],
            warp_a,
            warp_b,
            tint: fx.nuke.tint.extend(fx.nuke.tint_k).to_array(),
            warp_c: [fx.nuke.consume, if self.quality.ssao { AO_STRENGTH } else { 0.0 }, fx.check_engine, 0.0],
            water: [(self.quality.water && self.has_water) as u8 as f32, 1.6 + 0.9 * fx.rain, 0.0, 0.0],
            wake: {
                let mut a = [[0.0f32; 4]; WAKES];
                for (d, w) in a.iter_mut().zip(self.wakes.iter()) {
                    *d = *w;
                }
                a
            },
            mirror_vp: mirror_vp.to_cols_array_2d(),
            mirror: [mirrors_on as u8 as f32, mirror_eye.x, mirror_eye.y, mirror_eye.z],
            dash: [s.vel.length() * 3.6, s.rpm / self.hud.car.redline.max(1.0), s.gear as f32, self.plain],
            style: [self.style as f32, 0.0, 0.0, 0.0],
        };
        let globals = if in_garage {
            // indoors: no weather, no fog, no sky; even light from above and a dark floor below
            Globals {
                sun_color: [3.1, 3.0, 2.85, 0.0],
                amb_up: [0.85, 0.85, 0.9, 0.0],
                amb_down: [0.22, 0.21, 0.2, 0.0],
                car_color: [self.car_color[0], self.car_color[1], self.car_color[2], 0.0],
                shadow_c: [hw0, hl0, self.tire_r, 0.0],
                wx: [0.0; 4],
                style: [0.0; 4],
                patch_c: [0.0; 4],
                lamp_p: [0.0; 4],
                lamp_d: lamp_dir.extend(0.0).to_array(),
                mot: [0.0; 4],
                // sea.y < 0 marks the garage (sea.zw stay the map size)
                sea: [crate::world::SEA_LEVEL, -1.0, self.grid.0, self.grid.1],
                ..globals
            }
        } else if in_void {
            // space: a hard white star for a sun, faint violet light from everywhere else, no weather
            Globals {
                sun_color: [2.7, 2.6, 2.5, 0.0],
                amb_up: [0.16, 0.13, 0.26, 0.0],
                amb_down: [0.07, 0.05, 0.12, 0.0],
                wx: [0.0; 4],
                style: [0.0; 4],
                patch_c: [0.0; 4],
                // sea.y < -1.5 marks the void
                sea: [crate::world::SEA_LEVEL, -2.0, self.grid.0, self.grid.1],
                ..globals
            }
        } else {
            globals
        };
        self.queue.write_buffer(&self.globals_buf, 0, bytemuck::bytes_of(&globals));
        if mirrors_on {
            let mg = Globals {
                view_proj: mirror_vp.to_cols_array_2d(),
                inv_view_proj: sky_basis(&mirror_cam, mirror_aspect).to_cols_array_2d(),
                eye: [mirror_eye.x, mirror_eye.y, mirror_eye.z, time],
                screen: [MIRROR_W as f32, MIRROR_H as f32, globals.screen[2], 0.0],
                mot: [0.0; 4],
                warp_c: [globals.warp_c[0], 0.0, 0.0, 0.0],
                mirror: [0.0; 4],
                ..globals
            };
            self.queue.write_buffer(&self.mirror_globals_buf, 0, bytemuck::bytes_of(&mg));
        }

        // car instances: body + 4 wheels
        let body_m = Mat4::from_rotation_translation(s.rot, s.pos);
        let mut insts = [Instance::new(body_m, [self.car_color[0], self.car_color[1], self.car_color[2], car::lights(s.brake, s.gear < 0, if fx.lights { 1.0 } else { 0.0 })]); CAR_INSTS];
        for i in 0..4 {
            let wh = &s.wheels[i];
            // the tyre flattens under load, so the hub sits that much lower
            let squash = if wh.on_ground { (wh.load / 180_000.0).clamp(0.0, 0.05) } else { 0.0 };
            let hide = if self.car_def.body.style == crate::car_def::BodyStyle::Boat { 0.0 } else { 1.0 };
            let m = Mat4::from_translation(wh.pos - Vec3::Y * squash) * Mat4::from_quat(s.rot) * Mat4::from_rotation_y(-wh.steer_angle) * Mat4::from_rotation_x(-wh.spin_angle) * Mat4::from_scale(Vec3::splat(hide));
            let heat = if self.car_def.body.style == crate::car_def::BodyStyle::Super { self.brake_heat } else { 0.0 };
            insts[i + 1] = Instance::new(m, [1.0, 1.0, heat, squash]);
        }
        let turn = (s.wheels[0].steer_angle + s.wheels[1].steer_angle) * 4.5;
        insts[5] = Instance::new(body_m * car::steering_wheel_matrix(&self.car_def, turn), [1.0; 4]);
        // only the van has a cabin to sit him in
        self.driving = self.walker.is_none() && self.car_def.body.style == crate::car_def::BodyStyle::Van && !in_garage && !in_void && !fx.nuke.hide_car;
        if self.driving {
            if s.gear as i8 != self.shift.0 {
                self.shift = (s.gear as i8, time);
            }
            let t = ((time - self.shift.1) / 0.7).clamp(0.0, 1.0);
            let eye = car::driver_eye(&self.car_def);
            let d = figure::Drive {
                hips: eye + Vec3::new(0.0, -0.72, 0.12),
                wheel: car::steering_wheel_matrix(&self.car_def, turn) * Mat4::from_translation(Vec3::Z * self.wheel_rim.1),
                radius: self.wheel_rim.0,
                turn,
                shifter: car::steering_wheel_mount(&self.car_def).0 + Vec3::new(0.32, -0.05, -0.08),
                reach: (t * std::f32::consts::PI).sin().max(0.0).powf(0.6),
            };
            let mut m = match &self.climb {
                Some(c) => self.figure.climb(&d, c),
                None => self.figure.drive(&d),
            };
            if fx.inside && self.climb.is_none_or(|c| c.sat > 0.9) {
                // his own head is where the camera is: fold it away into his chest
                let p = m[2].transform_point3(eye + Vec3::new(0.0, -0.45, 0.1) - d.hips + self.figure.hips_rest());
                let gone = Mat4::from_cols(glam::Vec4::ZERO, glam::Vec4::ZERO, glam::Vec4::ZERO, p.extend(1.0));
                m[3] = gone;
                m[4] = gone;
            }
            self.figure.skin(&m, true, &mut self.fig_verts);
            self.queue.write_buffer(&self.fig_skin.vb, 0, bytemuck::cast_slice(&self.fig_verts));
            self.queue.write_buffer(&self.fig_inst, 0, bytemuck::cast_slice(&self.figure.driver_instances(body_m, &m, fx.inside)));
        }
        for (i, f) in self.flaps.iter().enumerate().take(4) {
            insts[6 + i] = Instance::new(body_m * Mat4::from_translation(f.hinge) * Mat4::from_rotation_x(-self.flap_swing[i].0), [1.0; 4]);
        }
        let n_flaps = 6 + self.flaps.len().min(4) as u32;
        if fx.nuke.hide_car {
            // vaporised: every part of our car folds away to nothing
            insts = [Instance::new(Mat4::from_scale_rotation_translation(Vec3::ZERO, Quat::IDENTITY, s.pos), [0.0; 4]); CAR_INSTS];
        }
        self.queue.write_buffer(&self.car_inst, 0, bytemuck::cast_slice(&insts));
        if let Some(p) = &self.walker {
            let m = self.figure.pose(p);
            self.figure.skin(&m, false, &mut self.fig_verts);
            self.queue.write_buffer(&self.fig_skin.vb, 0, bytemuck::cast_slice(&self.fig_verts));
            self.queue.write_buffer(&self.fig_inst, 0, bytemuck::cast_slice(&self.figure.instances(p, &m)));
        }
        // other cars fade out of the way when they sit right on top of ours
        let others: Vec<Instance> = self.others.iter().filter(|(p, _)| p.distance(s.pos) > 2.5).take(MAX_OTHERS).map(|(p, q)| Instance::new(Mat4::from_rotation_translation(*q, *p), [1.0, 1.0, 1.0, -1.0])).collect();
        if !others.is_empty() {
            self.queue.write_buffer(&self.car_inst, (CAR_INSTS * std::mem::size_of::<Instance>()) as u64, bytemuck::cast_slice(&others));
        }

        // other players: bodies first, then their wheels, placed where this car's wheels sit at rest
        let np = self.players.len().min(MAX_OTHERS);
        if np > 0 {
            let b = &self.car_def.body;
            let hub_y = -b.cg_height + self.car_def.tires.radius;
            let (tf, tr) = (b.track_front * 0.5, b.track_rear * 0.5);
            let hubs = [(Vec3::new(-tf, hub_y, -b.cg_to_front_axle), true), (Vec3::new(tf, hub_y, -b.cg_to_front_axle), true), (Vec3::new(-tr, hub_y, b.wheelbase - b.cg_to_front_axle), false), (Vec3::new(tr, hub_y, b.wheelbase - b.cg_to_front_axle), false)];
            let mut v = Vec::with_capacity(np * 5);
            for p in &self.players[..np] {
                let m = Mat4::from_rotation_translation(p.rot, p.pos);
                v.push(Instance::new(m, [p.color[0], p.color[1], p.color[2], car::lights(p.brake as u8 as f32, p.reverse, if p.headlights { 1.0 } else { 0.0 })]));
            }
            for p in &self.players[..np] {
                let m = Mat4::from_rotation_translation(p.rot, p.pos);
                for (hub, front) in hubs {
                    let wm = m * Mat4::from_translation(hub) * Mat4::from_rotation_y(if front { -p.steer } else { 0.0 }) * Mat4::from_rotation_x(-p.spin);
                    v.push(Instance::new(wm, [1.0, 1.0, 1.0, 0.0]));
                }
            }
            self.queue.write_buffer(&self.player_inst, 0, bytemuck::cast_slice(&v));
        }
        let np = np as u32;

        let stones: Vec<Instance> = self
            .stones
            .iter()
            .map(|st| Instance::new(Mat4::from_scale_rotation_translation(Vec3::splat(st.2), Quat::from_euler(glam::EulerRot::XYZ, st.3 * 17.0, st.2 * 900.0, st.3 * 11.0), st.0), [1.0; 4]))
            .collect();
        if !stones.is_empty() {
            self.queue.write_buffer(&self.stone_inst, 0, bytemuck::cast_slice(&stones));
        }
        // shards are not our car's glass: tint.w < -0.5 keeps the crack and wet looks off them
        let shards: Vec<Instance> = self.shards.iter().map(|sh| Instance::new(Mat4::from_scale_rotation_translation(Vec3::splat(sh.size), sh.rot, sh.pos), [1.0, 1.0, 1.0, -2.0])).collect();
        if !shards.is_empty() {
            self.queue.write_buffer(&self.shard_inst, 0, bytemuck::cast_slice(&shards));
        }

        // HUD
        let now_dt = self.last_dt;
        self.hud.quality.clear();
        let (qn, pct) = (self.preset.name().to_uppercase(), self.render_percent());
        let _ = std::fmt::Write::write_fmt(&mut self.hud.quality, format_args!("{qn}  {pct}%"));
        if self.hud.debug {
            self.hud.perf = self.perf.lines();
            self.hud.perf.push(format!("{}x{} screen, 3D at {}%   {}", self.config.width, self.config.height, self.render_percent(), self.gpu_name));
        }
        if self.no_hud {
            self.hud.b.verts.clear();
        } else {
            self.hud.build(s, now_dt, w, h, self.fps);
        }
        for u in self.hud.b.take_uploads() {
            self.queue.write_texture(
                wgpu::TexelCopyTextureInfo { texture: &self.atlas_tex, mip_level: 0, origin: wgpu::Origin3d { x: u.x, y: u.y, z: 0 }, aspect: wgpu::TextureAspect::All },
                &u.data,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(u.w), rows_per_image: None },
                wgpu::Extent3d { width: u.w, height: u.h, depth_or_array_layers: 1 },
            );
        }
        let nv = self.hud.b.verts.len().min(self.hud_cap);
        if nv > 0 {
            self.queue.write_buffer(&self.hud_vb, 0, bytemuck::cast_slice(&self.hud.b.verts[..nv]));
        }

        let dust = self.dust_mesh(cam);
        if !dust.is_empty() {
            self.queue.write_buffer(&self.dust_vb, 0, bytemuck::cast_slice(&dust));
        }
        let blast = self.blast_mesh(cam);
        if !blast.is_empty() {
            self.queue.write_buffer(&self.blast_vb, 0, bytemuck::cast_slice(&blast));
        }

        let mut enc = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("frame") });
        if self.has_water && self.quality.water {
            let dt = self.last_dt.clamp(0.0, 0.1);
            if self.ocean_t == 0.0 {
                // first sight of the water: let the foam build up and settle before the first frame
                for k in 0..24 {
                    self.ocean.step(&mut enc, &self.queue, 30.0 + k as f32 * 0.1, 0.1);
                }
                self.ocean_t = 32.4;
            }
            self.ocean_t += dt;
            self.ocean.step(&mut enc, &self.queue, self.ocean_t, dt);
            self.ocean.publish(&mut enc);
        }
        let draw = |pass: &mut wgpu::RenderPass<'_>, m: &GpuMesh, inst: &wgpu::Buffer, range: std::ops::Range<u32>| {
            if range.is_empty() || m.n == 0 {
                return;
            }
            pass.set_vertex_buffer(0, m.vb.slice(..));
            pass.set_vertex_buffer(1, inst.slice(..));
            pass.set_index_buffer(m.ib.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..m.n, 0, range);
        };

        // which copy of the car to draw: lighter ones far away, in shadows and mirrors, and on the light presets
        let full = [&self.body, &self.interior, &self.interior_lite, &self.steering, &self.wheel];
        let car_set = |lod: usize| match self.car_lods.get(..lod.min(self.car_lods.len())).and_then(|l| l.last()) {
            Some(l) => [&l.body, &l.interior, &l.interior_lite, &l.steering, &l.wheel],
            None => full,
        };
        let [own_body, own_interior, own_interior_lite, own_steering, own_wheel] = car_set(if fx.inside { self.quality.car_lod } else { car_lod(self.quality.car_lod, cam.eye.distance(s.pos)) });
        let nearest = self.players.iter().map(|p| p.pos.distance(cam.eye)).fold(f32::MAX, f32::min);
        let [player_body, .., player_wheel] = car_set(car_lod(self.quality.car_lod, nearest));
        let [far_body, .., far_wheel] = car_set(2);

        let view = self.quality.view;
        let grass = self.quality.grass.clamp(0.05, 1.0);
        let thin = |sp: &SpeciesGpu, r: &std::ops::Range<u32>| if sp.thin { r.start..r.start + ((r.end - r.start) as f32 * grass).ceil() as u32 } else { r.clone() };
        // ---- sun shadows
        for k in 0..2 {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("shadow"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment { view: &self.shadow_views[self.shadow_px_idx][k], depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }), stencil_ops: None }),
                timestamp_writes: self.perf.pass(perf::SHADOWS),
                occlusion_query_set: None,
            });
            if !self.quality.shadows || (k == 1 && !self.quality.far_shadow) {
                continue; // cleared only: the far cascade reads as fully lit
            }
            pass.set_bind_group(0, &self.light_bgs[k], &[]);
            pass.set_pipeline(&self.p_sh_mesh);
            // the near map shades the car itself, so its caster has to match what is drawn more closely
            let [far_body, .., far_wheel] = car_set(if k == 0 { self.quality.car_lod.max(1) } else { 2 });
            draw(&mut pass, far_body, &self.car_inst, 0..1);
            draw(&mut pass, far_wheel, &self.car_inst, 1..5);
            draw(&mut pass, &self.flap, &self.car_inst, 6..n_flaps);
            if self.walker.is_some() || self.climb.is_some() {
                draw(&mut pass, &self.fig_skin, &self.fig_inst, 0..1);
                for (i, part) in self.fig_lite.iter().enumerate() {
                    draw(&mut pass, part, &self.fig_inst, i as u32 + 1..i as u32 + 2);
                }
            }
            if in_garage {
                draw(&mut pass, &self.garage_props, &self.garage_inst, 0..1);
                continue;
            }
            if in_void {
                continue;
            }
            if np > 0 {
                draw(&mut pass, far_body, &self.player_inst, 0..np);
                draw(&mut pass, far_wheel, &self.player_inst, np..np * 5);
            }
            draw(&mut pass, &self.post, &self.posts.0, 0..self.posts.1);
            draw(&mut pass, &self.gate, &self.gates.0, 0..self.gates.1);
            draw(&mut pass, &self.structures, &self.world_inst.0, 0..self.world_inst.1);
            pass.set_pipeline(&self.p_sh_plant);
            for sp in &self.plants {
                for (range, c, r) in &sp.chunks {
                    let q = csm[k].transform_point3(*c);
                    let m = 1.0 + (r + 8.0) / SHADOW_R[k];
                    if c.distance(cam.eye) > sp.shadow_dist * view + r + SHADOW_R[1] * 0.5 || sp.shadow_dist == 0.0 || q.x.abs() > m || q.y.abs() > m {
                        continue;
                    }
                    // without a far cascade (the laptop presets) the near one uses the light meshes too
                    let mesh = if k == 1 || !self.quality.far_shadow { sp.lo.as_ref().unwrap_or(&sp.hi) } else { &sp.hi };
                    draw(&mut pass, mesh, &sp.inst, thin(sp, range));
                }
            }
        }

        // ---- the live mirror view: a small, cheap pass of the world behind the car
        if mirrors_on {
            if !self.pipes.iter().any(|p| p.samples == 1) {
                self.pipes.push(build_scene_pipes(&self.device, &self.scene_layout, &self.scene_module, 1));
            }
            let fr = nature::Frustum::new(&mirror_vp);
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("mirror"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &self.mirror_view, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store } })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment { view: &self.mirror_depth, depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(0.0), store: wgpu::StoreOp::Discard }), stencil_ops: None }),
                timestamp_writes: self.perf.pass(perf::MIRROR),
                occlusion_query_set: None,
            });
            pass.set_bind_group(0, &self.mirror_bgs[self.shadow_px_idx], &[]);
            let pp = self.pipes.iter().find(|p| p.samples == 1).expect("mirror pipelines");
            pass.set_pipeline(&pp.mesh);
            if np > 0 {
                draw(&mut pass, far_body, &self.player_inst, 0..np);
                draw(&mut pass, far_wheel, &self.player_inst, np..np * 5);
            }
            draw(&mut pass, &self.post, &self.posts.0, 0..self.posts.1);
            draw(&mut pass, &self.gate, &self.gates.0, 0..self.gates.1);
            draw(&mut pass, &self.structures, &self.world_inst.0, 0..self.world_inst.1);
            pass.set_pipeline(&pp.patch);
            pass.set_vertex_buffer(0, self.patch.vb.slice(..));
            pass.set_index_buffer(self.patch.ib.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..self.patch.n, 0, 0..1);
            // plants: low detail, nearer, and no grass (too small to read in a mirror)
            pass.set_pipeline(&pp.plant);
            for sp in &self.plants {
                if sp.thin {
                    continue;
                }
                for (range, c, r) in &sp.chunks {
                    let d = c.distance(mirror_eye) - r;
                    if d > sp.max_dist * 0.5 || !fr.sees(*c, *r) {
                        continue;
                    }
                    draw(&mut pass, sp.lo.as_ref().unwrap_or(&sp.hi), &sp.inst, range.clone());
                }
            }
            pass.set_pipeline(&pp.terrain_far);
            pass.set_vertex_buffer(0, self.terrain.vb.slice(..));
            pass.set_index_buffer(self.terrain.ib.slice(..), wgpu::IndexFormat::Uint32);
            for (base, c, r) in &self.terrain_chunks {
                if !fr.sees(*c, *r) {
                    continue;
                }
                let near = c.distance(s.pos) < r + nature::PATCH_HALF * 1.5;
                pass.set_pipeline(if near { &pp.terrain } else { &pp.terrain_far });
                let d = c.distance(mirror_eye) - r;
                let lod = if d < 150.0 { 1 } else { 2 };
                pass.draw_indexed(self.terrain_lods[lod].clone(), *base, 0..1);
            }
            pass.set_pipeline(&pp.sky);
            pass.draw(0..3, 0..1);
        }

        // ---- the world, in linear HDR
        {
            let fr = nature::Frustum::new(&vp);
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("main"),
                color_attachments: &[Some(match &self.targets.msaa_hdr {
                    Some(m) => wgpu::RenderPassColorAttachment { view: m, resolve_target: Some(&self.targets.hdr), ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Discard } },
                    None => wgpu::RenderPassColorAttachment { view: &self.targets.hdr, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store } },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment { view: &self.targets.depth, depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(0.0), store: if self.quality.ssao { wgpu::StoreOp::Store } else { wgpu::StoreOp::Discard } }), stencil_ops: None }),
                timestamp_writes: self.perf.pass(perf::WORLD),
                occlusion_query_set: None,
            });
            pass.set_bind_group(0, &self.bind_groups[self.shadow_px_idx], &[]);
            let pp = self.pipes.iter().find(|p| p.samples == self.quality.msaa).expect("scene pipelines");

            pass.set_pipeline(&pp.mesh);
            draw(&mut pass, own_body, &self.car_inst, 0..1);
            draw(&mut pass, &self.flap, &self.car_inst, 6..n_flaps);
            // the full cabin only from the driver's seat; from outside a cheap stand-in shows through the glass
            if fx.inside {
                draw(&mut pass, own_interior, &self.car_inst, 0..1);
            } else {
                draw(&mut pass, own_interior_lite, &self.car_inst, 0..1);
            }
            draw(&mut pass, own_steering, &self.car_inst, 5..6);
            if self.night() > 0.3 && !in_garage && !in_void {
                draw(&mut pass, &self.lightpod, &self.car_inst, 0..1);
            }
            draw(&mut pass, own_wheel, &self.car_inst, 1..5);
            if self.walker.is_some() || self.driving {
                draw(&mut pass, &self.fig_skin, &self.fig_inst, 0..1);
                // the full head only when the camera is close enough to see it
                let near = self.driving && cam.eye.distance(s.pos) < 3.0 || self.walker.as_ref().is_some_and(|p| cam.eye.distance(p.pos + Vec3::Y * 1.6) < 2.2);
                for (i, part) in if near { &self.fig_parts } else { &self.fig_lite }.iter().enumerate() {
                    draw(&mut pass, part, &self.fig_inst, i as u32 + 1..i as u32 + 2);
                }
            }
            if in_garage {
                draw(&mut pass, &self.garage_shell, &self.garage_inst, 0..1);
                draw(&mut pass, &self.garage_props, &self.garage_inst, 0..1);
                pass.set_pipeline(&pp.glass);
                draw(&mut pass, &self.glass, &self.car_inst, 0..1);
            }
            if np > 0 && !in_garage {
                draw(&mut pass, player_body, &self.player_inst, 0..np);
                draw(&mut pass, player_wheel, &self.player_inst, np..np * 5);
                if self.night() > 0.3 {
                    draw(&mut pass, &self.lightpod, &self.player_inst, 0..np);
                }
            }
            if in_garage {
                // the rest of this pass is the outside world
            } else {
            if let (true, Some(road)) = (in_void, &self.void_road) {
                draw(&mut pass, road, &self.garage_inst, 0..1);
            }
            if !in_void {
            draw(&mut pass, &self.post, &self.posts.0, 0..self.posts.1);
            draw(&mut pass, &self.gate, &self.gates.0, 0..self.gates.1);
            draw(&mut pass, &self.structures, &self.world_inst.0, 0..self.world_inst.1);

            draw(&mut pass, &self.stone, &self.stone_inst, 0..stones.len() as u32);

            // fine ground around the car, with real ruts
            pass.set_pipeline(&pp.patch);
            pass.set_vertex_buffer(0, self.patch.vb.slice(..));
            pass.set_index_buffer(self.patch.ib.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..self.patch.n, 0, 0..1);

            pass.set_pipeline(&pp.plant);
            for sp in &self.plants {
                for (range, c, r) in &sp.chunks {
                    let d = c.distance(cam.eye) - r;
                    if d > sp.max_dist * view || !fr.sees(*c, *r) {
                        continue;
                    }
                    let mesh = match &sp.lo {
                        Some(lo) if d > sp.lod_dist * view => lo,
                        _ => &sp.hi,
                    };
                    draw(&mut pass, mesh, &sp.inst, thin(sp, range));
                }
            }

            pass.set_pipeline(&pp.terrain);
            pass.set_vertex_buffer(0, self.terrain.vb.slice(..));
            pass.set_index_buffer(self.terrain.ib.slice(..), wgpu::IndexFormat::Uint32);
            for (base, c, r) in &self.terrain_chunks {
                if !fr.sees(*c, *r) {
                    continue;
                }
                // only chunks touching the fine patch need the hole cut in them
                let near = c.distance(s.pos) < r + nature::PATCH_HALF * 1.5;
                pass.set_pipeline(if near { &pp.terrain } else { &pp.terrain_far });
                let d = c.distance(cam.eye) - r;
                let lod = if d < 120.0 { 0 } else if d < 380.0 { 1 } else { 2 };
                pass.draw_indexed(self.terrain_lods[lod].clone(), *base, 0..1);
            }
            }

            // sky last: the depth test skips every pixel already covered
            pass.set_pipeline(&pp.sky);
            pass.draw(0..3, 0..1);

            pass.set_pipeline(&pp.glass);
            draw(&mut pass, &self.glass, &self.car_inst, 0..1);
            draw(&mut pass, &self.shard, &self.shard_inst, 0..shards.len() as u32);
            if !others.is_empty() {
                pass.set_pipeline(&pp.ghost);
                draw(&mut pass, far_body, &self.car_inst, CAR_INSTS as u32..(CAR_INSTS + others.len()) as u32);
            }
            if !dust.is_empty() {
                pass.set_pipeline(&pp.dust);
                pass.set_vertex_buffer(0, self.dust_vb.slice(..));
                pass.draw(0..dust.len() as u32, 0..1);
            }
            if !blast.is_empty() {
                pass.set_pipeline(&pp.blast);
                pass.set_vertex_buffer(0, self.blast_vb.slice(..));
                pass.draw(0..blast.len() as u32, 0..1);
            }
            if fx.rain > 0.02 {
                pass.set_pipeline(&pp.rain);
                pass.draw(0..(RAIN_DROPS as f32 * fx.rain) as u32 * 6, 0..1);
            }
            }
        }

        // ---- ambient occlusion from the depth buffer, at half resolution, then blurred
        let t = &self.targets;
        if self.quality.ssao {
            for (view, pipe, bg0, bg1) in [(&t.ao_raw, &self.p_ao[(self.quality.msaa > 1) as usize], &self.bind_groups[self.shadow_px_idx], Some(&t.bg_ao)), (&t.ao, &self.p_ao_blur, &t.bg_ao_raw, None)] {
                let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("ao"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment { view, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::WHITE), store: wgpu::StoreOp::Store } })],
                    depth_stencil_attachment: None,
                    timestamp_writes: self.perf.pass(perf::SHADING),
                    occlusion_query_set: None,
                });
                pass.set_pipeline(pipe);
                pass.set_bind_group(0, bg0, &[]);
                if let Some(b) = bg1 {
                    pass.set_bind_group(1, b, &[]);
                }
                pass.draw(0..3, 0..1);
            }
        }

        // ---- bloom: shrink the bright parts step by step, then blur back up
        let perf = &mut self.perf;
        let mut blit = |view: &wgpu::TextureView, pipe: &wgpu::RenderPipeline, bg: &wgpu::BindGroup, load: wgpu::LoadOp<wgpu::Color>| {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("bloom"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment { view, resolve_target: None, ops: wgpu::Operations { load, store: wgpu::StoreOp::Store } })],
                depth_stencil_attachment: None,
                timestamp_writes: perf.pass(perf::BLOOM),
                occlusion_query_set: None,
            });
            pass.set_pipeline(pipe);
            pass.set_bind_group(0, bg, &[]);
            pass.draw(0..3, 0..1);
        };
        let clear = wgpu::LoadOp::Clear(wgpu::Color::BLACK);
        blit(&t.bloom[0], &self.p_first, &t.bg_hdr, clear);
        let levels = t.bloom.len();
        for k in 1..levels {
            blit(&t.bloom[k], &self.p_down, &t.bg_bloom[k - 1], clear);
        }
        for k in (1..levels).rev() {
            blit(&t.bloom[k - 1], &self.p_up, &t.bg_bloom[k], wgpu::LoadOp::Load);
        }

        // ---- HUD layer: multisampled at window resolution, resolved to a transparent texture
        if nv > 0 {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("hud"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &t.hud_msaa, resolve_target: Some(&t.hud_tex), ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Discard } })],
                depth_stencil_attachment: None,
                timestamp_writes: self.perf.pass(perf::HUD),
                occlusion_query_set: None,
            });
            pass.set_bind_group(0, &self.bind_groups[self.shadow_px_idx], &[]);
            pass.set_pipeline(&self.p_hud);
            pass.set_bind_group(1, &self.hud_bind, &[]);
            pass.set_vertex_buffer(0, self.hud_vb.slice(..(nv * std::mem::size_of::<hud::HudVert>()) as u64));
            pass.draw(0..nv as u32, 0..1);
        }

        // ---- tone map to the window, HUD layer on top
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("post"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: target, resolve_target: None, ops: wgpu::Operations { load: clear, store: wgpu::StoreOp::Store } })],
                depth_stencil_attachment: None,
                timestamp_writes: self.perf.pass(perf::FINAL),
                occlusion_query_set: None,
            });
            pass.set_bind_group(0, &self.bind_groups[self.shadow_px_idx], &[]);
            pass.set_pipeline(&self.p_post);
            pass.set_bind_group(1, &t.bg_post, &[]);
            pass.draw(0..3, 0..1);
            if nv > 0 {
                pass.set_pipeline(&self.p_comp);
                pass.set_bind_group(0, &t.bg_hud, &[]);
                pass.draw(0..3, 0..1);
            }
        }
        self.perf.resolve(&mut enc);
        enc
    }
}

#[cfg(test)]
mod tests {
    /// The scene shader parses and validates (no GPU needed), so a shader mistake fails CI instead
    /// of the game at start-up.
    #[test]
    fn scene_shader_validates() {
        use wgpu::naga;
        let src = [include_str!("render/common.wgsl"), include_str!("render/scene.wgsl"), include_str!("render/car.wgsl"), include_str!("render/sway.wgsl"), include_str!("render/nature.wgsl"), include_str!("render/blast.wgsl")].join("\n");
        let module = naga::front::wgsl::parse_str(&src).unwrap_or_else(|e| panic!("{}", e.emit_to_string(&src)));
        naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all()).validate(&module).unwrap_or_else(|e| panic!("{}", e.emit_to_string(&src)));
    }

    /// The ambient occlusion shaders (both depth-buffer kinds), its blur and the post pass validate too.
    #[test]
    fn screen_shaders_validate() {
        use wgpu::naga;
        let common = include_str!("render/common.wgsl");
        let mut srcs: Vec<String> = ["texture_depth_2d", "texture_depth_multisampled_2d"].iter().map(|t| format!("{}\n{}", common, include_str!("render/ao.wgsl").replace("DEPTH_T", t))).collect();
        srcs.push(include_str!("render/ao_blur.wgsl").to_string());
        srcs.push(format!("{}\n{}", common, include_str!("render/post.wgsl")));
        for src in &srcs {
            let module = naga::front::wgsl::parse_str(src).unwrap_or_else(|e| panic!("{}", e.emit_to_string(src)));
            naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all()).validate(&module).unwrap_or_else(|e| panic!("{}", e.emit_to_string(src)));
        }
    }

    /// Every car in the garage builds all its meshes, with sane sizes, and its flaps hang under the body.
    #[test]
    fn every_car_builds() {
        for e in std::fs::read_dir("assets/cars").unwrap() {
            let p = e.unwrap().path();
            let def = crate::car_def::CarDef::load(&p.to_string_lossy()).unwrap();
            let body = super::car::build_body(&def);
            let glass = super::car::build_glass(&def);
            let full = super::car::build_interior(&def);
            let lite = super::car::build_interior_lite(&def);
            let flap = super::car::build_flap(&def);
            println!("{}: body {} tris, glass {}, interior {} (lite {}), flap {}", def.name, body.idx.len() / 3, glass.idx.len() / 3, full.idx.len() / 3, lite.idx.len() / 3, flap.idx.len() / 3);
            assert!(body.idx.len() > 3000 && !glass.idx.is_empty());
            // (the van's stand-in is what really shows from outside: see van.rs)
            let van = def.body.style == crate::car_def::BodyStyle::Van;
            assert!(van || lite.idx.len() * 3 < full.idx.len(), "{}: lite interior should be much lighter", def.name);
            for v in body.verts.iter() {
                let [x, y, z] = v.pos;
                assert!(x.is_finite() && y.is_finite() && z.is_finite());
                assert!(x.abs() < def.body.size[0] * 0.75 && y.abs() < def.body.size[1] * 1.6 && z.abs() < def.body.size[2] * 0.75, "{}: vertex {:?} outside the car", def.name, v.pos);
            }
            for f in super::car::flap_hinges(&def) {
                assert!(f.len > 0.1 && f.hinge.y - f.len > -def.body.cg_height, "{}: flap {f:?}", def.name);
            }
        }
    }
}
