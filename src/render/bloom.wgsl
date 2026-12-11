@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var smp: sampler;
struct V { @builtin(position) pos: vec4<f32>, @location(0) uv: vec2<f32> };

@vertex
fn vs(@builtin(vertex_index) i: u32) -> V {
    let uv = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    var o: V;
    o.uv = uv;
    o.pos = vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
    return o;
}

fn tap(uv: vec2<f32>) -> vec3<f32> { return textureSampleLevel(src, smp, uv, 0.0).rgb; }

fn down(uv: vec2<f32>) -> vec3<f32> {
    let t = 1.0 / vec2<f32>(textureDimensions(src));
    var c = tap(uv) * 4.0;
    c += tap(uv + t * vec2<f32>(-1.0, -1.0)) + tap(uv + t * vec2<f32>(1.0, -1.0));
    c += tap(uv + t * vec2<f32>(-1.0, 1.0)) + tap(uv + t * vec2<f32>(1.0, 1.0));
    return c / 8.0;
}

// first level: only what is brighter than a sunlit surface, clamped so one pixel cannot flicker
@fragment
fn fs_first(in: V) -> @location(0) vec4<f32> {
    let c = min(down(in.uv), vec3<f32>(30.0));
    let m = max(c.r, max(c.g, c.b));
    return vec4<f32>(c * smoothstep(1.6, 5.0, m), 1.0);
}

@fragment
fn fs_down(in: V) -> @location(0) vec4<f32> { return vec4<f32>(down(in.uv), 1.0); }

@fragment
fn fs_up(in: V) -> @location(0) vec4<f32> {
    let t = 1.0 / vec2<f32>(textureDimensions(src));
    var c = tap(in.uv) * 4.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            if (x == 0 && y == 0) { continue; }
            c += tap(in.uv + t * vec2<f32>(f32(x), f32(y))) * select(1.0, 2.0, x == 0 || y == 0);
        }
    }
    return vec4<f32>(c / 16.0, 1.0);
}

// copies the HUD layer (premultiplied alpha) over the finished frame
@fragment
fn fs_copy(in: V) -> @location(0) vec4<f32> {
    return textureSampleLevel(src, smp, in.uv, 0.0);
}
