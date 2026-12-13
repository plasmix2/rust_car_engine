//! Preview pictures of each stage for the stage details screen, built into the game as JPEGs and
//! packed into one texture: a row per stage, `PER_STAGE` pictures across.
use crate::stages::STAGES;

pub const PIC_W: u32 = 480;
pub const PIC_H: u32 = 270;
pub const PER_STAGE: usize = 3;
pub const ATLAS_W: u32 = PIC_W * PER_STAGE as u32;
/// Below the stage pictures: a picture of each car (drawn by the game at start, see
/// `Renderer::draw_thumb`), then a small square of each imported decal image.
const STAGES_H: u32 = PIC_H * STAGES.len() as u32;
pub const THUMB_W: u32 = 360;
pub const THUMB_H: u32 = 202;
const THUMBS_ACROSS: u32 = ATLAS_W / THUMB_W;
pub const THUMB_SLOTS: usize = 12;
const THUMBS_H: u32 = THUMB_H * (THUMB_SLOTS as u32).div_ceil(THUMBS_ACROSS);
pub const ICON: u32 = 120;
const ICONS_ACROSS: u32 = ATLAS_W / ICON;
pub const ICON_SLOTS: usize = 24;
pub const ATLAS_H: u32 = STAGES_H + THUMBS_H + ICON * (ICON_SLOTS as u32).div_ceil(ICONS_ACROSS);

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

fn rect_uv(x: u32, y: u32, w: u32, h: u32) -> ([f32; 2], [f32; 2]) {
    let (x0, y0) = (x as f32 + 0.5, y as f32 + 0.5);
    ([x0 / ATLAS_W as f32, y0 / ATLAS_H as f32], [(x0 + w as f32 - 1.0) / ATLAS_W as f32, (y0 + h as f32 - 1.0) / ATLAS_H as f32])
}

/// Top-left texel of car picture `slot`.
pub fn thumb_at(slot: usize) -> (u32, u32) {
    let s = (slot % THUMB_SLOTS) as u32;
    ((s % THUMBS_ACROSS) * THUMB_W, STAGES_H + (s / THUMBS_ACROSS) * THUMB_H)
}
pub fn thumb_uv(slot: usize) -> ([f32; 2], [f32; 2]) {
    let (x, y) = thumb_at(slot);
    rect_uv(x, y, THUMB_W, THUMB_H)
}
/// Top-left texel of decal icon `slot`.
pub fn icon_at(slot: usize) -> (u32, u32) {
    let s = (slot % ICON_SLOTS) as u32;
    ((s % ICONS_ACROSS) * ICON, STAGES_H + THUMBS_H + (s / ICONS_ACROSS) * ICON)
}
pub fn icon_uv(slot: usize) -> ([f32; 2], [f32; 2]) {
    let (x, y) = icon_at(slot);
    rect_uv(x, y, ICON, ICON)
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
