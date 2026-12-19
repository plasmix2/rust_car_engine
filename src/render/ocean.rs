//! FFT ocean and sky, worked out on the GPU (see ocean.wgsl).
//!
//! Waves: a JONSWAP wind sea plus a long swell, spread around the wind direction, sampled into
//! three 256 x 256 cascades of different patch sizes (so nothing visibly repeats) and evolved
//! each frame with inverse FFTs. The result is displacement (choppy, so crests are sharp and
//! troughs wide), slopes for the normals, and foam that builds up where the crests fold and
//! fades out over a few seconds. Mip-mapped, so distant water is filtered instead of shimmering.
//!
//! Sky: single scattering through the atmosphere, worked out once per time of day into a
//! panorama that the sky, the reflections and the haze all read.
use glam::{Vec2, Vec3};

pub const N: u32 = 256;
/// patch size of each cascade (m); keep in step with OCEAN_L in water.wgsl
pub const SIZES: [f32; 3] = [233.0, 37.3, 6.93];
pub const MIPS: u32 = 9;
pub const SKY_W: u32 = 512;
pub const SKY_H: u32 = 256;
const LAYERS: u32 = 3;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct OU {
    time: f32,
    dt: f32,
    chop: f32,
    foam_keep: f32,
    foam_bias: f32,
    foam_gain: f32,
    pad: [f32; 2],
    size: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct SkyU {
    sun: [f32; 4],
    tint: [f32; 4],
}

pub struct Ocean {
    ou: wgpu::Buffer,
    sky_u: wgpu::Buffer,
    bg_ou: wgpu::BindGroup,
    bg_spec: wgpu::BindGroup,
    bg_rows: wgpu::BindGroup,
    bg_cols: wgpu::BindGroup,
    bg_resolve: [wgpu::BindGroup; 2],
    bg_mips: [Vec<wgpu::BindGroup>; 3],
    bg_sky: wgpu::BindGroup,
    p_spec: wgpu::ComputePipeline,
    p_rows: wgpu::ComputePipeline,
    p_cols: wgpu::ComputePipeline,
    p_resolve: wgpu::ComputePipeline,
    p_mip: wgpu::ComputePipeline,
    p_sky: wgpu::ComputePipeline,
    /// which displacement texture holds the newest frame
    pub cur: usize,
    pub disp_v: [wgpu::TextureView; 2],
    pub deriv_v: wgpu::TextureView,
    disp_t: [wgpu::Texture; 2],
    read_t: wgpu::Texture,
    /// the newest displacement/foam, in a texture that stays put (for the game's bind group)
    pub read_v: wgpu::TextureView,
    pub sky_v: wgpu::TextureView,
    sky_done: Option<usize>,
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((self.0 >> 40) as f32 + 0.5) / (1u64 << 24) as f32
    }
    fn gauss(&mut self) -> Vec2 {
        let a = self.next();
        let b = self.next();
        let r = (-2.0 * a.ln()).sqrt();
        Vec2::new(r * (std::f32::consts::TAU * b).cos(), r * (std::f32::consts::TAU * b).sin())
    }
}

/// JONSWAP: energy per unit of angular frequency for wind speed `u` (m/s) blowing over `fetch` (m)
fn jonswap(w: f32, u: f32, fetch: f32, gamma: f32) -> f32 {
    let g = 9.81f32;
    let alpha = 0.076 * (u * u / (fetch * g)).powf(0.22);
    let wp = 22.0 * (g * g / (u * fetch)).powf(1.0 / 3.0);
    let s = if w <= wp { 0.07 } else { 0.09 };
    let r = (-(w - wp).powi(2) / (2.0 * s * s * wp * wp)).exp();
    alpha * g * g / w.powi(5) * (-1.25 * (wp / w).powi(4)).exp() * gamma.powf(r)
}

fn peak(u: f32, fetch: f32) -> f32 {
    22.0 * (9.81f32 * 9.81 / (u * fetch)).powf(1.0 / 3.0)
}

/// directional spreading cos^2s(θ/2), normalised over the circle
fn spread(theta: f32, s: f32) -> f32 {
    let f = |t: f32| (t * 0.5).cos().abs().powf(2.0 * s);
    let mut sum = 0.0;
    let n = 128;
    for i in 0..n {
        let t = -std::f32::consts::PI + (i as f32 + 0.5) / n as f32 * std::f32::consts::TAU;
        sum += f(t);
    }
    f(theta) / (sum * std::f32::consts::TAU / n as f32)
}

/// One sea state: wind sea + swell, both running towards the shore (-z).
struct Sea {
    u: f32,
    fetch: f32,
    dir: Vec2,
    swell_u: f32,
    swell_fetch: f32,
    swell_dir: Vec2,
    swell_amt: f32,
}

fn spectrum(sea: &Sea, k: Vec2) -> f32 {
    let kl = k.length();
    if kl < 1e-5 {
        return 0.0;
    }
    let g = 9.81f32;
    let w = (g * kl).sqrt();
    let dwdk = g / (2.0 * w);
    let theta = |d: Vec2| {
        let c = (k.dot(d) / kl).clamp(-1.0, 1.0);
        c.acos()
    };
    // wind sea: narrow around the peak, wider for the short chop
    let wp = peak(sea.u, sea.fetch);
    let s = if w <= wp { 9.0 * (w / wp).powi(5) } else { 9.0 * (w / wp).powf(-2.5) }.max(1.0);
    let wind = jonswap(w, sea.u, sea.fetch, 3.3) * spread(theta(sea.dir), s);
    // swell: long, low and very regular
    let sw = jonswap(w, sea.swell_u, sea.swell_fetch, 6.0) * spread(theta(sea.swell_dir), 28.0) * sea.swell_amt;
    // tiny waves die from surface tension; nothing shorter than ~4 cm
    let damp = (-(kl * 0.012).powi(2)).exp();
    (wind + sw) * dwdk / kl * damp
}

/// h0(k) and conj(h0(-k)) for every cascade, each limited to its own band of wavenumbers so no
/// wave is counted twice. Returns the data and the significant wave height it makes.
fn initial(sea: &Sea, hs: f32) -> Vec<[f32; 4]> {
    let n = N as usize;
    let mut out = vec![[0f32; 4]; n * n * LAYERS as usize];
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    // band edges between cascades
    let cut = [0.0, std::f32::consts::TAU / SIZES[1] * 6.0, std::f32::consts::TAU / SIZES[2] * 6.0, f32::INFINITY];
    let mut var = 0.0f64;
    for c in 0..LAYERS as usize {
        let l = SIZES[c];
        let dk = std::f32::consts::TAU / l;
        // the plain h0 grid first
        let mut h0 = vec![Vec2::ZERO; n * n];
        for y in 0..n {
            for x in 0..n {
                let k = Vec2::new(x as f32 - (n / 2) as f32, y as f32 - (n / 2) as f32) * dk;
                let kl = k.length();
                let g = rng.gauss();
                if kl < cut[c] || kl >= cut[c + 1] {
                    continue;
                }
                let p = spectrum(sea, k) * dk * dk;
                h0[y * n + x] = g * (p * 0.5).sqrt();
            }
        }
        for y in 0..n {
            for x in 0..n {
                let a = h0[y * n + x];
                let mx = (n - x) % n;
                let my = (n - y) % n;
                let b = h0[my * n + mx];
                var += (a.length_squared() + b.length_squared()) as f64 * 0.5;
                out[c * n * n + y * n + x] = [a.x, a.y, b.x, -b.y];
            }
        }
    }
    // every k and its mirror are both summed above; each pair adds |h0(k)|^2 + |h0(-k)|^2
    let now = 4.0 * (var as f32).sqrt();
    let s = hs / now.max(1e-6);
    eprintln!("[water_demo] ocean: Hs {now:.2} m from the spectrum, scaled to {hs:.2} m; wind sea peak {:.1} s, {:.0} m", std::f32::consts::TAU / peak(sea.u, sea.fetch), 9.81 * (std::f32::consts::TAU / peak(sea.u, sea.fetch)).powi(2) / std::f32::consts::TAU);
    // The swell sets the wave height; the short wind waves are lifted on top, because the
    // spectrum alone is too smooth up close (a real 10 m/s sea has slopes of ~0.16 rms).
    let gain = [1.0, 2.0, 2.8];
    for (i, v) in out.iter_mut().enumerate() {
        let g = gain[i / (n * n)];
        for e in v.iter_mut() {
            *e *= s * g;
        }
    }
    // slope and squeeze statistics per cascade (for tuning foam and roughness)
    if std::env::var("OCEAN_DEBUG").is_ok() {
        for c in 0..LAYERS as usize {
            let dk = std::f32::consts::TAU / SIZES[c];
            let (mut ms, mut mj) = (0.0f64, 0.0f64);
            for y in 0..n {
                for x in 0..n {
                    let k = Vec2::new(x as f32 - (n / 2) as f32, y as f32 - (n / 2) as f32) * dk;
                    let v = out[c * n * n + y * n + x];
                    let e = ((v[0] * v[0] + v[1] * v[1] + v[2] * v[2] + v[3] * v[3]) * 0.5) as f64;
                    ms += (k.x * k.x) as f64 * e;
                    if k.length() > 0.0 {
                        mj += ((k.x * k.x / k.length()) as f64).powi(2) * e;
                    }
                }
            }
            eprintln!("[ocean] cascade {c}: slope x rms {:.3}, dDx/dx rms {:.3}", ms.sqrt(), mj.sqrt());
        }
    }
    out
}

// ---- the atmosphere on the CPU, only to scale the sky panorama to the scene's light
const RE: f32 = 6360e3;
const RA: f32 = 6420e3;
const BR: Vec3 = Vec3::new(5.8e-6, 13.5e-6, 33.1e-6);
const BM: f32 = 21e-6;
const BO: Vec3 = Vec3::new(0.650e-6, 1.881e-6, 0.085e-6);
fn ozone(h: f32) -> f32 {
    (1.0 - (h - 25000.0).abs() / 15000.0).max(0.0)
}

fn ray_sphere(o: Vec3, d: Vec3, r: f32) -> f32 {
    let b = o.dot(d);
    let c = o.dot(o) - r * r;
    let disc = b * b - c;
    if disc < 0.0 {
        -1.0
    } else {
        -b + disc.sqrt()
    }
}

pub fn atmosphere(dir: Vec3, sun: Vec3) -> Vec3 {
    let o = Vec3::new(0.0, RE + 2.0, 0.0);
    let d = Vec3::new(dir.x, dir.y.max(-0.02), dir.z).normalize();
    let tmax = ray_sphere(o, d, RA);
    let steps = 32;
    let (mut odr, mut odm, mut odo) = (0.0, 0.0, 0.0);
    let (mut sr, mut sm) = (Vec3::ZERO, Vec3::ZERO);
    for i in 0..steps {
        let x = (i as f32 + 0.5) / steps as f32;
        let ds = 2.0 * tmax * x / steps as f32;
        let p = o + d * (tmax * x * x);
        let hgt = p.length() - RE;
        let hr = (-hgt / 8000.0).exp() * ds;
        let hm = (-hgt / 1200.0).exp() * ds;
        let ho = ozone(hgt) * ds;
        let tl = ray_sphere(p, sun, RA);
        let ls = 8;
        let dl = tl / ls as f32;
        let (mut lr, mut lm, mut lo) = (0.0, 0.0, 0.0);
        let mut lit = true;
        for j in 0..ls {
            let q = p + sun * (dl * (j as f32 + 0.5));
            let hq = q.length() - RE;
            if hq < 0.0 {
                lit = false;
                break;
            }
            lr += (-hq / 8000.0).exp() * dl;
            lm += (-hq / 1200.0).exp() * dl;
            lo += ozone(hq) * dl;
        }
        if lit {
            let tau = BR * (odr + 0.5 * hr + lr) + Vec3::splat(BM * 1.1 * (odm + 0.5 * hm + lm)) + BO * (odo + 0.5 * ho + lo);
            let att = Vec3::new((-tau.x).exp(), (-tau.y).exp(), (-tau.z).exp());
            sr += att * hr;
            sm += att * hm;
        }
        odr += hr;
        odm += hm;
        odo += ho;
    }
    let mu = d.dot(sun);
    let pr = 3.0 / (16.0 * std::f32::consts::PI) * (1.0 + mu * mu);
    let g = 0.76f32;
    let pm = 3.0 / (8.0 * std::f32::consts::PI) * ((1.0 - g * g) * (1.0 + mu * mu)) / ((2.0 + g * g) * (1.0 + g * g - 2.0 * g * mu).powf(1.5));
    sr * BR * pr + sm * BM * pm
}

fn tv(v: &wgpu::TextureView) -> wgpu::BindingResource<'_> {
    wgpu::BindingResource::TextureView(v)
}

/// The sea's starting spectrum (worked out once, shared by the GPU and the CPU copy).
pub fn h0_data() -> &'static [[f32; 4]] {
    static H0: std::sync::OnceLock<Vec<[f32; 4]>> = std::sync::OnceLock::new();
    H0.get_or_init(|| {
        let sea = Sea { u: 10.0, fetch: 150_000.0, dir: Vec2::new(0.22, -1.0).normalize(), swell_u: 14.0, swell_fetch: 900_000.0, swell_dir: Vec2::new(-0.12, -1.0).normalize(), swell_amt: 0.35 };
        initial(&sea, 1.5)
    })
}

/// The few hundred strongest waves of the two long cascades, summed on the CPU so the car can
/// float on the same swell that is drawn (the fine chop is left out; it barely moves a car).
pub struct SeaCpu {
    // k (rad/m), omega, h0(k), conj(h0(-k)), cascade
    waves: Vec<(Vec2, f32, Vec2, Vec2, usize)>,
}

impl SeaCpu {
    pub fn new() -> SeaCpu {
        let h0 = h0_data();
        let n = N as usize;
        let mut waves = Vec::new();
        for (c, keep) in [(0usize, 160usize), (1, 80)] {
            let dk = std::f32::consts::TAU / SIZES[c];
            let mut all: Vec<(f32, usize)> = Vec::new();
            for y in 0..n {
                for x in 0..n {
                    // one of each pair k, -k: the pair sums to twice the real part
                    let (ix, iy) = (x as i32 - n as i32 / 2, y as i32 - n as i32 / 2);
                    if iy < 0 || (iy == 0 && ix <= 0) {
                        continue;
                    }
                    let v = h0[c * n * n + y * n + x];
                    all.push((v[0] * v[0] + v[1] * v[1] + v[2] * v[2] + v[3] * v[3], y * n + x));
                }
            }
            all.sort_by(|a, b| b.0.total_cmp(&a.0));
            for &(_, i) in all.iter().take(keep) {
                let (x, y) = (i % n, i / n);
                let k = Vec2::new(x as f32 - (n / 2) as f32, y as f32 - (n / 2) as f32) * dk;
                let v = h0[c * n * n + i];
                waves.push((k, (9.81 * k.length()).sqrt(), Vec2::new(v[0], v[1]), Vec2::new(v[2], v[3]), c));
            }
        }
        SeaCpu { waves }
    }

    /// Height of the sea above its mean level at `p`, for water that gets `amp` of each cascade
    /// (see ocean_amp in water.wgsl).
    pub fn height(&self, p: Vec2, t: f32, amp: [f32; 3]) -> f32 {
        let mut h = 0.0;
        for &(k, w, a, b, c) in &self.waves {
            if amp[c] < 1e-4 {
                continue;
            }
            let (s, co) = (w * t).sin_cos();
            // h(k,t) = h0 e^{iwt} + conj(h0(-k)) e^{-iwt}
            let hk = Vec2::new(a.x * co - a.y * s + b.x * co + b.y * s, a.x * s + a.y * co - b.x * s + b.y * co);
            let ph = k.dot(p);
            let (ps, pc) = ph.sin_cos();
            h += 2.0 * (hk.x * pc - hk.y * ps) * amp[c];
        }
        h
    }
}

/// Mirror of ocean_amp in water.wgsl.
pub fn ocean_amp(open: f32, depth: f32) -> [f32; 3] {
    let ss = |a: f32, b: f32, x: f32| {
        let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    let mix = |a: f32, b: f32| a + (b - a) * open;
    let sh0 = ss(0.0, 3.5, depth) * (1.0 + 0.4 * (1.0 - ss(2.0, 10.0, depth)));
    [mix(0.0, 1.0) * sh0, mix(0.07, 1.0) * ss(0.0, 1.2, depth), mix(0.42, 1.0) * ss(0.0, 0.2, depth)]
}

impl Ocean {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Ocean {
        use wgpu::util::DeviceExt;
        use wgpu::TextureUsages as U;
        let h0 = h0_data();
        let size3 = |layers: u32| wgpu::Extent3d { width: N, height: N, depth_or_array_layers: layers };
        let h0_tex = device.create_texture_with_data(
            queue,
            &wgpu::TextureDescriptor { label: Some("ocean h0"), size: size3(LAYERS), mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format: wgpu::TextureFormat::Rgba32Float, usage: U::TEXTURE_BINDING, view_formats: &[] },
            wgpu::util::TextureDataOrder::LayerMajor,
            bytemuck::cast_slice(h0),
        );
        let arr = wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() };
        let h0_v = h0_tex.create_view(&arr);
        let big = |label: &str| device.create_texture(&wgpu::TextureDescriptor { label: Some(label), size: size3(LAYERS * 2), mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format: wgpu::TextureFormat::Rgba32Float, usage: U::TEXTURE_BINDING | U::STORAGE_BINDING, view_formats: &[] });
        let spec = big("ocean spectrum");
        let tmp = big("ocean fft rows");
        let res = big("ocean fft");
        let spec_v = spec.create_view(&arr);
        let tmp_v = tmp.create_view(&arr);
        let res_v = res.create_view(&arr);
        let small = |label: &str| device.create_texture(&wgpu::TextureDescriptor { label: Some(label), size: size3(LAYERS), mip_level_count: MIPS, sample_count: 1, dimension: wgpu::TextureDimension::D2, format: wgpu::TextureFormat::Rgba16Float, usage: U::TEXTURE_BINDING | U::STORAGE_BINDING | U::COPY_SRC, view_formats: &[] });
        let disp = [small("ocean displacement a"), small("ocean displacement b")];
        let deriv = small("ocean slopes");
        let read_t = device.create_texture(&wgpu::TextureDescriptor { label: Some("ocean displacement read"), size: size3(LAYERS), mip_level_count: MIPS, sample_count: 1, dimension: wgpu::TextureDimension::D2, format: wgpu::TextureFormat::Rgba16Float, usage: U::TEXTURE_BINDING | U::COPY_DST, view_formats: &[] });
        let read_v = read_t.create_view(&arr);
        let mip_view = |t: &wgpu::Texture, m: u32| t.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), base_mip_level: m, mip_level_count: Some(1), ..Default::default() });
        let disp_v = [disp[0].create_view(&arr), disp[1].create_view(&arr)];
        let deriv_v = deriv.create_view(&arr);
        let sky = device.create_texture(&wgpu::TextureDescriptor { label: Some("sky panorama"), size: wgpu::Extent3d { width: SKY_W, height: SKY_H, depth_or_array_layers: 1 }, mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format: wgpu::TextureFormat::Rgba16Float, usage: U::TEXTURE_BINDING | U::STORAGE_BINDING, view_formats: &[] });
        let sky_v = sky.create_view(&Default::default());

        let cs = wgpu::ShaderStages::COMPUTE;
        let ent = |binding: u32, ty: wgpu::BindingType| wgpu::BindGroupLayoutEntry { binding, visibility: cs, ty, count: None };
        let uni = wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None };
        let tex = wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: false }, view_dimension: wgpu::TextureViewDimension::D2Array, multisampled: false };
        let sto = |format: wgpu::TextureFormat, dim: wgpu::TextureViewDimension| wgpu::BindingType::StorageTexture { access: wgpu::StorageTextureAccess::WriteOnly, format, view_dimension: dim };
        let f32a = sto(wgpu::TextureFormat::Rgba32Float, wgpu::TextureViewDimension::D2Array);
        let f16a = sto(wgpu::TextureFormat::Rgba16Float, wgpu::TextureViewDimension::D2Array);
        let bgl = |label: &str, e: &[wgpu::BindGroupLayoutEntry]| device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some(label), entries: e });
        let bgl_ou = bgl("ocean u", &[ent(0, uni)]);
        let bgl_spec = bgl("ocean spectrum", &[ent(0, tex), ent(1, f32a)]);
        let bgl_fft = bgl("ocean fft", &[ent(2, tex), ent(3, f32a)]);
        let bgl_res = bgl("ocean resolve", &[ent(4, tex), ent(5, tex), ent(6, f16a), ent(7, f16a)]);
        let bgl_mip = bgl("ocean mip", &[ent(8, tex), ent(9, f16a)]);
        let bgl_sky = bgl("sky", &[ent(10, uni), ent(11, sto(wgpu::TextureFormat::Rgba16Float, wgpu::TextureViewDimension::D2))]);

        let ou = device.create_buffer(&wgpu::BufferDescriptor { label: Some("ocean u"), size: std::mem::size_of::<OU>() as u64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let sky_u = device.create_buffer(&wgpu::BufferDescriptor { label: Some("sky u"), size: std::mem::size_of::<SkyU>() as u64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let bg = |layout: &wgpu::BindGroupLayout, e: &[(u32, wgpu::BindingResource)]| {
            let entries: Vec<wgpu::BindGroupEntry> = e.iter().map(|(b, r)| wgpu::BindGroupEntry { binding: *b, resource: r.clone() }).collect();
            device.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout, entries: &entries })
        };
        let bg_ou = bg(&bgl_ou, &[(0, ou.as_entire_binding())]);
        let bg_spec = bg(&bgl_spec, &[(0, tv(&h0_v)), (1, tv(&spec_v))]);
        let bg_rows = bg(&bgl_fft, &[(2, tv(&spec_v)), (3, tv(&tmp_v))]);
        let bg_cols = bg(&bgl_fft, &[(2, tv(&tmp_v)), (3, tv(&res_v))]);
        let d0 = [mip_view(&disp[0], 0), mip_view(&disp[1], 0)];
        let dv0 = mip_view(&deriv, 0);
        // resolve k writes displacement k and reads the other one (last frame's foam)
        let bg_resolve = [0usize, 1].map(|k| bg(&bgl_res, &[(4, tv(&res_v)), (5, tv(&d0[1 - k])), (6, tv(&d0[k])), (7, tv(&dv0))]));
        let mips_of = |t: &wgpu::Texture| (1..MIPS).map(|m| bg(&bgl_mip, &[(8, tv(&mip_view(t, m - 1))), (9, tv(&mip_view(t, m)))])).collect::<Vec<_>>();
        let bg_mips = [mips_of(&disp[0]), mips_of(&disp[1]), mips_of(&deriv)];
        let bg_sky = bg(&bgl_sky, &[(10, sky_u.as_entire_binding()), (11, tv(&sky_v))]);

        let sm = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("ocean"), source: wgpu::ShaderSource::Wgsl(include_str!("ocean.wgsl").into()) });
        let pipe = |entry: &str, l1: &wgpu::BindGroupLayout| {
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &[&bgl_ou, l1], push_constant_ranges: &[] });
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor { label: Some(entry), layout: Some(&layout), module: &sm, entry_point: Some(entry), compilation_options: Default::default(), cache: None })
        };
        Ocean {
            p_spec: pipe("cs_spectrum", &bgl_spec),
            p_rows: pipe("cs_fft_rows", &bgl_fft),
            p_cols: pipe("cs_fft_cols", &bgl_fft),
            p_resolve: pipe("cs_resolve", &bgl_res),
            p_mip: pipe("cs_mip", &bgl_mip),
            p_sky: pipe("cs_sky", &bgl_sky),
            ou,
            sky_u,
            bg_ou,
            bg_spec,
            bg_rows,
            bg_cols,
            bg_resolve,
            bg_mips,
            bg_sky,
            cur: 0,
            disp_v,
            deriv_v,
            disp_t: disp,
            read_t,
            read_v,
            sky_v,
            sky_done: None,
        }
    }

    /// Move the sea on to `time` and fold new foam into the old.
    pub fn step(&mut self, enc: &mut wgpu::CommandEncoder, queue: &wgpu::Queue, time: f32, dt: f32) {
        let u = OU {
            time,
            dt,
            chop: 1.15,
            // foam thins out over ~2 s once the crest has passed
            foam_keep: (-dt.max(0.0) / 1.6f32).exp(),
            foam_bias: 0.82,
            foam_gain: 4.0,
            pad: [0.0; 2],
            size: [SIZES[0], SIZES[1], SIZES[2], 0.0],
        };
        queue.write_buffer(&self.ou, 0, bytemuck::bytes_of(&u));
        let k = 1 - self.cur;
        let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("ocean"), timestamp_writes: None });
        pass.set_bind_group(0, &self.bg_ou, &[]);
        pass.set_pipeline(&self.p_spec);
        pass.set_bind_group(1, &self.bg_spec, &[]);
        pass.dispatch_workgroups(N / 16, N / 16, LAYERS);
        pass.set_pipeline(&self.p_rows);
        pass.set_bind_group(1, &self.bg_rows, &[]);
        pass.dispatch_workgroups(1, N, LAYERS * 2);
        pass.set_pipeline(&self.p_cols);
        pass.set_bind_group(1, &self.bg_cols, &[]);
        pass.dispatch_workgroups(1, N, LAYERS * 2);
        pass.set_pipeline(&self.p_resolve);
        pass.set_bind_group(1, &self.bg_resolve[k], &[]);
        pass.dispatch_workgroups(N / 16, N / 16, LAYERS);
        pass.set_pipeline(&self.p_mip);
        for t in [k, 2] {
            for (m, b) in self.bg_mips[t].iter().enumerate() {
                let s = (N >> (m + 1)).max(1);
                pass.set_bind_group(1, b, &[]);
                pass.dispatch_workgroups(s.div_ceil(8), s.div_ceil(8), LAYERS);
            }
        }
        drop(pass);
        self.cur = k;
    }

    /// Copy the frame just made into `read_v`'s texture.
    pub fn publish(&self, enc: &mut wgpu::CommandEncoder) {
        for m in 0..MIPS {
            let s = (N >> m).max(1);
            fn at(t: &wgpu::Texture, m: u32) -> wgpu::TexelCopyTextureInfo<'_> { wgpu::TexelCopyTextureInfo { texture: t, mip_level: m, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All } }
            enc.copy_texture_to_texture(at(&self.disp_t[self.cur], m), at(&self.read_t, m), wgpu::Extent3d { width: s, height: s, depth_or_array_layers: LAYERS });
        }
    }

    /// Work out the sky panorama for a time of day (only when it changes). `scale` maps the
    /// atmosphere's output to the scene's light units.
    pub fn sky(&mut self, enc: &mut wgpu::CommandEncoder, queue: &wgpu::Queue, tod: usize, sun: Vec3, scale: Vec3, night: f32) {
        if self.sky_done == Some(tod) {
            return;
        }
        self.sky_done = Some(tod);
        let u = SkyU { sun: [sun.x, sun.y, sun.z, 1.0], tint: [scale.x, scale.y, scale.z, night] };
        queue.write_buffer(&self.sky_u, 0, bytemuck::bytes_of(&u));
        let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("sky"), timestamp_writes: None });
        pass.set_bind_group(0, &self.bg_ou, &[]);
        pass.set_pipeline(&self.p_sky);
        pass.set_bind_group(1, &self.bg_sky, &[]);
        pass.dispatch_workgroups(SKY_W / 8, SKY_H / 8, 1);
    }
}
