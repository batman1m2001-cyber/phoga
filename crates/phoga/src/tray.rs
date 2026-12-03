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

/// The indicator from [`phoga_badge`], in every size the panel may want. ARGB32 in
/// network byte order, alpha first, as StatusNotifierItem pixmaps are.
fn badge_icons(on: bool) -> Option<Vec<Icon>> {
    Some(
        phoga_badge::SIZES
            .iter()
            .map(|&size| {
                let mut data = phoga_badge::rgba(on, size);
                for p in data.chunks_mut(4) {
                    p.rotate_right(1);
                }
                Icon {
                    width: size as i32,
                    height: size as i32,
                    data,
                }
            })
            .collect(),
    )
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
        let width: usize = phoga_badge::SIZES.iter().map(|s| s + pad).sum::<usize>() + pad;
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
