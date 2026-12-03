//! The phoga indicator, drawn the same on every platform: white `VI` on a light green
//! badge when Vietnamese is on, white `EN` on a blue one when it is off.
//!
//! The letters are set in Ubuntu Bold, which ships inside this crate (unmodified, under
//! the Ubuntu Font Licence in `font/`), so the badge looks the same whatever fonts the
//! machine has.

/// Sizes worth offering a panel, so it can pick one that is crisp rather than scaled.
pub const SIZES: &[usize] = &[16, 22, 24, 32, 48, 64];

fn font() -> &'static ab_glyph::FontRef<'static> {
    static FONT: std::sync::OnceLock<ab_glyph::FontRef<'static>> = std::sync::OnceLock::new();
    FONT.get_or_init(|| {
        ab_glyph::FontRef::try_from_slice(include_bytes!("../font/Ubuntu-B.ttf"))
            .expect("the bundled font parses")
    })
}

/// The badge as `size`×`size` straight (not premultiplied) RGBA, rows top to bottom.
pub fn rgba(on: bool, size: usize) -> Vec<u8> {
    use ab_glyph::{Font, PxScale, ScaleFont};
    let font = font();

    // Straight (not premultiplied) RGBA in floats, composited front to back.
    let mut px = vec![[0f32; 4]; size * size];
    let over = |px: &mut [f32; 4], rgb: [f32; 3], a: f32| {
        let out_a = a + px[3] * (1.0 - a);
        if out_a > 0.0 {
            for i in 0..3 {
                px[i] = (rgb[i] * a + px[i] * px[3] * (1.0 - a)) / out_a;
            }
        }
        px[3] = out_a;
    };

    let s = size as f32;
    let (w, h) = (s, (s * 0.74).round());
    let (x0, y0) = (0.0, ((s - h) / 2.0).floor());
    let r = s * 0.2;
    // Coverage of a rounded rectangle, 4×4 samples per pixel.
    let inside = |x: f32, y: f32, inset: f32| {
        let (l, t, rr, b) = (x0 + inset, y0 + inset, x0 + w - inset, y0 + h - inset);
        let rad = (r - inset).max(0.0);
        if x < l || x > rr || y < t || y > b {
            return false;
        }
        let cx = x.clamp(l + rad, rr - rad);
        let cy = y.clamp(t + rad, b - rad);
        (x - cx).powi(2) + (y - cy).powi(2) <= rad * rad
    };
    let rgb = |c: u32| {
        [
            (c >> 16 & 0xff) as f32 / 255.0,
            (c >> 8 & 0xff) as f32 / 255.0,
            (c & 0xff) as f32 / 255.0,
        ]
    };
    // Calm enough to sit in the panel all day, dark enough for white letters at 16 px.
    let bg = if on { rgb(0x7cc98f) } else { rgb(0x3b78d8) };
    for y in 0..size {
        for x in 0..size {
            let mut cov = 0.0;
            for sy in 0..4 {
                for sx in 0..4 {
                    let (fx, fy) = (
                        x as f32 + (sx as f32 + 0.5) / 4.0,
                        y as f32 + (sy as f32 + 0.5) / 4.0,
                    );
                    let hit = inside(fx, fy, 0.0);
                    if hit {
                        cov += 1.0 / 16.0;
                    }
                }
            }
            if cov > 0.0 {
                over(&mut px[y * size + x], bg, cov);
            }
        }
    }

    // The two letters, centred on the badge.
    let text = if on { "VI" } else { "EN" };
    let scale = PxScale::from(h * 0.62);
    let sf = font.as_scaled(scale);
    let ids: Vec<_> = text.chars().map(|c| font.glyph_id(c)).collect();
    let mut advance = 0.0;
    for (i, id) in ids.iter().enumerate() {
        if i > 0 {
            advance += sf.kern(ids[i - 1], *id);
        }
        advance += sf.h_advance(*id);
    }
    let cap = sf.ascent() * 0.72; // cap height, near enough for these letters
    let mut pen = (s - advance) / 2.0;
    let baseline = y0 + (h + cap) / 2.0;
    let fg = [1.0, 1.0, 1.0];
    for (i, id) in ids.iter().enumerate() {
        if i > 0 {
            pen += sf.kern(ids[i - 1], *id);
        }
        let g = id.with_scale_and_position(scale, ab_glyph::point(pen, baseline));
        if let Some(outlined) = font.outline_glyph(g) {
            let bb = outlined.px_bounds();
            outlined.draw(|gx, gy, c| {
                let (x, y) = (bb.min.x as i32 + gx as i32, bb.min.y as i32 + gy as i32);
                if (0..size as i32).contains(&x) && (0..size as i32).contains(&y) {
                    over(&mut px[y as usize * size + x as usize], fg, c.min(1.0));
                }
            });
        }
        pen += sf.h_advance(*id);
    }

    let mut data = Vec::with_capacity(size * size * 4);
    for p in &px {
        let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        data.extend_from_slice(&[q(p[0]), q(p[1]), q(p[2]), q(p[3])]);
    }
    data
}

#[cfg(test)]
mod tests {
    #[test]
    fn badges_are_drawn() {
        for on in [true, false] {
            for &s in super::SIZES {
                let px = super::rgba(on, s);
                assert_eq!(px.len(), s * s * 4);
                let opaque = px.chunks(4).filter(|p| p[3] > 200).count();
                assert!(opaque > s * s / 10, "badge nearly blank");
            }
        }
    }
}
