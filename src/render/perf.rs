//! Where the frame goes: processor time, time spent waiting for a picture to draw into, and
//! (where the driver can time it) how long the graphics chip spends on each part. Shown with F3.

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::Instant;

pub const PARTS: [&str; 7] = ["shadows", "mirror", "world", "shading", "bloom", "HUD", "final"];
pub const SHADOWS: usize = 0;
pub const MIRROR: usize = 1;
pub const WORLD: usize = 2;
pub const SHADING: usize = 3;
pub const BLOOM: usize = 4;
pub const HUD: usize = 5;
pub const FINAL: usize = 6;

const MAX_PASSES: u32 = 32;
const BYTES: u64 = MAX_PASSES as u64 * 2 * 8;

struct Gpu {
    set: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    read: wgpu::Buffer,
    period_ns: f32,
    /// which part each timed pass of the frame in flight belongs to
    parts: Vec<usize>,
    /// 0 free, 1 waiting for the map, 2 mapped
    state: Arc<AtomicU8>,
    recording: bool,
}

pub struct Perf {
    gpu: Option<Gpu>,
    /// smoothed milliseconds
    pub frame: f32,
    pub cpu: f32,
    pub wait: f32,
    pub parts: [f32; 7],
    started: Instant,
    encode_ms: f32,
}

fn smooth(v: &mut f32, x: f32) {
    *v = if *v == 0.0 { x } else { *v + (x - *v) * 0.08 };
}

impl Perf {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let gpu = device.features().contains(wgpu::Features::TIMESTAMP_QUERY).then(|| {
            let buf = |usage| device.create_buffer(&wgpu::BufferDescriptor { label: Some("timing"), size: BYTES, usage, mapped_at_creation: false });
            Gpu {
                set: device.create_query_set(&wgpu::QuerySetDescriptor { label: Some("timing"), ty: wgpu::QueryType::Timestamp, count: MAX_PASSES * 2 }),
                resolve: buf(wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC),
                read: buf(wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST),
                period_ns: queue.get_timestamp_period(),
                parts: Vec::new(),
                state: Arc::new(AtomicU8::new(0)),
                recording: false,
            }
        });
        Perf { gpu, frame: 0.0, cpu: 0.0, wait: 0.0, parts: [0.0; 7], started: Instant::now(), encode_ms: 0.0 }
    }

    /// Call before recording a frame: collects the last timings and starts new ones if free.
    pub fn begin(&mut self, device: &wgpu::Device) {
        self.started = Instant::now();
        let Some(g) = &mut self.gpu else { return };
        let _ = device.poll(wgpu::Maintain::Poll);
        if g.state.load(Ordering::Acquire) == 2 {
            let mut sum = [0.0f32; 7];
            {
                let data = g.read.slice(..).get_mapped_range();
                let t: &[u64] = bytemuck::cast_slice(&data);
                for (i, &p) in g.parts.iter().enumerate() {
                    sum[p] += t[i * 2 + 1].saturating_sub(t[i * 2]) as f32 * g.period_ns / 1e6;
                }
            }
            g.read.unmap();
            g.state.store(0, Ordering::Release);
            for (v, x) in self.parts.iter_mut().zip(sum) {
                smooth(v, x);
            }
        }
        g.recording = g.state.load(Ordering::Acquire) == 0;
        if g.recording {
            g.parts.clear();
        }
    }

    /// `timestamp_writes` for the next render pass, counted under `part`.
    pub fn pass(&mut self, part: usize) -> Option<wgpu::RenderPassTimestampWrites<'_>> {
        let g = self.gpu.as_mut()?;
        if !g.recording || g.parts.len() >= MAX_PASSES as usize {
            return None;
        }
        let i = g.parts.len() as u32;
        g.parts.push(part);
        Some(wgpu::RenderPassTimestampWrites { query_set: &g.set, beginning_of_pass_write_index: Some(i * 2), end_of_pass_write_index: Some(i * 2 + 1) })
    }

    /// Call after the last pass, before the encoder is finished.
    pub fn resolve(&mut self, enc: &mut wgpu::CommandEncoder) {
        let Some(g) = &self.gpu else { return };
        if g.recording && !g.parts.is_empty() {
            enc.resolve_query_set(&g.set, 0..g.parts.len() as u32 * 2, &g.resolve, 0);
            enc.copy_buffer_to_buffer(&g.resolve, 0, &g.read, 0, BYTES);
        }
    }

    /// Call once the frame is submitted. `wait_ms` is what getting the window's picture took,
    /// `other_ms` the game's own work since the last frame (driving, ground, camera).
    pub fn end(&mut self, frame_ms: f32, other_ms: f32, wait_ms: f32) {
        self.encode_ms = self.started.elapsed().as_secs_f32() * 1000.0;
        smooth(&mut self.frame, frame_ms);
        smooth(&mut self.cpu, other_ms + self.encode_ms);
        smooth(&mut self.wait, wait_ms);
        let Some(g) = &mut self.gpu else { return };
        if g.recording && !g.parts.is_empty() {
            g.recording = false;
            g.state.store(1, Ordering::Release);
            let state = g.state.clone();
            g.read.slice(..).map_async(wgpu::MapMode::Read, move |r| state.store(if r.is_ok() { 2 } else { 0 }, Ordering::Release));
        }
    }

    fn gpu_total(&self) -> f32 {
        self.parts.iter().sum()
    }

    /// The readout, one line each.
    pub fn lines(&self) -> Vec<String> {
        let gpu = self.gpu_total();
        let limit = if gpu > 0.0 {
            if gpu > self.cpu { "GRAPHICS CHIP" } else { "PROCESSOR" }
        } else if self.wait > self.cpu {
            "GRAPHICS CHIP (or screen refresh)"
        } else {
            "PROCESSOR"
        };
        let mut out = vec![
            format!("LIMIT: {limit}"),
            format!("frame {:.1} ms   processor {:.1} ms   waiting {:.1} ms", self.frame, self.cpu, self.wait),
        ];
        if gpu > 0.0 {
            let mut p: Vec<(usize, f32)> = self.parts.iter().copied().enumerate().collect();
            p.sort_by(|a, b| b.1.total_cmp(&a.1));
            out.push(format!("graphics {gpu:.1} ms, most costly first:"));
            out.extend(p.into_iter().filter(|p| p.1 > 0.05).map(|(i, ms)| format!("  {:8} {ms:6.1} ms", PARTS[i])));
        } else {
            out.push("this driver cannot time the graphics chip".into());
        }
        out
    }
}
