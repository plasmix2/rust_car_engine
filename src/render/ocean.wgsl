// FFT ocean (Tessendorf): a wind-sea spectrum evolved in time and turned into heights, sideways
// (choppy) displacement and slopes by inverse FFTs on the GPU, in three cascades of different
// patch sizes so there is detail from 250 m swells down to 3 cm ripples without visible tiling.
//
// Textures are 2D arrays of 256 x 256. Per cascade c, layer 2c holds the complex pair
// (h + i dh/dx, dh/dz + i Dx) and layer 2c+1 (Dz + i dDx/dx, dDz/dz + i dDx/dz): each IFFT of
// f + i g gives f and g at once, because every field is real.

const N: u32 = 256u;
const LOGN: u32 = 8u;
const TAU: f32 = 6.2831853;

struct OU {
    time: f32,
    dt: f32,
    chop: f32,
    foam_keep: f32,
    foam_bias: f32,
    foam_gain: f32,
    pad0: f32,
    pad1: f32,
    // patch size of each cascade (m), w unused
    size: vec4<f32>,
};

@group(0) @binding(0) var<uniform> ou: OU;

// ------------------------------------------------------------------ spectrum at time t
@group(1) @binding(0) var h0_tex: texture_2d_array<f32>;          // h0(k), conj(h0(-k))
@group(1) @binding(1) var spec_out: texture_storage_2d_array<rgba32float, write>;

fn cmul(a: vec2<f32>, b: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(a.x * b.x - a.y * b.y, a.x * b.y + a.y * b.x);
}
// i * a
fn ci(a: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(-a.y, a.x);
}

@compute @workgroup_size(16, 16, 1)
fn cs_spectrum(@builtin(global_invocation_id) id: vec3<u32>) {
    let c = id.z;
    let L = ou.size[c];
    let n = vec2<f32>(vec2<i32>(id.xy) - vec2<i32>(i32(N / 2u)));
    let k = n * TAU / L;
    let kl = length(k);
    let h0 = textureLoad(h0_tex, vec2<i32>(id.xy), i32(c), 0);
    var A = vec4<f32>(0.0);
    var B = vec4<f32>(0.0);
    if (kl > 1e-6) {
        let w = sqrt(9.81 * kl);
        let ph = w * ou.time;
        let e = vec2<f32>(cos(ph), sin(ph));
        let h = cmul(h0.xy, e) + cmul(h0.zw, vec2<f32>(e.x, -e.y));
        let kn = k / kl;
        let dhdx = ci(h) * k.x;
        let dhdz = ci(h) * k.y;
        let dx = ci(h) * kn.x;
        let dz = ci(h) * kn.y;
        let dxdx = -h * (k.x * kn.x);
        let dzdz = -h * (k.y * kn.y);
        let dxdz = -h * (k.x * kn.y);
        A = vec4<f32>(h + ci(dhdx), dhdz + ci(dx));
        B = vec4<f32>(dz + ci(dxdx), dzdz + ci(dxdz));
    }
    textureStore(spec_out, vec2<i32>(id.xy), i32(2u * c), A);
    textureStore(spec_out, vec2<i32>(id.xy), i32(2u * c + 1u), B);
}

// ------------------------------------------------------------------ inverse FFT, rows then columns
@group(1) @binding(2) var fft_src: texture_2d_array<f32>;
@group(1) @binding(3) var fft_dst: texture_storage_2d_array<rgba32float, write>;

var<workgroup> sh: array<vec4<f32>, 256>;

fn fft_line(i: u32, line: u32, layer: u32, rows: bool) {
    let rev = reverseBits(i) >> (32u - LOGN);
    var at = vec2<i32>(i32(i), i32(line));
    if (!rows) { at = vec2<i32>(i32(line), i32(i)); }
    sh[rev] = textureLoad(fft_src, at, i32(layer), 0);
    workgroupBarrier();
    for (var s = 1u; s <= LOGN; s++) {
        let half = 1u << (s - 1u);
        if (i < N / 2u) {
            let k = i & (half - 1u);
            let j = ((i >> (s - 1u)) << s) + k;
            let ang = TAU * f32(k) / f32(half * 2u);
            let w = vec2<f32>(cos(ang), sin(ang));
            let a = sh[j];
            let b = sh[j + half];
            let t = vec4<f32>(cmul(w, b.xy), cmul(w, b.zw));
            sh[j] = a + t;
            sh[j + half] = a - t;
        }
        workgroupBarrier();
    }
    textureStore(fft_dst, at, i32(layer), sh[i]);
}

@compute @workgroup_size(256, 1, 1)
fn cs_fft_rows(@builtin(local_invocation_id) lid: vec3<u32>, @builtin(workgroup_id) wid: vec3<u32>) {
    fft_line(lid.x, wid.y, wid.z, true);
}

@compute @workgroup_size(256, 1, 1)
fn cs_fft_cols(@builtin(local_invocation_id) lid: vec3<u32>, @builtin(workgroup_id) wid: vec3<u32>) {
    fft_line(lid.x, wid.y, wid.z, false);
}

// ------------------------------------------------------------------ resolve: displacement, slopes, foam
@group(1) @binding(4) var fft_res: texture_2d_array<f32>;
@group(1) @binding(5) var disp_prev: texture_2d_array<f32>;
@group(1) @binding(6) var disp_out: texture_storage_2d_array<rgba16float, write>;
@group(1) @binding(7) var deriv_out: texture_storage_2d_array<rgba16float, write>;

@compute @workgroup_size(16, 16, 1)
fn cs_resolve(@builtin(global_invocation_id) id: vec3<u32>) {
    let c = id.z;
    let p = vec2<i32>(id.xy);
    // undo the half-period shift of the centred spectrum
    let sgn = 1.0 - 2.0 * f32((id.x + id.y) & 1u);
    let A = textureLoad(fft_res, p, i32(2u * c), 0) * sgn;
    let B = textureLoad(fft_res, p, i32(2u * c + 1u), 0) * sgn;
    let h = A.x;
    let dhdx = A.y;
    let dhdz = A.z;
    let dx = A.w;
    let dz = B.x;
    let dxdx = B.y;
    let dzdz = B.z;
    let dxdz = B.w;
    let lam = ou.chop;
    // how the surface is squeezed by the sideways motion: below 1 the crests pinch, below 0 they
    // fold over and break
    let jxx = 1.0 + lam * dxdx;
    let jzz = 1.0 + lam * dzdz;
    let jxz = lam * dxdz;
    let jac = jxx * jzz - jxz * jxz;
    // foam: made where the water folds, kept and slowly thinned afterwards
    let old = textureLoad(disp_prev, p, i32(c), 0).w;
    let make = clamp((ou.foam_bias - jac) * ou.foam_gain, 0.0, 1.0);
    let foam = max(old * ou.foam_keep, make);
    textureStore(disp_out, p, i32(c), vec4<f32>(lam * dx, h, lam * dz, foam));
    textureStore(deriv_out, p, i32(c), vec4<f32>(dhdx, dhdz, lam * dxdx, lam * dzdz));
}

// ------------------------------------------------------------------ mip chain
@group(1) @binding(8) var mip_src: texture_2d_array<f32>;
@group(1) @binding(9) var mip_dst: texture_storage_2d_array<rgba16float, write>;

@compute @workgroup_size(8, 8, 1)
fn cs_mip(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = textureDimensions(mip_dst);
    if (id.x >= size.x || id.y >= size.y) { return; }
    let p = vec2<i32>(id.xy) * 2;
    let l = i32(id.z);
    let s = textureLoad(mip_src, p, l, 0) + textureLoad(mip_src, p + vec2<i32>(1, 0), l, 0) + textureLoad(mip_src, p + vec2<i32>(0, 1), l, 0) + textureLoad(mip_src, p + vec2<i32>(1, 1), l, 0);
    textureStore(mip_dst, vec2<i32>(id.xy), l, s * 0.25);
}

// ------------------------------------------------------------------ sky panorama
// Single scattering through the atmosphere (Rayleigh + Mie), worked out once per time of day into
// an equirectangular map that the sky and every reflection read.
struct SkyU {
    sun: vec4<f32>,      // direction, intensity
    tint: vec4<f32>,     // overall scale (rgb), w: night
};
@group(1) @binding(10) var<uniform> sku: SkyU;
@group(1) @binding(11) var sky_out: texture_storage_2d<rgba16float, write>;

const RE: f32 = 6360e3;
const RA: f32 = 6420e3;
const BR: vec3<f32> = vec3<f32>(5.8e-6, 13.5e-6, 33.1e-6);
const BM: f32 = 21e-6;
// ozone: absorbs orange and green, which keeps the zenith blue and sunsets red rather than yellow
const BO: vec3<f32> = vec3<f32>(0.650e-6, 1.881e-6, 0.085e-6);
fn ozone(h: f32) -> f32 {
    return max(1.0 - abs(h - 25000.0) / 15000.0, 0.0);
}

fn ray_sphere(o: vec3<f32>, d: vec3<f32>, r: f32) -> f32 {
    let b = dot(o, d);
    let c = dot(o, o) - r * r;
    let disc = b * b - c;
    if (disc < 0.0) { return -1.0; }
    return -b + sqrt(disc);
}

fn atmosphere(dir: vec3<f32>, sun: vec3<f32>) -> vec3<f32> {
    let o = vec3<f32>(0.0, RE + 2.0, 0.0);
    let d = normalize(vec3<f32>(dir.x, max(dir.y, -0.02), dir.z));
    let tmax = ray_sphere(o, d, RA);
    let steps = 32;
    var odr = 0.0;
    var odm = 0.0;
    var odo = 0.0;
    var sr = vec3<f32>(0.0);
    var sm = vec3<f32>(0.0);
    for (var i = 0; i < steps; i++) {
        // samples bunched up near the eye, where the light is scattered most
        let x = (f32(i) + 0.5) / f32(steps);
        let ds = 2.0 * tmax * x / f32(steps);
        let p = o + d * (tmax * x * x);
        let hgt = length(p) - RE;
        let hr = exp(-hgt / 8000.0) * ds;
        let hm = exp(-hgt / 1200.0) * ds;
        let ho = ozone(hgt) * ds;
        // towards the sun from here
        let tl = ray_sphere(p, sun, RA);
        let ls = 8;
        let dl = tl / f32(ls);
        var lr = 0.0;
        var lm = 0.0;
        var lo = 0.0;
        var lit = true;
        for (var j = 0; j < ls; j++) {
            let q = p + sun * (dl * (f32(j) + 0.5));
            let hq = length(q) - RE;
            if (hq < 0.0) { lit = false; break; }
            lr += exp(-hq / 8000.0) * dl;
            lm += exp(-hq / 1200.0) * dl;
            lo += ozone(hq) * dl;
        }
        if (lit) {
            let tau = BR * (odr + 0.5 * hr + lr) + BM * 1.1 * (odm + 0.5 * hm + lm) + BO * (odo + 0.5 * ho + lo);
            let att = exp(-tau);
            sr += att * hr;
            sm += att * hm;
        }
        odr += hr;
        odm += hm;
        odo += ho;
    }
    let mu = dot(d, sun);
    let pr = 3.0 / (16.0 * 3.14159) * (1.0 + mu * mu);
    let g = 0.76;
    let pm = 3.0 / (8.0 * 3.14159) * ((1.0 - g * g) * (1.0 + mu * mu)) / ((2.0 + g * g) * pow(1.0 + g * g - 2.0 * g * mu, 1.5));
    return (sr * BR * pr + sm * BM * pm) * sku.sun.w;
}

@compute @workgroup_size(8, 8, 1)
fn cs_sky(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = textureDimensions(sky_out);
    if (id.x >= size.x || id.y >= size.y) { return; }
    let u = (f32(id.x) + 0.5) / f32(size.x);
    let v = (f32(id.y) + 0.5) / f32(size.y);
    let az = u * TAU;
    // more rows near the horizon, where the sky changes fastest
    let el = (0.5 - v) * 3.14159;
    let d = vec3<f32>(cos(el) * cos(az), sin(el), cos(el) * sin(az));
    var c = atmosphere(d, normalize(sku.sun.xyz)) * sku.tint.rgb;
    // night: a faint blue glow and moonlight
    c += vec3<f32>(0.004, 0.007, 0.016) * sku.tint.w * (0.5 + 0.5 * max(d.y, 0.0));
    textureStore(sky_out, vec2<i32>(id.xy), vec4<f32>(c, 1.0));
}
