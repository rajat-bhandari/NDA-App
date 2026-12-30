//! Signature pictures: open, clear the paper behind the ink, turn, trim, darken.
//!
//! Edits are kept as settings and applied afresh to the original each time, so
//! undo is exact and nothing gets blurrier with repeated changes.

use image::{imageops, DynamicImage, GrayImage, ImageDecoder, ImageReader, Luma, Rgba, RgbaImage};
use std::io::Cursor;

pub const MAX_FILE: usize = 20 * 1024 * 1024;
const MAX_PIXELS: u64 = 60_000_000;
const WORK_SIZE: u32 = 1400;
const PREVIEW_SIZE: u32 = 640;
const PRINT_SIZE: u32 = 1000;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Edit {
    pub remove_background: bool,
    /// How much of the paper and shadow to clear, 0 to 1.
    pub strength: f32,
    /// Ink darkness, 0 (as photographed) to 1 (solid).
    pub darkness: f32,
    /// Quarter turns to the right.
    pub quarters: u8,
    /// Fine turn in degrees, to the right.
    pub tilt: f32,
    /// Left, top, right, bottom, each 0 to 1 of the turned picture.
    pub crop: [f32; 4],
    /// Printed size, 0.4 to 1.5.
    pub scale: f32,
}

impl Default for Edit {
    fn default() -> Self {
        Edit { remove_background: false, strength: 0.5, darkness: 0.3, quarters: 0, tilt: 0.0, crop: [0.0, 0.0, 1.0, 1.0], scale: 1.0 }
    }
}

impl Edit {
    /// A quarter turn that keeps the same part of the picture selected.
    pub fn turned(mut self, right: bool) -> Self {
        let [l, t, r, b] = self.crop;
        if right {
            self.quarters = (self.quarters + 1) % 4;
            self.crop = [1.0 - b, l, 1.0 - t, r];
        } else {
            self.quarters = (self.quarters + 3) % 4;
            self.crop = [t, 1.0 - r, b, 1.0 - l];
        }
        self
    }
}

pub struct Source {
    full: RgbaImage,
    small: RgbaImage,
    /// The picture already has a see-through background.
    pub transparent: bool,
}

impl Source {
    pub fn open(bytes: &[u8]) -> Result<Source, String> {
        if bytes.is_empty() {
            return Err("This file is empty. Please choose another picture".into());
        }
        if bytes.len() > MAX_FILE {
            return Err("This picture is larger than 20 MB. Please choose a smaller one".into());
        }
        let bad = |_| "This picture cannot be opened. It may be damaged. Please choose another one".to_string();
        let reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format().map_err(|e| bad(e.into()))?;
        if reader.format().is_none() {
            return Err("This is not a PNG, JPG or WebP picture. Please choose one of those".into());
        }
        let mut decoder = reader.into_decoder().map_err(|e| match e {
            image::ImageError::Unsupported(_) => "This is not a PNG, JPG or WebP picture. Please choose one of those".to_string(),
            e => bad(e),
        })?;
        let (w, h) = decoder.dimensions();
        if w as u64 * h as u64 > MAX_PIXELS {
            return Err("This picture has too many pixels. Please choose one under 60 megapixels".into());
        }
        if w < 20 || h < 10 {
            return Err("This picture is too small to print clearly. Please choose a larger one".into());
        }
        let orientation = decoder.orientation().map_err(bad)?;
        let mut img = DynamicImage::from_decoder(decoder).map_err(bad)?;
        img = shrink(img, WORK_SIZE);
        img.apply_orientation(orientation);
        let full = img.to_rgba8();
        let clear = full.pixels().filter(|p| p[3] < 40).count();
        let seen = full.pixels().filter(|p| p[3] >= 40).count();
        if seen < 20 {
            return Err("This picture is completely see-through. Please choose another one".into());
        }
        let small = shrink(DynamicImage::ImageRgba8(full.clone()), PREVIEW_SIZE).to_rgba8();
        Ok(Source { transparent: clear * 5 > full.pixels().len(), full, small })
    }

    /// The whole turned picture, for choosing what to keep.
    pub fn preview(&self, e: &Edit) -> RgbaImage {
        turn(&clear_and_darken(&self.small, e), e)
    }

    /// The picture as it will be printed. `None` if nothing visible is left.
    pub fn result(&self, e: &Edit) -> Option<RgbaImage> {
        let cut = crop(&turn(&clear_and_darken(&self.full, e), e), e.crop)?;
        let mut cut = shrink(DynamicImage::ImageRgba8(cut), PRINT_SIZE).to_rgba8();
        tidy_hidden(&mut cut);
        Some(cut)
    }

    /// The crop that fits closely round the ink.
    pub fn trim(&self, e: &Edit) -> Option<[f32; 4]> {
        // Look at the ink alone, even when the background is being kept.
        let look = Edit { remove_background: e.remove_background || !self.transparent, ..*e };
        let img = turn(&clear_and_darken(&self.small, &look), e);
        let (w, h) = img.dimensions();
        // Rows and columns need a few inked pixels, so a speck does not count.
        let ink = |x: u32, y: u32| img.get_pixel(x, y)[3] > 110;
        let cols: Vec<bool> = (0..w).map(|x| (0..h).filter(|&y| ink(x, y)).count() >= 2).collect();
        let rows: Vec<bool> = (0..h).map(|y| (0..w).filter(|&x| ink(x, y)).count() >= 2).collect();
        let span = |v: &[bool]| Some((v.iter().position(|&b| b)?, v.iter().rposition(|&b| b)?));
        let ((x0, x1), (y0, y1)) = (span(&cols)?, span(&rows)?);
        let pad = 0.02 * w.max(h) as f32;
        let lo = |v: usize, n: u32| ((v as f32 - pad) / n as f32).max(0.0);
        let hi = |v: usize, n: u32| ((v as f32 + 1.0 + pad) / n as f32).min(1.0);
        Some([lo(x0, w), lo(y0, h), hi(x1, w), hi(y1, h)])
    }
}

/// Cuts out part of a picture. `None` if nothing visible is left.
pub fn crop(img: &RgbaImage, [l, t, r, b]: [f32; 4]) -> Option<RgbaImage> {
    let (w, h) = img.dimensions();
    let x = ((l * w as f32) as u32).min(w - 1);
    let y = ((t * h as f32) as u32).min(h - 1);
    let cw = (((r - l) * w as f32).round() as u32).clamp(1, w - x);
    let ch = (((b - t) * h as f32).round() as u32).clamp(1, h - y);
    let cut = imageops::crop_imm(img, x, y, cw, ch).to_image();
    cut.pixels().any(|p| p[3] > 40).then_some(cut)
}

pub fn to_png(img: &RgbaImage) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).expect("writing to memory");
    out.into_inner()
}

fn shrink(img: DynamicImage, size: u32) -> DynamicImage {
    if img.width().max(img.height()) <= size {
        return img;
    }
    img.resize(size, size, imageops::FilterType::Triangle)
}

fn luma(p: &Rgba<u8>) -> f32 {
    // On white, so that see-through parts count as paper.
    let a = p[3] as f32 / 255.0;
    (0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32) * a + 255.0 * (1.0 - a)
}

/// Brightness of the paper at every point, so that shadows and uneven light
/// are not mistaken for ink. Widening the light areas and then narrowing them
/// again wipes out thin dark strokes but leaves the edge of a shadow in place.
fn paper(img: &RgbaImage) -> GrayImage {
    let (w, h) = img.dimensions();
    let k = (w.max(h) as f32 / 360.0).max(1.0);
    let gray = GrayImage::from_fn(w, h, |x, y| Luma([luma(img.get_pixel(x, y)) as u8]));
    let (sw, sh) = (((w as f32 / k).round() as u32).max(1), ((h as f32 / k).round() as u32).max(1));
    let small = imageops::blur(&imageops::resize(&gray, sw, sh, imageops::FilterType::Triangle), 0.7);
    let r = 11;
    let closed = spread(&spread(&small, r, true), r, false);
    let smooth = imageops::blur(&closed, 1.0);
    imageops::resize(&smooth, w, h, imageops::FilterType::Triangle)
}

/// Brightest (or darkest) tone within `r` pixels, by rows and then by columns.
fn spread(img: &GrayImage, r: u32, brightest: bool) -> GrayImage {
    let pick = |a: u8, b: u8| if brightest { a.max(b) } else { a.min(b) };
    let (w, h) = img.dimensions();
    let rows = GrayImage::from_fn(w, h, |x, y| {
        let v = (x.saturating_sub(r)..(x + r + 1).min(w)).map(|i| img.get_pixel(i, y)[0]);
        Luma([v.reduce(pick).unwrap_or(0)])
    });
    GrayImage::from_fn(w, h, |x, y| {
        let v = (y.saturating_sub(r)..(y + r + 1).min(h)).map(|i| rows.get_pixel(x, i)[0]);
        Luma([v.reduce(pick).unwrap_or(0)])
    })
}

/// Removes connected marks that never get as dark as ink, such as the edge of
/// a shadow or a crease in the paper.
fn drop_faint_marks(img: &mut RgbaImage) {
    let (w, h) = img.dimensions();
    let mut seen = vec![false; (w * h) as usize];
    let (mut mark, mut next): (Vec<(u32, u32)>, Vec<(u32, u32)>) = (vec![], vec![]);
    for start in 0..w * h {
        if seen[start as usize] || img.get_pixel(start % w, start / w)[3] == 0 {
            continue;
        }
        seen[start as usize] = true;
        next.push((start % w, start / w));
        mark.clear();
        let mut darkest = 0;
        while let Some((x, y)) = next.pop() {
            mark.push((x, y));
            darkest = darkest.max(img.get_pixel(x, y)[3]);
            for ny in y.saturating_sub(1)..(y + 2).min(h) {
                for nx in x.saturating_sub(1)..(x + 2).min(w) {
                    let i = (ny * w + nx) as usize;
                    if !seen[i] && img.get_pixel(nx, ny)[3] > 0 {
                        seen[i] = true;
                        next.push((nx, ny));
                    }
                }
            }
        }
        if darkest < 190 {
            for &(x, y) in &mark {
                img.get_pixel_mut(x, y)[3] = 0;
            }
        }
    }
}

/// Gives see-through pixels the average ink colour. They stay invisible, the
/// ink keeps clean edges, and the file gets much smaller.
fn tidy_hidden(img: &mut RgbaImage) {
    let (mut sum, mut n) = ([0u64; 3], 0u64);
    for p in img.pixels().filter(|p| p[3] > 128) {
        for c in 0..3 {
            sum[c] += p[c] as u64;
        }
        n += 1;
    }
    if n > 0 {
        let ink = sum.map(|s| (s / n) as u8);
        for p in img.pixels_mut().filter(|p| p[3] < 4) {
            *p = Rgba([ink[0], ink[1], ink[2], 0]);
        }
    }
}

fn clear_and_darken(src: &RgbaImage, e: &Edit) -> RgbaImage {
    let mut out = src.clone();
    let dark = e.darkness.clamp(0.0, 1.0);
    if e.remove_background {
        let paper = paper(src);
        // Contrast below `low` is paper; above `high` it is solid ink.
        let low = 0.06 + 0.34 * e.strength.clamp(0.0, 1.0);
        let high = low + 0.30 - 0.18 * dark;
        for (p, bg) in out.pixels_mut().zip(paper.pixels()) {
            let bg = (bg[0] as f32).max(24.0);
            let contrast = 1.0 - (luma(p) / bg).min(1.0);
            let t = ((contrast - low) / (high - low)).clamp(0.0, 1.0);
            let alpha = t * t * (3.0 - 2.0 * t) * p[3] as f32;
            // Even out the light, then deepen the ink while keeping its colour.
            let keep = 1.0 - 0.75 * dark;
            for c in 0..3 {
                p[c] = ((p[c] as f32 * 255.0 / bg).min(255.0) * keep) as u8;
            }
            p[3] = alpha as u8;
        }
        drop_faint_marks(&mut out);
    } else if dark > 0.0 {
        // Deepen dark tones only; the paper stays as it is.
        for p in out.pixels_mut() {
            let l = luma(p) / 255.0;
            let k = 1.0 - 0.75 * dark * (1.0 - l).clamp(0.0, 1.0);
            for c in 0..3 {
                p[c] = (p[c] as f32 * k) as u8;
            }
        }
    }
    out
}

fn turn(img: &RgbaImage, e: &Edit) -> RgbaImage {
    let img = match e.quarters % 4 {
        1 => imageops::rotate90(img),
        2 => imageops::rotate180(img),
        3 => imageops::rotate270(img),
        _ => img.clone(),
    };
    if e.tilt.abs() < 0.05 {
        return img;
    }
    let (sin, cos) = e.tilt.to_radians().sin_cos();
    let (w, h) = (img.width() as f32, img.height() as f32);
    let nw = (w * cos.abs() + h * sin.abs()).ceil();
    let nh = (w * sin.abs() + h * cos.abs()).ceil();
    RgbaImage::from_fn(nw as u32, nh as u32, |x, y| {
        let (dx, dy) = (x as f32 + 0.5 - nw / 2.0, y as f32 + 0.5 - nh / 2.0);
        sample(&img, dx * cos + dy * sin + w / 2.0 - 0.5, -dx * sin + dy * cos + h / 2.0 - 0.5)
    })
}

/// Smooth lookup between pixels, weighted by opacity.
fn sample(img: &RgbaImage, x: f32, y: f32) -> Rgba<u8> {
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let mut sum = [0.0f32; 4];
    for (ox, oy, k) in [(0, 0, (1.0 - fx) * (1.0 - fy)), (1, 0, fx * (1.0 - fy)), (0, 1, (1.0 - fx) * fy), (1, 1, fx * fy)] {
        let (px, py) = (x0 as i64 + ox, y0 as i64 + oy);
        if px < 0 || py < 0 || px >= img.width() as i64 || py >= img.height() as i64 {
            continue;
        }
        let p = img.get_pixel(px as u32, py as u32);
        let a = p[3] as f32 * k;
        for c in 0..3 {
            sum[c] += p[c] as f32 * a;
        }
        sum[3] += a;
    }
    if sum[3] < 0.5 {
        return Rgba([255, 255, 255, 0]);
    }
    Rgba([(sum[0] / sum[3]) as u8, (sum[1] / sum[3]) as u8, (sum[2] / sum[3]) as u8, sum[3].round() as u8])
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A blue squiggle photographed on paper that gets dark towards the right.
    pub fn photo(w: u32, h: u32) -> RgbaImage {
        RgbaImage::from_fn(w, h, |x, y| {
            let (fx, fy) = (x as f32 / w as f32, y as f32 / h as f32);
            let shadow = if fx > 0.8 + 0.1 * fy { 45.0 } else { 0.0 };
            let light = 235.0 - 90.0 * fx - 15.0 * fy - shadow;
            let grain = ((x * 7 + y * 13) % 5) as f32;
            let wave = 0.5 + 0.18 * (fx * 28.0).sin();
            let ink = (0.25..0.75).contains(&fx) && (fy - wave).abs() < 0.018;
            let k = if ink { 0.28 } else { 1.0 };
            let blue = if ink { 0.6 } else { 1.0 };
            Rgba([((light - grain) * k) as u8, ((light - grain) * k) as u8, ((light - grain - 8.0) * blue) as u8, 255])
        })
    }

    fn is_ink(w: u32, h: u32, x: u32, y: u32) -> bool {
        let (fx, fy) = (x as f32 / w as f32, y as f32 / h as f32);
        (0.25..0.75).contains(&fx) && (fy - 0.5 - 0.18 * (fx * 28.0).sin()).abs() < 0.018
    }

    #[test]
    fn clears_shadowed_paper_and_keeps_the_ink() {
        let img = photo(600, 300);
        let s = Source::open(&to_png(&img)).unwrap();
        assert!(!s.transparent);
        let e = Edit { remove_background: true, ..Edit::default() };
        let out = s.result(&e).unwrap();
        let (mut paper, mut paper_seen, mut ink, mut ink_seen) = (0, 0, 0, 0);
        for (x, y, p) in out.enumerate_pixels() {
            if is_ink(600, 300, x, y) {
                ink += 1;
                ink_seen += (p[3] > 128) as u32;
            } else {
                paper += 1;
                paper_seen += (p[3] > 20) as u32;
            }
        }
        assert!(ink_seen * 100 > ink * 95, "{ink_seen}/{ink}");
        assert!(paper_seen * 1000 < paper * 5, "{paper_seen}/{paper}");
        // Still blue.
        let p = out.pixels().find(|p| p[3] > 250).unwrap();
        assert!(p[2] > p[0]);
        let t = s.trim(&e).unwrap();
        assert!((t[0] - 0.23).abs() < 0.03 && (t[2] - 0.77).abs() < 0.03, "{t:?}");
        assert!(t[1] > 0.2 && t[3] < 0.8, "{t:?}");
    }

    #[test]
    fn turning_moves_picture_and_crop_together() {
        let mut img = RgbaImage::from_pixel(80, 40, Rgba([255, 255, 255, 255]));
        for y in 2..8 { for x in 4..20 { img.put_pixel(x, y, Rgba([200, 0, 0, 255])); } }
        let s = Source::open(&to_png(&img)).unwrap();
        let e = Edit { darkness: 0.0, crop: [0.05, 0.05, 0.25, 0.2], ..Edit::default() };
        let mut t = e;
        for _ in 0..4 {
            t = t.turned(true);
            let out = s.result(&t).unwrap();
            assert!(out.pixels().filter(|p| p[1] == 0).count() * 10 > out.pixels().len() * 9);
        }
        assert_eq!(t.quarters, 0);
        assert!(t.crop.iter().zip(e.crop).all(|(a, b)| (a - b).abs() < 1e-5));
        let back = e.turned(true).turned(false);
        assert!(back.crop.iter().zip(e.crop).all(|(a, b)| (a - b).abs() < 1e-5));
        let tilted = s.preview(&Edit { tilt: 10.0, ..e });
        assert!(tilted.width() > 80 && tilted.get_pixel(0, 0)[3] == 0);
    }

    #[test]
    fn bad_files_are_refused_in_plain_words() {
        let good = to_png(&photo(200, 100));
        let msg = |b: &[u8]| Source::open(b).err().unwrap_or_default();
        assert!(msg(b"").contains("empty"));
        assert!(msg(b"%PDF-1.7 hello there").contains("not a PNG"));
        assert!(msg(b"just some text").contains("not a PNG"));
        assert!(msg(&good[..good.len() / 2]).contains("cannot be opened"), "{}", msg(&good[..good.len() / 2]));
        assert!(msg(&vec![0; MAX_FILE + 1]).contains("20 MB"));
        assert!(msg(&to_png(&RgbaImage::new(5, 5))).contains("too small"));
        assert!(msg(&to_png(&RgbaImage::new(50, 50))).contains("see-through"));
    }

    #[test]
    fn large_and_transparent_pictures() {
        let s = Source::open(&to_png(&photo(3000, 1500))).unwrap();
        assert_eq!(s.full.width(), WORK_SIZE);
        let mut clear = RgbaImage::new(300, 100);
        for x in 40..200 { for y in 45..50 { clear.put_pixel(x, y, Rgba([0, 0, 0, 255])); } }
        let s = Source::open(&to_png(&clear)).unwrap();
        assert!(s.transparent);
        assert!(s.trim(&Edit::default()).unwrap()[0] > 0.1);
        // Clearing the background of an already clear picture does no harm.
        let e = Edit { remove_background: true, ..Edit::default() };
        assert!(s.result(&e).unwrap().get_pixel(100, 47)[3] > 200);
        assert!(s.result(&Edit { crop: [0.8, 0.0, 1.0, 0.2], ..e }).is_none());
    }
}
