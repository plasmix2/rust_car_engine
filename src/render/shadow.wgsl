struct Light { vp: mat4x4<f32>, time: vec4<f32> };
@group(0) @binding(0) var<uniform> l: Light;

@vertex
fn vs_mesh(@location(0) pos: vec3<f32>, @location(3) m0: vec4<f32>, @location(4) m1: vec4<f32>, @location(5) m2: vec4<f32>, @location(6) m3: vec4<f32>) -> @builtin(position) vec4<f32> {
    return l.vp * (mat4x4<f32>(m0, m1, m2, m3) * vec4<f32>(pos, 1.0));
}

@vertex
fn vs_plant(@location(0) pos: vec3<f32>, @location(2) col: vec4<f32>, @location(3) ip: vec4<f32>, @location(4) yt: vec4<f32>) -> @builtin(position) vec4<f32> {
    let c = cos(yt.x);
    let s = sin(yt.x);
    var lp = vec3<f32>(pos.x * c + pos.z * s, pos.y, -pos.x * s + pos.z * c) * ip.w;
    lp += sway(ip.xyz, lp, col.w, l.time.x);
    return l.vp * vec4<f32>(ip.xyz + lp, 1.0);
}
