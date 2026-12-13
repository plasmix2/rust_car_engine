//! Decals: pictures the player imports and sticks on a car's body in the garage. The pictures are
//! kept as 256 x 256 PNGs in a `decals` folder next to the game, and where each one sits on each
//! car in `decals/decals.json`, so they survive updates and restarts.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use glam::Vec3;
use serde::{Deserialize, Serialize};

/// Side of a decal picture, in pixels.
pub const PX: u32 = 256;
/// Pictures in the library (and texture layers).
pub const MAX_IMAGES: usize = 16;
/// Decals on one car.
pub const MAX_ON_CAR: usize = 8;

/// One decal stuck on a car, in the car's body space (origin at the centre of mass, -z forward).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    /// picture in the library
    pub image: usize,
    pub pos: [f32; 3],
    /// out of the panel it sits on
    pub normal: [f32; 3],
    /// turn about the normal, radians
    pub angle: f32,
    /// width in metres
    pub size: f32,
}

impl Placed {
    /// The picture's "right" along the panel: level with the ground where it can be.
    pub fn tangent(&self) -> Vec3 {
        let n = Vec3::from(self.normal).normalize_or_zero();
        let up = if n.y.abs() > 0.9 { Vec3::NEG_Z } else { Vec3::Y };
        let r = up.cross(n).normalize_or_zero();
        let u = n.cross(r);
        r * self.angle.cos() + u * self.angle.sin()
    }
}

#[derive(Serialize, Deserialize, Default)]
struct Saved {
    images: Vec<String>,
    cars: BTreeMap<String, Vec<Placed>>,
}

#[derive(Default)]
pub struct Decals {
    /// file names in the decals folder, one per picture
    pub images: Vec<String>,
    /// RGBA pixels of each picture, PX x PX
    pub pixels: Vec<Vec<u8>>,
    pub cars: BTreeMap<String, Vec<Placed>>,
    dir: Option<PathBuf>,
}

impl Decals {
    /// Load the library from `dir` (None: nothing is kept, as in the demo).
    pub fn load(dir: Option<PathBuf>) -> Self {
        let mut d = Decals { dir, ..Default::default() };
        let Some(dir) = d.dir.clone() else { return d };
        let saved: Saved = std::fs::read_to_string(dir.join("decals.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        // pictures that went missing are dropped, and decals using them with them
        let mut remap = Vec::new();
        for name in saved.images.iter().take(MAX_IMAGES) {
            match std::fs::read(dir.join(name)).ok().and_then(|b| decode(&b)) {
                Some(px) => {
                    remap.push(Some(d.images.len()));
                    d.images.push(name.clone());
                    d.pixels.push(px);
                }
                None => remap.push(None),
            }
        }
        for (car, list) in saved.cars {
            let list: Vec<Placed> = list.into_iter().filter_map(|mut p| {
                p.image = remap.get(p.image).copied().flatten()?;
                Some(p)
            }).take(MAX_ON_CAR).collect();
            if !list.is_empty() {
                d.cars.insert(car, list);
            }
        }
        d
    }

    pub fn save(&self) {
        let Some(dir) = &self.dir else { return };
        let s = Saved { images: self.images.clone(), cars: self.cars.clone() };
        if let Ok(t) = serde_json::to_string_pretty(&s) {
            let _ = std::fs::create_dir_all(dir);
            let _ = std::fs::write(dir.join("decals.json"), t);
        }
    }

    /// Add a picture (already decoded and fitted, see [`fit`]). Returns its slot, or None when
    /// the library is full.
    pub fn add(&mut self, px: Vec<u8>) -> Option<usize> {
        if self.images.len() >= MAX_IMAGES {
            return None;
        }
        let i = self.images.len();
        let name = format!("decal_{}.png", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis()));
        if let Some(dir) = &self.dir {
            let _ = std::fs::create_dir_all(dir);
            let _ = std::fs::write(dir.join(&name), encode(&px));
        }
        self.images.push(name);
        self.pixels.push(px);
        self.save();
        Some(i)
    }

    pub fn on(&self, car: &str) -> &[Placed] {
        self.cars.get(car).map_or(&[], |v| v.as_slice())
    }

    pub fn on_mut(&mut self, car: &str) -> &mut Vec<Placed> {
        self.cars.entry(car.to_string()).or_default()
    }
}

/// A library picture as a PNG file.
fn encode(px: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut e = png::Encoder::new(&mut out, PX, PX);
    e.set_color(png::ColorType::Rgba);
    e.set_depth(png::BitDepth::Eight);
    if let Ok(mut w) = e.write_header() {
        let _ = w.write_image_data(px);
    }
    out
}

/// Read a PNG or JPEG file and fit it into a PX x PX square (keeping its shape, the rest see-through).
pub fn import(path: &Path) -> Result<Vec<u8>, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("could not read it: {e}"))?;
    let (w, h, rgba) = decode_any(&bytes).ok_or("only PNG and JPEG pictures can be used")?;
    Ok(fit(w, h, &rgba))
}

/// Decode a library picture (always PX x PX).
fn decode(bytes: &[u8]) -> Option<Vec<u8>> {
    let (w, h, px) = decode_any(bytes)?;
    Some(if w == PX && h == PX { px } else { fit(w, h, &px) })
}

fn decode_any(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        let mut dec = png::Decoder::new(std::io::Cursor::new(bytes));
        dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16 | png::Transformations::ALPHA);
        let mut r = dec.read_info().ok()?;
        let mut buf = vec![0; r.output_buffer_size()?];
        let info = r.next_frame(&mut buf).ok()?;
        let (w, h) = (info.width, info.height);
        let buf = &buf[..info.buffer_size()];
        let px: Vec<u8> = match info.color_type {
            png::ColorType::Rgba => buf.to_vec(),
            png::ColorType::Rgb => buf.chunks_exact(3).flat_map(|c| [c[0], c[1], c[2], 255]).collect(),
            png::ColorType::GrayscaleAlpha => buf.chunks_exact(2).flat_map(|c| [c[0], c[0], c[0], c[1]]).collect(),
            png::ColorType::Grayscale => buf.iter().flat_map(|&g| [g, g, g, 255]).collect(),
            _ => return None,
        };
        return (px.len() == (w * h * 4) as usize).then_some((w, h, px));
    }
    if bytes.starts_with(&[0xFF, 0xD8]) {
        let mut dec = jpeg_decoder::Decoder::new(bytes);
        let px = dec.decode().ok()?;
        let info = dec.info()?;
        let (w, h) = (info.width as u32, info.height as u32);
        let px: Vec<u8> = match info.pixel_format {
            jpeg_decoder::PixelFormat::RGB24 => px.chunks_exact(3).flat_map(|c| [c[0], c[1], c[2], 255]).collect(),
            jpeg_decoder::PixelFormat::L8 => px.iter().flat_map(|&g| [g, g, g, 255]).collect(),
            _ => return None,
        };
        return Some((w, h, px));
    }
    None
}

/// Scale a picture to fit a PX square, centred, with see-through borders (box filter when shrinking).
pub fn fit(w: u32, h: u32, src: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; (PX * PX * 4) as usize];
    if w == 0 || h == 0 {
        return out;
    }
    let s = (PX as f32 / w as f32).min(PX as f32 / h as f32);
    let (dw, dh) = (((w as f32 * s).round() as u32).clamp(1, PX), ((h as f32 * s).round() as u32).clamp(1, PX));
    let (ox, oy) = ((PX - dw) / 2, (PX - dh) / 2);
    for y in 0..dh {
        for x in 0..dw {
            // the source pixels this one covers
            let (x0, x1) = ((x as f32 / s) as u32, (((x + 1) as f32 / s) as u32).max((x as f32 / s) as u32 + 1).min(w));
            let (y0, y1) = ((y as f32 / s) as u32, (((y + 1) as f32 / s) as u32).max((y as f32 / s) as u32 + 1).min(h));
            let mut acc = [0u32; 4];
            let mut n = 0;
            for sy in y0..y1 {
                for sx in x0..x1 {
                    let i = ((sy * w + sx) * 4) as usize;
                    let a = src[i + 3] as u32;
                    // weight colour by alpha so see-through edges do not go dark
                    for c in 0..3 {
                        acc[c] += src[i + c] as u32 * a;
                    }
                    acc[3] += a;
                    n += 1;
                }
            }
            let o = (((oy + y) * PX + ox + x) * 4) as usize;
            if acc[3] > 0 {
                for c in 0..3 {
                    out[o + c] = (acc[c] / acc[3]) as u8;
                }
            }
            out[o + 3] = (acc[3] / n.max(1)) as u8;
        }
    }
    out
}

/// Shrink a library picture to a menu icon of `side` pixels, over the menus' dark grey.
pub fn icon(px: &[u8], side: u32) -> Vec<u8> {
    let mut out = vec![0u8; (side * side * 4) as usize];
    let k = PX as f32 / side as f32;
    for y in 0..side {
        for x in 0..side {
            let (sx, sy) = (((x as f32 + 0.5) * k) as u32, ((y as f32 + 0.5) * k) as u32);
            let i = ((sy.min(PX - 1) * PX + sx.min(PX - 1)) * 4) as usize;
            let a = px[i + 3] as f32 / 255.0;
            // a faint checker shows where the picture is see-through
            let bg = if ((x / 10) + (y / 10)) % 2 == 0 { 46.0 } else { 34.0 };
            let o = ((y * side + x) * 4) as usize;
            for c in 0..3 {
                out[o + c] = (px[i + c] as f32 * a + bg * (1.0 - a)) as u8;
            }
            out[o + 3] = 255;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_fit_the_square_and_come_back_from_png() {
        // a wide red picture: fills the width, see-through above and below
        let (w, h) = (400u32, 100u32);
        let src: Vec<u8> = (0..w * h).flat_map(|_| [255u8, 0, 0, 255]).collect();
        let px = fit(w, h, &src);
        let at = |x: u32, y: u32| &px[((y * PX + x) * 4) as usize..((y * PX + x) * 4 + 4) as usize];
        assert_eq!(at(128, 128), &[255, 0, 0, 255]);
        assert_eq!(at(128, 10)[3], 0);
        let png = encode(&px);
        assert_eq!(decode(&png).unwrap(), px);
    }

    #[test]
    fn library_and_placements_survive_a_restart() {
        let dir = std::env::temp_dir().join(format!("apex_decals_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut d = Decals::load(Some(dir.clone()));
        let i = d.add(fit(2, 2, &[0, 255, 0, 255].repeat(4))).unwrap();
        d.on_mut("rally").push(Placed { image: i, pos: [0.9, 0.1, 0.0], normal: [1.0, 0.0, 0.0], angle: 0.0, size: 0.5 });
        d.save();
        let back = Decals::load(Some(dir.clone()));
        assert_eq!(back.images.len(), 1);
        assert_eq!(back.on("rally"), d.on("rally"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
