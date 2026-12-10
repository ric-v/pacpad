//! pacpad's color palette.
//!
//! The default is the washi and sumi-e palette, grounded in
//! traditional Japanese aesthetics:
//! - Deep carbon sumi ink (`sumi-iro`) background rather than cold digital black.
//! - Unbleached mulberry washi neutrals (`kinari` / `torinoko`) and ink washes for text hierarchy.
//! - Subtle charcoal ink lines (`keshi-zumi`) for borders.
//! - A deep indigo (`ai-iro`) as the primary UI accent.
//! - A single cinnabar vermillion / seal-red (`shu-iro`) accent for emphasis, errors, and stamps.
//! - Organic bamboo (`take-iro`) green and warm amber (`kohaku`) for status indicators.
//! - Warm yamabuki gold reserved for the Pac-Man mascot.
//!
//! On Omarchy, the palette is taken from the current Omarchy theme
//! instead (see [`Palette::from_omarchy`]), so pacpad matches the rest
//! of the desktop. The palette is chosen once at startup with [`init`];
//! everything that draws reads it through the accessor functions below.

use std::sync::OnceLock;

use ratatui::style::Color;

use crate::omarchy::{mix, ThemeColors};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    /// Background.
    pub bg: Color,
    /// Primary text.
    pub fg: Color,
    /// Secondary text and hints.
    pub fg_dim: Color,
    /// Faint labels, shortcuts and headers.
    pub fg_faint: Color,
    /// Quiet structural framing.
    pub border: Color,
    /// Primary highlight: active tabs, focus, selection.
    pub accent: Color,
    /// OK / installed status.
    pub green: Color,
    /// Foreign packages and warnings.
    pub amber: Color,
    /// Errors, destructive modals, and stamps.
    pub red: Color,
    /// Reserved for the startup splash and the Pac-Man mascot.
    pub yellow: Color,
}

impl Palette {
    /// The default washi and sumi-e palette.
    pub const WASHI: Palette = Palette {
        // Deep carbon sumi ink (sumi-iro)
        bg: Color::Rgb(22, 22, 21),
        // Unbleached washi paper cream (torinoko / kinari)
        fg: Color::Rgb(222, 214, 200),
        // Mid-tone sumi wash (chu-sumi)
        fg_dim: Color::Rgb(147, 141, 130),
        // Light sumi wash (usu-sumi)
        fg_faint: Color::Rgb(92, 87, 78),
        // Charcoal ink line (keshi-zumi)
        border: Color::Rgb(66, 61, 55),
        // Indigo dye (ai-iro)
        accent: Color::Rgb(97, 147, 190),
        // Bamboo / moss green (take-iro / moegi)
        green: Color::Rgb(118, 159, 105),
        // Warm amber resin (kohaku / kuchiba)
        amber: Color::Rgb(207, 142, 66),
        // Cinnabar vermillion / seal-red (shu-iro)
        red: Color::Rgb(208, 90, 63),
        // Yamabuki gold
        yellow: Color::Rgb(216, 174, 52),
    };

    /// A high-contrast arcade look: neon on black, blue walls for
    /// borders. Opt-in with `theme = "arcade"`.
    pub const ARCADE: Palette = Palette {
        bg: Color::Rgb(0, 0, 0),
        fg: Color::Rgb(236, 236, 236),
        fg_dim: Color::Rgb(168, 168, 184),
        fg_faint: Color::Rgb(98, 98, 128),
        border: Color::Rgb(40, 52, 214),
        accent: Color::Rgb(72, 112, 255),
        green: Color::Rgb(64, 224, 128),
        amber: Color::Rgb(255, 176, 72),
        red: Color::Rgb(255, 72, 72),
        yellow: Color::Rgb(255, 226, 0),
    };

    /// Grayscale only, for `NO_COLOR` or `theme = "mono"`: every role
    /// is a shade of gray, so status still reads through brightness.
    pub const MONO: Palette = Palette {
        bg: Color::Black,
        fg: Color::White,
        fg_dim: Color::Gray,
        fg_faint: Color::DarkGray,
        border: Color::DarkGray,
        accent: Color::White,
        green: Color::White,
        amber: Color::Gray,
        red: Color::White,
        yellow: Color::White,
    };

    /// A built-in palette by its config name, case-insensitive.
    pub fn named(name: &str) -> Option<Palette> {
        match name.trim().to_ascii_lowercase().as_str() {
            "washi" | "default" => Some(Palette::WASHI),
            "arcade" => Some(Palette::ARCADE),
            "mono" | "none" => Some(Palette::MONO),
            _ => None,
        }
    }

    /// Maps an Omarchy theme onto pacpad's roles. Needs at least a
    /// background and a foreground; any other role the theme leaves
    /// out is derived from those two (for the neutrals) or kept from
    /// the washi palette (for the status colors), so a sparse or
    /// older theme still renders legibly.
    pub fn from_omarchy(c: &ThemeColors) -> Option<Palette> {
        let bg = c.background()?;
        let fg = c.foreground()?;
        let rgb = |(r, g, b): (u8, u8, u8)| Color::Rgb(r, g, b);
        let or = |keys: &[&str], fallback: Color| c.get(keys).map(rgb).unwrap_or(fallback);
        let w = Palette::WASHI;
        Some(Palette {
            bg: rgb(bg),
            fg: rgb(fg),
            fg_dim: or(&["dark_foreground", "dark_fg"], rgb(mix(fg, bg, 0.35))),
            fg_faint: or(&["muted", "color8"], rgb(mix(fg, bg, 0.6))),
            // Omarchy has no "border" role; a light blend keeps frames
            // as quiet as the washi palette's in both dark and light themes.
            border: rgb(mix(bg, fg, 0.25)),
            accent: or(&["accent", "blue", "color4"], w.accent),
            green: or(&["green", "color2"], w.green),
            amber: or(&["orange", "yellow", "color3"], w.amber),
            red: or(&["red", "color1"], w.red),
            yellow: or(&["yellow", "bright_yellow", "color3"], w.yellow),
        })
    }
}

static PALETTE: OnceLock<Palette> = OnceLock::new();

/// Sets the palette for this run. Only the first call has any effect;
/// anything drawn before it (or with no call at all, as in tests) gets
/// the washi palette.
pub fn init(palette: Palette) {
    let _ = PALETTE.set(palette);
}

fn palette() -> &'static Palette {
    PALETTE.get().unwrap_or(&Palette::WASHI)
}

pub fn bg() -> Color {
    palette().bg
}

pub fn fg() -> Color {
    palette().fg
}

pub fn fg_dim() -> Color {
    palette().fg_dim
}

pub fn fg_faint() -> Color {
    palette().fg_faint
}

pub fn border() -> Color {
    palette().border
}

pub fn accent() -> Color {
    palette().accent
}

pub fn green() -> Color {
    palette().green
}

pub fn amber() -> Color {
    palette().amber
}

pub fn red() -> Color {
    palette().red
}

pub fn yellow() -> Color {
    palette().yellow
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn needs_background_and_foreground() {
        assert_eq!(
            Palette::from_omarchy(&ThemeColors::parse("background = \"#000000\"\n")),
            None
        );
    }

    #[test]
    fn maps_a_full_omarchy_theme() {
        let c = ThemeColors::parse(
            r##"accent = "#7aa2f7"
muted = "#444b6a"
background = "#1a1b26"
foreground = "#a9b1d6"
dark_foreground = "#787c99"
red = "#f7768e"
yellow = "#e0af68"
orange = "#ff9e64"
green = "#9ece6a"
"##,
        );
        let p = Palette::from_omarchy(&c).unwrap();
        assert_eq!(p.bg, Color::Rgb(0x1a, 0x1b, 0x26));
        assert_eq!(p.fg, Color::Rgb(0xa9, 0xb1, 0xd6));
        assert_eq!(p.fg_dim, Color::Rgb(0x78, 0x7c, 0x99));
        assert_eq!(p.fg_faint, Color::Rgb(0x44, 0x4b, 0x6a));
        assert_eq!(p.accent, Color::Rgb(0x7a, 0xa2, 0xf7));
        assert_eq!(p.amber, Color::Rgb(0xff, 0x9e, 0x64));
        assert_eq!(p.red, Color::Rgb(0xf7, 0x76, 0x8e));
        assert_eq!(p.green, Color::Rgb(0x9e, 0xce, 0x6a));
        assert_eq!(p.yellow, Color::Rgb(0xe0, 0xaf, 0x68));
    }

    #[test]
    fn derives_missing_neutrals_and_keeps_washi_status_colors() {
        let c = ThemeColors::parse("background = \"#000000\"\nforeground = \"#ffffff\"\n");
        let p = Palette::from_omarchy(&c).unwrap();
        // Neutrals sit between fg and bg, dim brighter than faint.
        let Color::Rgb(dim, _, _) = p.fg_dim else {
            panic!()
        };
        let Color::Rgb(faint, _, _) = p.fg_faint else {
            panic!()
        };
        assert!(dim > faint && faint > 0 && dim < 255);
        assert_eq!(p.red, Palette::WASHI.red);
        assert_eq!(p.accent, Palette::WASHI.accent);
    }

    #[test]
    fn built_in_palettes_resolve_by_name() {
        assert_eq!(Palette::named("Arcade"), Some(Palette::ARCADE));
        assert_eq!(Palette::named("mono"), Some(Palette::MONO));
        assert_eq!(Palette::named("washi"), Some(Palette::WASHI));
        assert_eq!(Palette::named("neon-pink"), None);
    }

    #[test]
    fn defaults_to_washi_before_init() {
        // Tests never call `init`, so every accessor reads washi.
        assert_eq!(bg(), Palette::WASHI.bg);
        assert_eq!(fg_faint(), Palette::WASHI.fg_faint);
    }
}
