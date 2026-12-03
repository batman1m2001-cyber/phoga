//! The menu bar item: a `V` or an `E`, and under it the same menu as the Linux indicator.

use crate::settings::Settings;
use phoga_engine::{Method, ToneStyle};
use tray_icon::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tray_icon::{TrayIcon, TrayIconBuilder};

/// What a click in the menu asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cmd {
    Toggle,
    SetMethod(Method),
    SetToneStyle(ToneStyle),
    ToggleSpellCheck,
    OpenConfig,
    Quit,
}

impl Cmd {
    pub fn from_id(id: &str) -> Option<Cmd> {
        Some(match id {
            "toggle" => Cmd::Toggle,
            "telex" => Cmd::SetMethod(Method::Telex),
            "vni" => Cmd::SetMethod(Method::Vni),
            "both" => Cmd::SetMethod(Method::Both),
            "old" => Cmd::SetToneStyle(ToneStyle::Traditional),
            "new" => Cmd::SetToneStyle(ToneStyle::Modern),
            "spell" => Cmd::ToggleSpellCheck,
            "config" => Cmd::OpenConfig,
            "quit" => Cmd::Quit,
            _ => return None,
        })
    }
}

pub struct Ui {
    tray: TrayIcon,
    header: MenuItem,
    toggle: CheckMenuItem,
    method_menu: Submenu,
    methods: [(Method, CheckMenuItem); 3],
    style_menu: Submenu,
    styles: [(ToneStyle, CheckMenuItem); 2],
    spell: CheckMenuItem,
}

impl Ui {
    /// Put the item in the menu bar. Must be called on the main thread, with the
    /// application's run loop already going.
    pub fn new(enabled: bool, s: &Settings) -> Result<Ui, String> {
        let check = |id: &str, text: &str| CheckMenuItem::with_id(id, text, true, false, None);
        let header = MenuItem::with_id("header", "", false, None);
        let toggle = check("toggle", "Bật tiếng Việt  (Control+Shift)");
        let methods = [
            (Method::Telex, check("telex", "Telex")),
            (Method::Vni, check("vni", "VNI")),
            (Method::Both, check("both", "Cả hai")),
        ];
        let styles = [
            (ToneStyle::Traditional, check("old", "Kiểu cũ — hòa, thủy")),
            (ToneStyle::Modern, check("new", "Kiểu mới — hoà, thuỷ")),
        ];
        let spell = check("spell", "Kiểm tra chính tả");
        let config = MenuItem::with_id("config", "Mở file cấu hình", true, None);
        let quit = MenuItem::with_id("quit", "Thoát phoga", true, None);

        let err = |e: tray_icon::menu::Error| format!("building the menu: {e}");
        let method_menu = Submenu::with_items(
            "Kiểu gõ",
            true,
            &[&methods[0].1, &methods[1].1, &methods[2].1],
        )
        .map_err(err)?;
        let style_menu =
            Submenu::with_items("Dấu thanh", true, &[&styles[0].1, &styles[1].1]).map_err(err)?;
        let menu = Menu::with_items(&[
            &header,
            &PredefinedMenuItem::separator(),
            &toggle,
            &PredefinedMenuItem::separator(),
            &method_menu,
            &style_menu,
            &spell,
            &PredefinedMenuItem::separator(),
            &config,
            &PredefinedMenuItem::separator(),
            &quit,
        ])
        .map_err(err)?;

        let tray = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_icon(badge(enabled))
            .build()
            .map_err(|e| format!("adding the menu bar item: {e}"))?;

        let ui = Ui {
            tray,
            header,
            toggle,
            method_menu,
            methods,
            style_menu,
            styles,
            spell,
        };
        ui.refresh(enabled, s);
        Ok(ui)
    }

    /// Make the menu say what is true. Called after every change, including the ones the
    /// menu itself made: a check item flips its own mark when clicked, and the mark has
    /// to follow the setting, not the click.
    pub fn refresh(&self, enabled: bool, s: &Settings) {
        let _ = self.tray.set_icon(Some(badge(enabled)));
        let _ = self.tray.set_tooltip(Some(if enabled {
            "phoga — tiếng Việt đang BẬT"
        } else {
            "phoga — tiếng Việt đang TẮT"
        }));
        self.header.set_text(if enabled {
            "Tiếng Việt: BẬT"
        } else {
            "Tiếng Việt: TẮT"
        });
        self.toggle.set_checked(enabled);

        for (method, item) in &self.methods {
            item.set_checked(*method == s.method);
        }
        self.method_menu.set_text(format!(
            "Kiểu gõ  ({})",
            match s.method {
                Method::Telex => "Telex",
                Method::Vni => "VNI",
                Method::Both => "Telex + VNI",
            }
        ));
        for (style, item) in &self.styles {
            item.set_checked(*style == s.tone_style);
        }
        self.style_menu.set_text(format!(
            "Dấu thanh  ({})",
            match s.tone_style {
                ToneStyle::Traditional => "kiểu cũ",
                ToneStyle::Modern => "kiểu mới",
            }
        ));
        self.spell.set_checked(s.spell_check);
    }
}

/// The same badge as the Linux panel shows: white `VI` on light green when Vietnamese is
/// on, white `EN` on blue when off. The menu bar draws it 18 points tall; 36 pixels is
/// one pixel per pixel on a Retina screen.
fn badge(on: bool) -> tray_icon::Icon {
    const SIZE: usize = 36;
    tray_icon::Icon::from_rgba(phoga_badge::rgba(on, SIZE), SIZE as u32, SIZE as u32)
        .expect("a badge has exactly SIZE×SIZE pixels")
}
