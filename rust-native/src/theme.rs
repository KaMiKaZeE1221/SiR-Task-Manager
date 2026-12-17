//! Colours and fonts. Ports the CSS custom properties of `styles.css` and the
//! palette logic of `createBackgroundPalette` / `applyAccent` in `app.js`.

use std::sync::Arc;

use eframe::egui::{self, Color32, FontData, FontDefinitions, FontFamily, FontId};

use crate::settings::UiSettings;

pub const PURPLE: Color32 = Color32::from_rgb(0xa9, 0x95, 0xf5);
pub const BLUE: Color32 = Color32::from_rgb(0x58, 0xb1, 0xee);
pub const DANGER: Color32 = Color32::from_rgb(0xff, 0x78, 0x6e);
pub const ORANGE: Color32 = Color32::from_rgb(0xed, 0xac, 0x63);
pub const DOWNLOAD: Color32 = Color32::from_rgb(0x58, 0xb1, 0xee);
pub const UPLOAD: Color32 = Color32::from_rgb(0xff, 0x9e, 0x78);
pub const ALERT: Color32 = Color32::from_rgb(0xef, 0xa9, 0x3d);
pub const CLOSE_HOVER: Color32 = Color32::from_rgb(0xc4, 0x2b, 0x1c);
pub const PRIMARY_TEXT: Color32 = Color32::from_rgb(0x0a, 0x17, 0x12);
pub const DANGER_FILL: Color32 = Color32::from_rgb(0xb8, 0x3c, 0x38);
pub const DANGER_BORDER: Color32 = Color32::from_rgb(0xd2, 0x4c, 0x47);

/// Every colour the stylesheet reads from a custom property, plus the four text sizes.
#[derive(Clone, Debug)]
pub struct Theme {
    pub dark: bool,
    pub accent: Color32,
    pub bg: Color32,
    pub sidebar: Color32,
    pub surface: Color32,
    pub surface2: Color32,
    pub surface3: Color32,
    pub border: Color32,
    pub border_strong: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub muted2: Color32,
    pub shadow: Color32,
    /// `--pulse-overall-font-size`, `--pulse-table-font-size`, …
    pub overall: f32,
    pub table: f32,
    pub nav: f32,
    pub secondary: f32,
}

pub fn hex(value: &str) -> Color32 {
    let value = value.trim_start_matches('#');
    let channel = |index: usize| u8::from_str_radix(value.get(index..index + 2).unwrap_or("00"), 16).unwrap_or(0);
    Color32::from_rgb(channel(0), channel(2), channel(4))
}

/// `mixHexColors`.
pub fn mix(base: Color32, target: Color32, amount: f32) -> Color32 {
    let channel = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * amount).round() as u8;
    Color32::from_rgb(channel(base.r(), target.r()), channel(base.g(), target.g()), channel(base.b(), target.b()))
}

/// `rgba(r,g,b,alpha)` for an opaque colour.
pub fn alpha(color: Color32, value: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), (value.clamp(0.0, 1.0) * 255.0).round() as u8)
}

pub fn white(value: f32) -> Color32 {
    alpha(Color32::WHITE, value)
}

pub fn black(value: f32) -> Color32 {
    alpha(Color32::BLACK, value)
}

/// `filter: brightness(1.11)` used for button hover.
pub fn brighten(color: Color32, factor: f32) -> Color32 {
    let channel = |value: u8| ((value as f32) * factor).min(255.0).round() as u8;
    Color32::from_rgba_unmultiplied(channel(color.r()), channel(color.g()), channel(color.b()), color.a())
}

impl Theme {
    pub fn from_settings(settings: &UiSettings) -> Self {
        let dark = settings.theme != "light";
        let background = hex(&settings.background_color);
        let size = |value: &str| value.parse::<f32>().unwrap_or(12.0);
        let mut theme = if dark {
            let vivid = background.r().max(background.g()).max(background.b()) >= 48;
            let black = Color32::BLACK;
            let white = Color32::WHITE;
            Self {
                dark,
                accent: hex(&settings.accent),
                bg: background,
                sidebar: if vivid { mix(background, black, 0.78) } else { mix(background, black, 0.16) },
                surface: if vivid { mix(background, black, 0.68) } else { mix(background, white, 0.035) },
                surface2: if vivid { mix(background, black, 0.59) } else { mix(background, white, 0.065) },
                surface3: if vivid { mix(background, black, 0.5) } else { mix(background, white, 0.105) },
                border: self::white(0.10),
                border_strong: self::white(0.17),
                text: hex("#f0f3f5"),
                muted: hex("#a1adba"),
                muted2: hex("#71808e"),
                shadow: self::black(0.34),
                overall: 12.0,
                table: 12.0,
                nav: 12.0,
                secondary: 12.0,
            }
        } else {
            let white = Color32::WHITE;
            let ink = Color32::from_rgb(18, 32, 43);
            Self {
                dark,
                accent: hex(&settings.accent),
                bg: background,
                sidebar: mix(background, white, 0.86),
                surface: mix(background, white, 0.93),
                surface2: mix(background, white, 0.84),
                surface3: mix(background, white, 0.74),
                border: alpha(ink, 0.12),
                border_strong: alpha(ink, 0.21),
                text: hex("#14202a"),
                muted: hex("#5f6d79"),
                muted2: hex("#87929b"),
                shadow: alpha(Color32::from_rgb(20, 32, 42), 0.16),
                overall: 12.0,
                table: 12.0,
                nav: 12.0,
                secondary: 12.0,
            }
        };
        theme.overall = size(&settings.font_size);
        theme.table = size(&settings.table_text_size);
        theme.nav = size(&settings.navigation_text_size);
        theme.secondary = size(&settings.secondary_text_size);
        theme
    }

    /// `rgba(var(--accent-rgb), value)`.
    pub fn accent_a(&self, value: f32) -> Color32 {
        alpha(self.accent, value)
    }

    /// Text drawn with `opacity: value` over the current surface.
    pub fn text_a(&self, value: f32) -> Color32 {
        alpha(self.text, value)
    }

    /// `rgba(15,19,23,.92)` style overlays and the `rgba(255,255,255,.035)` chart grid.
    pub fn grid(&self, value: f32) -> Color32 {
        if self.dark { white(value) } else { alpha(Color32::from_rgb(18, 32, 43), value * 1.4) }
    }

    pub fn shadow_color(&self) -> Color32 {
        self.shadow
    }
}

// ---------------------------------------------------------------------------
// Fonts
// ---------------------------------------------------------------------------

/// Weights used by the stylesheet map onto three Segoe UI faces.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Weight {
    Regular,
    Semibold,
    Bold,
}

impl Weight {
    pub fn from_css(weight: u32) -> Self {
        match weight {
            0..=500 => Weight::Regular,
            501..=649 => Weight::Semibold,
            _ => Weight::Bold,
        }
    }

    fn family(self) -> &'static str {
        match self {
            Weight::Regular => "regular",
            Weight::Semibold => "semibold",
            Weight::Bold => "bold",
        }
    }
}

pub fn font(size: f32, weight: u32) -> FontId {
    FontId::new(size.max(1.0), FontFamily::Name(Weight::from_css(weight).family().into()))
}

pub fn mono(size: f32) -> FontId {
    FontId::new(size.max(1.0), FontFamily::Name("mono".into()))
}

fn windows_font(file: &str) -> Option<Vec<u8>> {
    let windows = std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into());
    std::fs::read(std::path::Path::new(&windows).join("Fonts").join(file)).ok()
}

/// Segoe UI with Segoe UI Symbol as the fallback for icons. Segoe UI Emoji (~12 MB
/// in memory) is not loaded: egui draws it in one colour anyway, and Segoe UI
/// Symbol already has every symbol the UI uses.
pub fn install_fonts(ctx: &egui::Context) {
    let mut definitions = FontDefinitions::default();
    let fallback = definitions.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let mono_fallback = definitions.families.get(&FontFamily::Monospace).cloned().unwrap_or_default();
    let mut load = |key: &str, files: &[&str]| -> Option<String> {
        let bytes = files.iter().find_map(|file| windows_font(file))?;
        definitions.font_data.insert(key.to_owned(), Arc::new(FontData::from_owned(bytes)));
        Some(key.to_owned())
    };
    let regular = load("ui-regular", &["segoeui.ttf"]);
    let semibold = load("ui-semibold", &["seguisb.ttf"]).or_else(|| regular.clone());
    let bold = load("ui-bold", &["segoeuib.ttf"]).or_else(|| semibold.clone());
    let symbol = load("ui-symbol", &["seguisym.ttf"]);
    let mono = load("ui-mono", &["CascadiaMono.ttf", "consola.ttf"]);
    let chain = |primary: &Option<String>, rest: &[String]| -> Vec<String> {
        primary
            .iter()
            .cloned()
            .chain(symbol.iter().cloned())
            .chain(rest.iter().cloned())
            .collect()
    };
    let families = &mut definitions.families;
    families.insert(FontFamily::Name("regular".into()), chain(&regular, &fallback));
    families.insert(FontFamily::Name("semibold".into()), chain(&semibold, &fallback));
    families.insert(FontFamily::Name("bold".into()), chain(&bold, &fallback));
    families.insert(FontFamily::Name("mono".into()), chain(&mono, &mono_fallback));
    families.insert(FontFamily::Proportional, chain(&regular, &fallback));
    ctx.set_fonts(definitions);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dark_palette_matches_electron() {
        let settings = UiSettings::default();
        let theme = Theme::from_settings(&settings);
        // #090b0e mixed 16% towards black and 3.5% towards white.
        assert_eq!(theme.sidebar, hex("#08090c"));
        assert_eq!(theme.surface, hex("#121416"));
        assert!(theme.dark);
    }

    #[test]
    fn mixes_like_javascript() {
        assert_eq!(mix(hex("#000000"), hex("#ffffff"), 0.5), hex("#808080"));
    }
}
