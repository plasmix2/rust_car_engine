// Wind: shared by the colour and shadow passes so shadows move with their trees.
fn sway(base: vec3<f32>, lp: vec3<f32>, kind: f32, time: f32) -> vec3<f32> {
    if (kind > 2.5) { return vec3<f32>(0.0); }
    let ph = base.x * 0.13 + base.z * 0.17;
    let gust = 0.6 + 0.4 * sin(time * 0.5 + ph * 0.3);
    var k = 0.0007 * lp.y * lp.y;
    if (kind > 1.5) { k = 0.25 * max(lp.y, 0.0); }
    return vec3<f32>(sin(time * 1.6 + ph), 0.0, cos(time * 1.3 + ph * 1.3)) * k * gust;
}
