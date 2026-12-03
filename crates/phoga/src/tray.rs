//! The panel indicator: what state phoga is in, and the controls to change it.
//!
//! Without this, phoga's only feedback is a line in the journal. The toggle hotkey is two
//! modifier keys that leave no trace, so after pressing it the only way to find out
//! whether Vietnamese is on is to type something and look. An indicator that says `V` or
//! `E` turns that into a glance.
//!
//! The indicator runs inside the daemon rather than as a separate process. There is no
//! state to synchronise and no IPC to get wrong: menu callbacks drop a [`Cmd`] into the
//! same channel the keyboards feed, and the daemon updates the indicator through its
//! handle whenever the state changes — including when it changes by hotkey, which is the
//! case a separate process would get wrong.

use ksni::menu::{CheckmarkItem, RadioGroup, RadioItem, StandardItem, SubMenu};
use ksni::{Icon, MenuItem};
use phoga_engine::{Method, ToneStyle};
use std::sync::mpsc::Sender;

use crate::daemon::Ev;

/// Something the user asked for from the menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cmd {
    SetEnabled(bool),
    SetMethod(Method),
    SetToneStyle(ToneStyle),
    SetSpellCheck(bool),
    OpenConfig,
    Quit,
}

/// The indicator and the state it displays.
pub struct Indicator {
    pub enabled: bool,
    pub method: Method,
    pub tone_style: ToneStyle,
    pub spell_check: bool,
    pub toggle: String,
    tx: Sender<Ev>,
}

impl Indicator {
    pub fn new(
        tx: Sender<Ev>,
        enabled: bool,
        method: Method,
        tone_style: ToneStyle,
        spell_check: bool,
        toggle: String,
    ) -> Self {
        Indicator {
            enabled,
            method,
            tone_style,
            spell_check,
            toggle,
            tx,
        }
    }

    /// Hand a request to the daemon.
    ///
    /// Menu callbacks must not block or the menu freezes, so this drops the request into
    /// the daemon's channel and returns. It also deliberately does not update `self`: the
    /// daemon owns the state and pushes it back through the handle, so the menu can never
    /// show a setting that failed to apply.
    fn send(&self, cmd: Cmd) {
        if self.tx.send(Ev::Cmd(cmd)).is_err() {
            log::warn!("daemon is gone, dropping {cmd:?}");
        }
    }
}

impl ksni::Tray for Indicator {
    fn id(&self) -> String {
        "phoga".into()
    }

    fn title(&self) -> String {
        if self.enabled {
            "phoga — tiếng Việt đang BẬT".into()
        } else {
            "phoga — tiếng Việt đang TẮT".into()
        }
    }

    fn icon_pixmap(&self) -> Vec<Icon> {
        badge_icons(self.enabled)
            .unwrap_or_else(|| vec![glyph_icon(if self.enabled { Letter::V } else { Letter::E })])
    }

    /// Left-click toggles, the way every other input method indicator behaves.
    fn activate(&mut self, _x: i32, _y: i32) {
        self.send(Cmd::SetEnabled(!self.enabled));
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        vec![
            StandardItem {
                label: if self.enabled {
                    "Tiếng Việt: BẬT".into()
                } else {
                    "Tiếng Việt: TẮT".into()
                },
                enabled: false,
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            CheckmarkItem {
                label: format!("Bật tiếng Việt  ({})", self.toggle),
                checked: self.enabled,
                activate: Box::new(|this: &mut Self| {
                    this.send(Cmd::SetEnabled(!this.enabled));
                }),
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            SubMenu {
                label: format!("Kiểu gõ  ({})", method_label(self.method)),
                submenu: vec![RadioGroup {
                    selected: match self.method {
                        Method::Telex => 0,
                        Method::Vni => 1,
                        Method::Both => 2,
                    },
                    select: Box::new(|this: &mut Self, i| {
                        let m = match i {
                            1 => Method::Vni,
                            2 => Method::Both,
                            _ => Method::Telex,
                        };
                        this.send(Cmd::SetMethod(m));
                    }),
                    options: vec![
                        RadioItem {
                            label: "Telex".into(),
                            ..Default::default()
                        },
                        RadioItem {
                            label: "VNI".into(),
                            ..Default::default()
                        },
                        RadioItem {
                            label: "Cả hai".into(),
                            ..Default::default()
                        },
                    ],
                }
                .into()],
                ..Default::default()
            }
            .into(),
            SubMenu {
                label: format!("Dấu thanh  ({})", style_label(self.tone_style)),
                submenu: vec![RadioGroup {
                    selected: match self.tone_style {
                        ToneStyle::Traditional => 0,
                        ToneStyle::Modern => 1,
                    },
                    select: Box::new(|this: &mut Self, i| {
                        let s = if i == 1 {
                            ToneStyle::Modern
                        } else {
                            ToneStyle::Traditional
                        };
                        this.send(Cmd::SetToneStyle(s));
                    }),
                    options: vec![
                        RadioItem {
                            label: "Kiểu cũ — hòa, thủy".into(),
                            ..Default::default()
                        },
                        RadioItem {
                            label: "Kiểu mới — hoà, thuỷ".into(),
                            ..Default::default()
                        },
                    ],
                }
                .into()],
                ..Default::default()
            }
            .into(),
            CheckmarkItem {
                label: "Kiểm tra chính tả".into(),
                checked: self.spell_check,
                activate: Box::new(|this: &mut Self| {
                    this.send(Cmd::SetSpellCheck(!this.spell_check));
                }),
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            StandardItem {
                label: "Mở file cấu hình".into(),
                icon_name: "document-edit".into(),
                activate: Box::new(|this: &mut Self| this.send(Cmd::OpenConfig)),
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            StandardItem {
                label: "Thoát phoga".into(),
                icon_name: "application-exit".into(),
                activate: Box::new(|this: &mut Self| this.send(Cmd::Quit)),
                ..Default::default()
            }
            .into(),
        ]
    }
}

fn method_label(m: Method) -> &'static str {
    match m {
        Method::Telex => "Telex",
        Method::Vni => "VNI",
        Method::Both => "Cả hai",
    }
}

fn style_label(s: ToneStyle) -> &'static str {
    match s {
        ToneStyle::Traditional => "kiểu cũ",
        ToneStyle::Modern => "kiểu mới",
    }
}

/// Fonts to draw the badge with, in order of preference: the panel's own font first.
const FONTS: &[&str] = &[
    "/usr/share/fonts/truetype/ubuntu/Ubuntu-B.ttf",
    "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
    "/usr/share/fonts/TTF/DejaVuSans-Bold.ttf",
];

/// The sizes offered to the panel, so it can pick one that is crisp rather than scaled.
const BADGE_SIZES: &[usize] = &[16, 22, 24, 32, 48, 64];

fn badge_font() -> Option<&'static ab_glyph::FontVec> {
    static FONT: std::sync::OnceLock<Option<ab_glyph::FontVec>> = std::sync::OnceLock::new();
    FONT.get_or_init(|| {
        FONTS
            .iter()
            .find_map(|p| ab_glyph::FontVec::try_from_vec(std::fs::read(p).ok()?).ok())
    })
    .as_ref()
}

/// The indicator: white `VI` on a soft green badge when Vietnamese is on, white `EN` on
/// a blue one when it is off — the shape GNOME's own input-source indicator uses, so it
/// sits naturally in the panel. Drawn with the system font and anti-aliased. `None` when no font is
/// found; the caller then falls back to the bitmap glyphs.
fn badge_icons(on: bool) -> Option<Vec<Icon>> {
    let font = badge_font()?;
    Some(BADGE_SIZES.iter().map(|&s| badge(font, on, s)).collect())
}

fn badge(font: &ab_glyph::FontVec, on: bool, size: usize) -> Icon {
    use ab_glyph::{Font, PxScale, ScaleFont};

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

    // ARGB32, network byte order: alpha first.
    let mut data = Vec::with_capacity(size * size * 4);
    for p in &px {
        let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        data.extend_from_slice(&[q(p[3]), q(p[0]), q(p[1]), q(p[2])]);
    }
    Icon {
        width: size as i32,
        height: size as i32,
        data,
    }
}

#[derive(Clone, Copy)]
enum Letter {
    /// Vietnamese on.
    V,
    /// English, i.e. composition off.
    E,
}

const GLYPH_W: usize = 11;
const GLYPH_H: usize = 11;

/// `V` for Vietnamese.
///
/// Drawn on an 11×11 grid rather than something smaller because the diagonals are the
/// whole point: on a coarse grid the strokes step down in big jumps, the legs stay
/// vertical too long, and the result reads as a `U`.
#[rustfmt::skip]
const V_BITS: [&str; GLYPH_H] = [
    "XX.......XX",
    "XX.......XX",
    ".XX.....XX.",
    ".XX.....XX.",
    "..XX...XX..",
    "..XX...XX..",
    "...XX.XX...",
    "...XX.XX...",
    "....XXX....",
    "....XXX....",
    ".....X.....",
];

/// `E` for English, i.e. composition off.
#[rustfmt::skip]
const E_BITS: [&str; GLYPH_H] = [
    "XXXXXXXXXXX",
    "XXXXXXXXXXX",
    "XX.........",
    "XX.........",
    "XXXXXXXX...",
    "XXXXXXXX...",
    "XX.........",
    "XX.........",
    "XX.........",
    "XXXXXXXXXXX",
    "XXXXXXXXXXX",
];

const SIZE: usize = 24;
const SCALE: usize = 2;

/// Draw the indicator glyph.
///
/// A hand-built bitmap rather than a themed icon name, for two reasons: the state has to
/// be readable at a glance, and no icon theme ships a `V`. Each glyph gets a dark outline
/// so the white letter stays legible on a light panel as well as Ubuntu's dark one, which
/// a plain white glyph would not.
fn glyph_icon(letter: Letter) -> Icon {
    let bits = match letter {
        Letter::V => &V_BITS,
        Letter::E => &E_BITS,
    };

    let w = GLYPH_W * SCALE;
    let h = GLYPH_H * SCALE;
    let ox = (SIZE - w) / 2;
    let oy = (SIZE - h) / 2;

    let mut lit = [[false; SIZE]; SIZE];
    for (row, line) in bits.iter().enumerate() {
        for (col, c) in line.chars().enumerate() {
            if c != 'X' {
                continue;
            }
            for dy in 0..SCALE {
                for dx in 0..SCALE {
                    lit[oy + row * SCALE + dy][ox + col * SCALE + dx] = true;
                }
            }
        }
    }

    // Any pixel touching the glyph but not part of it becomes the outline.
    let mut outline = [[false; SIZE]; SIZE];
    for y in 0..SIZE {
        for x in 0..SIZE {
            if lit[y][x] {
                continue;
            }
            let near = (-1i32..=1).any(|dy| {
                (-1i32..=1).any(|dx| {
                    let (ny, nx) = (y as i32 + dy, x as i32 + dx);
                    (0..SIZE as i32).contains(&ny)
                        && (0..SIZE as i32).contains(&nx)
                        && lit[ny as usize][nx as usize]
                })
            });
            outline[y][x] = near;
        }
    }

    // A dimmer glyph for the off state, so the two are told apart by weight as well as
    // shape — which is what makes it readable out of the corner of an eye.
    let fg: [u8; 3] = match letter {
        Letter::V => [0xff, 0xff, 0xff],
        Letter::E => [0x9a, 0x9a, 0x9a],
    };

    // ARGB32, network byte order: alpha first.
    let mut data = Vec::with_capacity(SIZE * SIZE * 4);
    for y in 0..SIZE {
        for x in 0..SIZE {
            if lit[y][x] {
                data.extend_from_slice(&[0xff, fg[0], fg[1], fg[2]]);
            } else if outline[y][x] {
                data.extend_from_slice(&[0x90, 0x00, 0x00, 0x00]);
            } else {
                data.extend_from_slice(&[0x00, 0x00, 0x00, 0x00]);
            }
        }
    }

    Icon {
        width: SIZE as i32,
        height: SIZE as i32,
        data,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Write the badges to `$PHOGA_ICON_PREVIEW` as a PPM, on a dark and a light panel
    /// colour, for looking at: `PHOGA_ICON_PREVIEW=/tmp/i.ppm cargo test -p phoga badge`.
    #[test]
    fn badges_render() {
        let Some(on) = badge_icons(true) else {
            return; // no font on this machine: the bitmap fallback is tested below
        };
        let off = badge_icons(false).unwrap();
        for icon in on.iter().chain(&off) {
            let opaque = icon.data.chunks(4).filter(|p| p[0] > 200).count();
            assert!(opaque > icon.data.len() / 4 / 10, "badge nearly blank");
        }
        let Some(path) = std::env::var_os("PHOGA_ICON_PREVIEW") else {
            return;
        };
        let pad = 8;
        let width: usize = BADGE_SIZES.iter().map(|s| s + pad).sum::<usize>() + pad;
        let row = 64 + 2 * pad;
        let mut img = vec![0u8; width * row * 4 * 3];
        for (band, bg) in [[0x1d, 0x1d, 0x1d], [0xf6, 0xf5, 0xf4]].iter().enumerate() {
            for (k, set) in [&on, &off].iter().enumerate() {
                let y_base = (band * 2 + k) * row;
                for y in 0..row {
                    for x in 0..width {
                        let i = ((y_base + y) * width + x) * 3;
                        img[i..i + 3].copy_from_slice(bg);
                    }
                }
                let mut x_off = pad;
                for icon in set.iter() {
                    let n = icon.width as usize;
                    for y in 0..n {
                        for x in 0..n {
                            let p = &icon.data[(y * n + x) * 4..][..4];
                            let a = p[0] as f32 / 255.0;
                            let i = ((y_base + pad + y) * width + x_off + x) * 3;
                            for c in 0..3 {
                                img[i + c] =
                                    (p[c + 1] as f32 * a + bg[c] as f32 * (1.0 - a)).round() as u8;
                            }
                        }
                    }
                    x_off += n + pad;
                }
            }
        }
        let mut out = format!("P6 {width} {} 255\n", row * 4).into_bytes();
        out.extend_from_slice(&img[..width * row * 4 * 3]);
        std::fs::write(path, out).unwrap();
    }

    #[test]
    fn icon_is_well_formed_argb32() {
        for letter in [Letter::V, Letter::E] {
            let icon = glyph_icon(letter);
            assert_eq!(icon.width, SIZE as i32);
            assert_eq!(icon.height, SIZE as i32);
            assert_eq!(icon.data.len(), SIZE * SIZE * 4);
        }
    }

    #[test]
    fn glyphs_differ_and_are_not_blank() {
        let v = glyph_icon(Letter::V).data;
        let e = glyph_icon(Letter::E).data;
        assert_ne!(v, e, "V and E must not look the same");
        let opaque = |d: &[u8]| d.chunks(4).filter(|p| p[0] == 0xff).count();
        assert!(opaque(&v) > 40, "V glyph is nearly blank");
        assert!(opaque(&e) > 40, "E glyph is nearly blank");
    }

    #[test]
    fn glyph_rows_are_the_declared_width() {
        for line in V_BITS.iter().chain(E_BITS.iter()) {
            assert_eq!(line.chars().count(), GLYPH_W);
        }
    }

    // The outline is drawn one pixel outside the glyph, so it must not sit flush against
    // the edge or it would be clipped. Checked at compile time, since it is pure geometry.
    const _: () = assert!(GLYPH_W * SCALE + 2 <= SIZE);
    const _: () = assert!(GLYPH_H * SCALE + 2 <= SIZE);
}
