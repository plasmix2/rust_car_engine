// Screen-space ambient occlusion, worked out at half resolution from the depth buffer.
// Where things meet (tyres on the road, a rock in the grass, the foot of a tree, the car's sills,
// the gaps between a crown's clumps) less of the sky's light gets in, so those places go darker.
// The texture DEPTH_T is filled in when the shader is made: a plain or a multisampled depth texture.
@group(1) @binding(0) var depth_t: DEPTH_T;

struct AV { @builtin(position) pos: vec4<f32>, @location(0) uv: vec2<f32> };

@vertex
fn vs_ao(@builtin(vertex_index) i: u32) -> AV {
    let uv = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    var o: AV;
    o.uv = uv;
    o.pos = vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
    return o;
}

fn depth_at(p: vec2<i32>) -> f32 {
    let dim = vec2<i32>(textureDimensions(depth_t));
    return textureLoad(depth_t, clamp(p, vec2<i32>(0), dim - 1), 0);
}

// the world position seen through a depth-buffer pixel. The projection is reverse-Z with an
// infinite far plane and the near plane at 0.1 m (render.rs proj_infinite_reverse), so depth is
// simply 0.1 / distance along the view axis; g.inv_view_proj is the sky's basis, which turns a
// screen position into a direction one unit along that axis.
const NEAR: f32 = 0.1;

fn world_at(p: vec2<i32>, d: f32) -> vec3<f32> {
    let dim = vec2<f32>(textureDimensions(depth_t));
    let uv = (vec2<f32>(p) + 0.5) / dim;
    let dir = (g.inv_view_proj * vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 1.0, 0.0)).xyz;
    return g.eye.xyz + dir * (NEAR / max(d, 1e-7));
}

const AO_N: i32 = 12;

@fragment
fn fs_ao(in: AV) -> @location(0) vec4<f32> {
    let dim = vec2<f32>(textureDimensions(depth_t));
    let pc = vec2<i32>(in.uv * dim);
    let d = depth_at(pc);
    // the sky (reverse depth: nothing drawn is 0)
    if (d <= 0.0) { return vec4<f32>(1.0, 60000.0, 0.0, 1.0); }
    let P = world_at(pc, d);
    let dist = length(P - g.eye.xyz);
    // the surface's normal from its neighbours, taking the nearer side so edges stay clean
    let pr = world_at(pc + vec2<i32>(1, 0), depth_at(pc + vec2<i32>(1, 0)));
    let pl = world_at(pc - vec2<i32>(1, 0), depth_at(pc - vec2<i32>(1, 0)));
    let pu = world_at(pc + vec2<i32>(0, 1), depth_at(pc + vec2<i32>(0, 1)));
    let pd = world_at(pc - vec2<i32>(0, 1), depth_at(pc - vec2<i32>(0, 1)));
    let dx = select(P - pl, pr - P, length(pr - P) < length(P - pl));
    let dy = select(P - pd, pu - P, length(pu - P) < length(P - pd));
    var N = normalize(cross(dy, dx));
    if (dot(N, g.eye.xyz - P) < 0.0) { N = -N; }
    // radius: about a metre near the camera, growing a little with distance so far-off forest
    // still gets some shape
    let R = clamp(0.55 + dist * 0.012, 0.55, 3.0);
    // a basis round the normal, turned by a 4x4 interleaved pattern the blur then averages out
    let t0 = normalize(select(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 0.0, 1.0), abs(N.x) > 0.8) - N * dot(N, select(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 0.0, 1.0), abs(N.x) > 0.8)));
    let b0 = cross(N, t0);
    let cell = vec2<f32>(vec2<i32>(in.pos.xy) % vec2<i32>(4));
    let rot = (cell.x * 4.0 + cell.y) / 16.0 * 6.2831853 + hash21(cell) * 0.4;
    let cs = cos(rot);
    let sn = sin(rot);
    let T = t0 * cs + b0 * sn;
    let B = cross(N, T);
    var occ = 0.0;
    for (var k = 0; k < AO_N; k++) {
        let fk = f32(k) + 0.5;
        // points spread over the hemisphere (spiral), denser near the middle
        let a = fk * 2.39996323;
        let r = sqrt(fk / f32(AO_N));
        let h = sqrt(1.0 - r * r) * 0.85 + 0.15;
        let s = mix(0.2, 1.0, fk / f32(AO_N));
        let q = P + (T * cos(a) * r + B * sin(a) * r + N * h) * R * s;
        let c = g.view_proj * vec4<f32>(q, 1.0);
        if (c.w <= 0.0) { continue; }
        let suv = vec2<f32>(c.x, -c.y) / c.w * 0.5 + 0.5;
        if (any(suv < vec2<f32>(0.0)) || any(suv > vec2<f32>(1.0))) { continue; }
        let sp = vec2<i32>(suv * dim);
        let sd = depth_at(sp);
        if (sd <= 0.0) { continue; }
        let S = world_at(sp, sd);
        // occluded if what is drawn there sits in front of the sample point, and is near enough
        // to really shade us (a tree 30 m behind a post does not darken the post)
        let in_front = length(S - g.eye.xyz) < length(q - g.eye.xyz) - 0.03 * R;
        let near = smoothstep(0.0, 1.0, R / max(length(S - P), 1e-3));
        occ += select(0.0, near, in_front);
    }
    var ao = 1.0 - occ / f32(AO_N);
    // fade it out in the far distance, where it would only add noise
    ao = mix(ao, 1.0, smoothstep(250.0, 400.0, dist));
    return vec4<f32>(ao, dist, 0.0, 1.0);
}

