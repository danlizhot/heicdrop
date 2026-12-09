//! Incrustation de la date et de l'heure de prise de vue dans le coin inférieur droit.

use ab_glyph::{Font, FontRef, PxScale, ScaleFont, point};
use image::{DynamicImage, Rgba, RgbaImage};

static FONT_BYTES: &[u8] = include_bytes!("../assets/DejaVuSans-Bold.ttf");

// ---------------------------------------------------------------------------
// Lecture de la date dans l'EXIF
// ---------------------------------------------------------------------------

const TAG_DATETIME: u16 = 0x0132; // IFD0 : date de modification (repli)
const TAG_EXIF_IFD: u16 = 0x8769; // pointeur vers le sous-IFD EXIF
const TAG_DATETIME_ORIGINAL: u16 = 0x9003; // date de prise de vue
const TAG_DATETIME_DIGITIZED: u16 = 0x9004;

struct Tiff<'a> {
    data: &'a [u8],
    le: bool,
}

impl<'a> Tiff<'a> {
    fn new(exif: &'a [u8]) -> Option<Self> {
        let data = exif.strip_prefix(b"Exif\0\0").unwrap_or(exif);
        let le = match data.get(0..2)? {
            b"II" => true,
            b"MM" => false,
            _ => return None,
        };
        Some(Self { data, le })
    }

    fn u16(&self, at: usize) -> Option<u16> {
        let b = self.data.get(at..at + 2)?;
        Some(if self.le { u16::from_le_bytes([b[0], b[1]]) } else { u16::from_be_bytes([b[0], b[1]]) })
    }

    fn u32(&self, at: usize) -> Option<u32> {
        let b = self.data.get(at..at + 4)?;
        let a = [b[0], b[1], b[2], b[3]];
        Some(if self.le { u32::from_le_bytes(a) } else { u32::from_be_bytes(a) })
    }

    /// Renvoie (type, nombre, position de la valeur) de l'entrée `tag` de l'IFD situé à `ifd`.
    fn find(&self, ifd: usize, tag: u16) -> Option<(u16, usize, usize)> {
        let count = self.u16(ifd)? as usize;
        for n in 0..count.min(512) {
            let e = ifd + 2 + n * 12;
            if self.u16(e)? == tag {
                let typ = self.u16(e + 2)?;
                let cnt = self.u32(e + 4)? as usize;
                let size = cnt * if typ == 3 { 2 } else if typ == 4 { 4 } else { 1 };
                let pos = if size <= 4 { e + 8 } else { self.u32(e + 8)? as usize };
                return Some((typ, cnt, pos));
            }
        }
        None
    }

    fn ascii(&self, ifd: usize, tag: u16) -> Option<String> {
        let (typ, cnt, pos) = self.find(ifd, tag)?;
        if typ != 2 {
            return None;
        }
        let raw = self.data.get(pos..pos + cnt)?;
        let s = String::from_utf8_lossy(raw).trim_end_matches('\0').trim().to_string();
        (!s.is_empty()).then_some(s)
    }
}

/// Date de prise de vue au format « AAAA-MM-JJ HH:MM », si l'EXIF en contient une valide.
pub fn photo_datetime(exif: &[u8]) -> Option<String> {
    let t = Tiff::new(exif)?;
    let ifd0 = t.u32(4)? as usize;
    let from_exif_ifd = t.find(ifd0, TAG_EXIF_IFD).and_then(|(_, _, pos)| {
        let sub = t.u32(pos)? as usize;
        t.ascii(sub, TAG_DATETIME_ORIGINAL).or_else(|| t.ascii(sub, TAG_DATETIME_DIGITIZED))
    });
    let raw = from_exif_ifd.or_else(|| t.ascii(ifd0, TAG_DATETIME))?;
    format_exif_date(&raw)
}

/// "2025:07:14 10:05:33" -> "2025-07-14 10:05"
fn format_exif_date(raw: &str) -> Option<String> {
    let b = raw.as_bytes();
    if b.len() < 16 {
        return None;
    }
    let num = |r: std::ops::Range<usize>| -> Option<u32> { raw.get(r)?.parse().ok() };
    let (y, mo, d, h, mi) = (num(0..4)?, num(5..7)?, num(8..10)?, num(11..13)?, num(14..16)?);
    if y < 1900 || !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 {
        return None; // dates vides "0000:00:00 00:00:00" ou invalides
    }
    Some(format!("{y:04}-{mo:02}-{d:02} {h:02}:{mi:02}"))
}

// ---------------------------------------------------------------------------
// Dessin
// ---------------------------------------------------------------------------

/// Dessine `text` en blanc avec un contour sombre dans le coin inférieur droit.
/// La taille s'adapte à l'image (≈ 4 % du plus petit côté).
pub fn stamp(img: &DynamicImage, text: &str) -> DynamicImage {
    let had_alpha = img.color().has_alpha();
    let mut canvas = img.to_rgba8();
    draw(&mut canvas, text);
    if had_alpha {
        DynamicImage::ImageRgba8(canvas)
    } else {
        DynamicImage::ImageRgb8(DynamicImage::ImageRgba8(canvas).to_rgb8())
    }
}

fn draw(canvas: &mut RgbaImage, text: &str) {
    let font = FontRef::try_from_slice(FONT_BYTES).expect("police intégrée valide");
    let (w, h) = canvas.dimensions();
    let short = w.min(h) as f32;
    let size = (short * 0.04).max(12.0);
    let margin = (short * 0.025).max(4.0);
    let outline = (size / 12.0).max(1.0).round() as i32;

    let sf = font.as_scaled(PxScale::from(size));
    // Largeur du texte (avec crénage)
    let mut width = 0.0f32;
    let mut prev = None;
    for c in text.chars() {
        let id = font.glyph_id(c);
        if let Some(p) = prev {
            width += sf.kern(p, id);
        }
        width += sf.h_advance(id);
        prev = Some(id);
    }
    let ascent = sf.ascent();
    let text_h = (ascent - sf.descent()).ceil();

    // Masque de couverture du texte, avec une marge pour le contour
    let pad = outline + 1;
    let mw = width.ceil() as i32 + 2 * pad;
    let mh = text_h as i32 + 2 * pad;
    let mut mask = vec![0f32; (mw * mh) as usize];
    let mut x = pad as f32;
    let mut prev = None;
    for c in text.chars() {
        let id = font.glyph_id(c);
        if let Some(p) = prev {
            x += sf.kern(p, id);
        }
        let glyph = id.with_scale_and_position(PxScale::from(size), point(x, pad as f32 + ascent));
        if let Some(outlined) = font.outline_glyph(glyph) {
            let bb = outlined.px_bounds();
            outlined.draw(|gx, gy, cov| {
                let px = bb.min.x as i32 + gx as i32;
                let py = bb.min.y as i32 + gy as i32;
                if px >= 0 && py >= 0 && px < mw && py < mh {
                    let i = (py * mw + px) as usize;
                    mask[i] = mask[i].max(cov);
                }
            });
        }
        x += sf.h_advance(id);
        prev = Some(id);
    }

    // Contour : dilatation du masque sur un disque de rayon `outline`
    let mut halo = vec![0f32; mask.len()];
    let r2 = outline * outline;
    for y in 0..mh {
        for x in 0..mw {
            let mut m = 0f32;
            for dy in -outline..=outline {
                for dx in -outline..=outline {
                    if dx * dx + dy * dy > r2 {
                        continue;
                    }
                    let (sx, sy) = (x + dx, y + dy);
                    if sx >= 0 && sy >= 0 && sx < mw && sy < mh {
                        m = m.max(mask[(sy * mw + sx) as usize]);
                    }
                }
            }
            halo[(y * mw + x) as usize] = m;
        }
    }

    // Position : coin inférieur droit
    let ox = w as i32 - margin.round() as i32 - mw + pad;
    let oy = h as i32 - margin.round() as i32 - mh + pad;
    let dark = Rgba([0u8, 0, 0, 255]);
    let light = Rgba([255u8, 255, 255, 255]);
    for y in 0..mh {
        for x in 0..mw {
            let (cx, cy) = (ox + x, oy + y);
            if cx < 0 || cy < 0 || cx >= w as i32 || cy >= h as i32 {
                continue;
            }
            let i = (y * mw + x) as usize;
            let p = canvas.get_pixel_mut(cx as u32, cy as u32);
            blend(p, dark, halo[i] * 0.75);
            blend(p, light, mask[i]);
        }
    }
}

fn blend(dst: &mut Rgba<u8>, src: Rgba<u8>, a: f32) {
    if a <= 0.0 {
        return;
    }
    let a = a.min(1.0);
    for c in 0..3 {
        dst[c] = (src[c] as f32 * a + dst[c] as f32 * (1.0 - a)).round() as u8;
    }
    dst[3] = dst[3].max((a * 255.0) as u8);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_exif_dates() {
        assert_eq!(format_exif_date("2025:07:14 10:05:33").as_deref(), Some("2025-07-14 10:05"));
        assert_eq!(format_exif_date("0000:00:00 00:00:00"), None);
        assert_eq!(format_exif_date("n/a"), None);
    }

    #[test]
    fn stamp_draws_in_bottom_right_only() {
        let img = DynamicImage::ImageRgb8(image::RgbImage::from_pixel(800, 600, image::Rgb([40, 90, 160])));
        let out = stamp(&img, "2025-07-14 10:05").to_rgb8();
        let changed = |x0: u32, y0: u32, x1: u32, y1: u32| {
            (y0..y1).flat_map(|y| (x0..x1).map(move |x| (x, y))).filter(|&(x, y)| out.get_pixel(x, y).0 != [40, 90, 160]).count()
        };
        assert!(changed(400, 500, 800, 600) > 500, "le texte doit apparaître en bas à droite");
        assert_eq!(changed(0, 0, 400, 500), 0, "le reste de l'image ne doit pas changer");
        assert!(out.pixels().any(|p| p.0 == [255, 255, 255]), "texte blanc");
    }
}
