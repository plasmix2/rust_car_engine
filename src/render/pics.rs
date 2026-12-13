//! Preview pictures of each stage for the stage details screen, built into the game as JPEGs and
//! packed into one texture: a row per stage, `PER_STAGE` pictures across.
use crate::stages::STAGES;

pub const PIC_W: u32 = 480;
pub const PIC_H: u32 = 270;
pub const PER_STAGE: usize = 3;
pub const ATLAS_W: u32 = PIC_W * PER_STAGE as u32;
pub const ATLAS_H: u32 = PIC_H * STAGES.len() as u32;

macro_rules! pics {
    ($($id:literal),* $(,)?) => {
        &[$(($id, [
            include_bytes!(concat!("../../assets/stages/", $id, "_1.jpg")).as_slice(),
            include_bytes!(concat!("../../assets/stages/", $id, "_2.jpg")).as_slice(),
            include_bytes!(concat!("../../assets/stages/", $id, "_3.jpg")).as_slice(),
        ])),*]
    };
}

/// (stage id, its pictures)
const PICS: &[(&str, [&[u8]; PER_STAGE])] = pics!["stage1", "ridge", "sunset", "midnight", "storm", "frozen", "coast", "island", "horseshoe", "serpent", "rocks", "openworld"];

/// The pictures as one RGBA texture, ATLAS_W x ATLAS_H; a stage without pictures stays dark grey.
pub fn build_atlas() -> Vec<u8> {
    let mut px = vec![40u8; (ATLAS_W * ATLAS_H * 4) as usize];
    for (row, st) in STAGES.iter().enumerate() {
        let Some((_, files)) = PICS.iter().find(|(id, _)| *id == st.id) else { continue };
        for (k, data) in files.iter().enumerate() {
            let mut dec = jpeg_decoder::Decoder::new(*data);
            let Ok(rgb) = dec.decode() else { continue };
            let Some(info) = dec.info() else { continue };
            if info.width as u32 != PIC_W || info.height as u32 != PIC_H || info.pixel_format != jpeg_decoder::PixelFormat::RGB24 {
                continue;
            }
            for y in 0..PIC_H {
                for x in 0..PIC_W {
                    let s = ((y * PIC_W + x) * 3) as usize;
                    let d = (((row as u32 * PIC_H + y) * ATLAS_W + k as u32 * PIC_W + x) * 4) as usize;
                    px[d..d + 3].copy_from_slice(&rgb[s..s + 3]);
                    px[d + 3] = 255;
                }
            }
        }
    }
    px
}

/// Texture coordinates of picture `k` of stage `row`, inset half a texel so neighbours never bleed.
pub fn uv(row: usize, k: usize) -> ([f32; 2], [f32; 2]) {
    let (x0, y0) = ((k as u32 * PIC_W) as f32 + 0.5, (row as u32 * PIC_H) as f32 + 0.5);
    ([x0 / ATLAS_W as f32, y0 / ATLAS_H as f32], [(x0 + PIC_W as f32 - 1.0) / ATLAS_W as f32, (y0 + PIC_H as f32 - 1.0) / ATLAS_H as f32])
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_stage_has_its_pictures() {
        let px = super::build_atlas();
        for (row, st) in crate::stages::STAGES.iter().enumerate() {
            for k in 0..super::PER_STAGE {
                let (x, y) = (k as u32 * super::PIC_W + super::PIC_W / 2, row as u32 * super::PIC_H + super::PIC_H / 2);
                let a = px[((y * super::ATLAS_W + x) * 4 + 3) as usize];
                assert_eq!(a, 255, "{} picture {} missing", st.id, k + 1);
            }
        }
    }
}
