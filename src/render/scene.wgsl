// ---------------------------------------------------------------- sky
struct SkyOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) ndc: vec2<f32>,
};

@vertex
fn vs_sky(@builtin(vertex_index) i: u32) -> SkyOut {
    let x = f32((i << 1u) & 2u);
    let y = f32(i & 2u);
    var o: SkyOut;
    o.ndc = vec2<f32>(x * 2.0 - 1.0, y * 2.0 - 1.0);
    o.pos = vec4<f32>(o.ndc, 0.0, 1.0);
    return o;
}

@fragment
fn fs_sky(in: SkyOut) -> @location(0) vec4<f32> {
    let d = normalize((g.inv_view_proj * vec4<f32>(in.ndc, 1.0, 0.0)).xyz);
    if (g.sea.y < -1.5) { return vec4<f32>(finish(space_sky(d), in.pos.xy), 1.0); }
    return vec4<f32>(finish(sky_full(d), in.pos.xy), 1.0);
}

