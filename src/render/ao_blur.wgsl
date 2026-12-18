// The ambient occlusion's blur (see ao.wgsl), in a module of its own because it binds a
// different texture in the same slot.
struct AV { @builtin(position) pos: vec4<f32>, @location(0) uv: vec2<f32> };

@vertex
fn vs_ao(@builtin(vertex_index) i: u32) -> AV {
    let uv = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    var o: AV;
    o.uv = uv;
    o.pos = vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
    return o;
}

// Blur: a 4x4 average (the size of the rotation pattern) that skips pixels at a very different
// distance, so the shade does not bleed over the edges of things.
@group(0) @binding(0) var ao_src: texture_2d<f32>;

@fragment
fn fs_ao_blur(in: AV) -> @location(0) vec4<f32> {
    let dim = vec2<i32>(textureDimensions(ao_src));
    let pc = vec2<i32>(in.pos.xy);
    let c = textureLoad(ao_src, pc, 0);
    var acc = 0.0;
    var wsum = 0.0;
    for (var y = -2; y <= 1; y++) {
        for (var x = -2; x <= 1; x++) {
            let s = textureLoad(ao_src, clamp(pc + vec2<i32>(x, y), vec2<i32>(0), dim - 1), 0);
            let w = 1.0 - smoothstep(0.02, 0.08, abs(s.y - c.y) / max(c.y, 0.1));
            acc += s.x * w;
            wsum += w;
        }
    }
    return vec4<f32>(acc / max(wsum, 1e-3), c.y, 0.0, 1.0);
}
