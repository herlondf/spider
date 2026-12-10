//! Named color palettes (Settings > Appearance): well-known editor themes
//! with their published colors. `theme::apply` turns a `Spec` into egui
//! visuals, and the graph lanes, diff and status colors follow it (see
//! `theme::lane_color`, `util::added_color`…).

use eframe::egui::Color32;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum NamedTheme {
    CatppuccinLatte,
    CatppuccinFrappe,
    CatppuccinMacchiato,
    CatppuccinMocha,
    RosePine,
    RosePineMoon,
    RosePineDawn,
    Nord,
    Dracula,
    TokyoNight,
    GruvboxDark,
    GruvboxLight,
    SolarizedLight,
}

/// The colors of a palette, by role. `mantle` is a step darker than `base`
/// (both in light and dark palettes); `surface*` are raised layers, from
/// subtle to strong; `overlay` is for borders.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spec {
    pub dark: bool,
    pub base: Color32,
    pub mantle: Color32,
    pub surface0: Color32,
    pub surface1: Color32,
    pub surface2: Color32,
    pub overlay: Color32,
    pub text: Color32,
    pub subtext: Color32,
    pub accent: Color32,
    pub red: Color32,
    pub green: Color32,
    pub yellow: Color32,
    pub blue: Color32,
    pub purple: Color32,
    pub cyan: Color32,
    pub orange: Color32,
}

const fn hex(c: u32) -> Color32 {
    Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

impl NamedTheme {
    pub const ALL: [NamedTheme; 13] = [
        NamedTheme::CatppuccinLatte,
        NamedTheme::RosePineDawn,
        NamedTheme::GruvboxLight,
        NamedTheme::SolarizedLight,
        NamedTheme::CatppuccinFrappe,
        NamedTheme::CatppuccinMacchiato,
        NamedTheme::CatppuccinMocha,
        NamedTheme::RosePine,
        NamedTheme::RosePineMoon,
        NamedTheme::Nord,
        NamedTheme::Dracula,
        NamedTheme::TokyoNight,
        NamedTheme::GruvboxDark,
    ];

    /// The palette's own name (not translated).
    pub fn name(self) -> &'static str {
        match self {
            NamedTheme::CatppuccinLatte => "Catppuccin Latte",
            NamedTheme::CatppuccinFrappe => "Catppuccin Frappé",
            NamedTheme::CatppuccinMacchiato => "Catppuccin Macchiato",
            NamedTheme::CatppuccinMocha => "Catppuccin Mocha",
            NamedTheme::RosePine => "Rosé Pine",
            NamedTheme::RosePineMoon => "Rosé Pine Moon",
            NamedTheme::RosePineDawn => "Rosé Pine Dawn",
            NamedTheme::Nord => "Nord",
            NamedTheme::Dracula => "Dracula",
            NamedTheme::TokyoNight => "Tokyo Night",
            NamedTheme::GruvboxDark => "Gruvbox Dark",
            NamedTheme::GruvboxLight => "Gruvbox Light",
            NamedTheme::SolarizedLight => "Solarized Light",
        }
    }

    /// The name in `SPIDER_START=theme:…`: lower case with dashes.
    pub fn key(self) -> String {
        self.name()
            .to_lowercase()
            .replace('é', "e")
            .replace(' ', "-")
    }

    pub fn from_key(key: &str) -> Option<NamedTheme> {
        Self::ALL.into_iter().find(|t| t.key() == key)
    }

    pub fn is_dark(self) -> bool {
        self.spec().dark
    }

    /// The syntect theme that suits the palette in diffs.
    pub fn syntax_theme(self) -> &'static str {
        match self {
            NamedTheme::SolarizedLight => "Solarized (light)",
            NamedTheme::GruvboxDark => "base16-eighties.dark",
            NamedTheme::CatppuccinMocha | NamedTheme::Dracula => "base16-mocha.dark",
            t if t.is_dark() => "base16-ocean.dark",
            _ => "InspiredGitHub",
        }
    }

    pub fn spec(self) -> Spec {
        match self {
            // https://catppuccin.com/palette
            NamedTheme::CatppuccinLatte => Spec {
                dark: false,
                base: hex(0xeff1f5),
                mantle: hex(0xe6e9ef),
                surface0: hex(0xdce0e8),
                surface1: hex(0xccd0da),
                surface2: hex(0xbcc0cc),
                overlay: hex(0xacb0be),
                text: hex(0x4c4f69),
                subtext: hex(0x6c6f85),
                accent: hex(0x8839ef),
                red: hex(0xd20f39),
                green: hex(0x40a02b),
                yellow: hex(0xdf8e1d),
                blue: hex(0x1e66f5),
                purple: hex(0x8839ef),
                cyan: hex(0x179299),
                orange: hex(0xfe640b),
            },
            NamedTheme::CatppuccinFrappe => Spec {
                dark: true,
                base: hex(0x303446),
                mantle: hex(0x292c3c),
                surface0: hex(0x414559),
                surface1: hex(0x51576d),
                surface2: hex(0x626880),
                overlay: hex(0x737994),
                text: hex(0xc6d0f5),
                subtext: hex(0xa5adce),
                accent: hex(0xca9ee6),
                red: hex(0xe78284),
                green: hex(0xa6d189),
                yellow: hex(0xe5c890),
                blue: hex(0x8caaee),
                purple: hex(0xca9ee6),
                cyan: hex(0x81c8be),
                orange: hex(0xef9f76),
            },
            NamedTheme::CatppuccinMacchiato => Spec {
                dark: true,
                base: hex(0x24273a),
                mantle: hex(0x1e2030),
                surface0: hex(0x363a4f),
                surface1: hex(0x494d64),
                surface2: hex(0x5b6078),
                overlay: hex(0x6e738d),
                text: hex(0xcad3f5),
                subtext: hex(0xa5adcb),
                accent: hex(0xc6a0f6),
                red: hex(0xed8796),
                green: hex(0xa6da95),
                yellow: hex(0xeed49f),
                blue: hex(0x8aadf4),
                purple: hex(0xc6a0f6),
                cyan: hex(0x8bd5ca),
                orange: hex(0xf5a97f),
            },
            NamedTheme::CatppuccinMocha => Spec {
                dark: true,
                base: hex(0x1e1e2e),
                mantle: hex(0x181825),
                surface0: hex(0x313244),
                surface1: hex(0x45475a),
                surface2: hex(0x585b70),
                overlay: hex(0x6c7086),
                text: hex(0xcdd6f4),
                subtext: hex(0xa6adc8),
                accent: hex(0xcba6f7),
                red: hex(0xf38ba8),
                green: hex(0xa6e3a1),
                yellow: hex(0xf9e2af),
                blue: hex(0x89b4fa),
                purple: hex(0xcba6f7),
                cyan: hex(0x94e2d5),
                orange: hex(0xfab387),
            },
            // https://rosepinetheme.com/palette
            NamedTheme::RosePine => Spec {
                dark: true,
                base: hex(0x191724),
                mantle: hex(0x14121e),
                surface0: hex(0x1f1d2e),
                surface1: hex(0x26233a),
                surface2: hex(0x403d52),
                overlay: hex(0x524f67),
                text: hex(0xe0def4),
                subtext: hex(0x908caa),
                accent: hex(0xebbcba),
                red: hex(0xeb6f92),
                green: hex(0x9ccfd8),
                yellow: hex(0xf6c177),
                blue: hex(0x31748f),
                purple: hex(0xc4a7e7),
                cyan: hex(0x9ccfd8),
                orange: hex(0xebbcba),
            },
            NamedTheme::RosePineMoon => Spec {
                dark: true,
                base: hex(0x232136),
                mantle: hex(0x1d1b2d),
                surface0: hex(0x2a273f),
                surface1: hex(0x393552),
                surface2: hex(0x44415a),
                overlay: hex(0x56526e),
                text: hex(0xe0def4),
                subtext: hex(0x908caa),
                accent: hex(0xea9a97),
                red: hex(0xeb6f92),
                green: hex(0x9ccfd8),
                yellow: hex(0xf6c177),
                blue: hex(0x3e8fb0),
                purple: hex(0xc4a7e7),
                cyan: hex(0x9ccfd8),
                orange: hex(0xea9a97),
            },
            NamedTheme::RosePineDawn => Spec {
                dark: false,
                base: hex(0xfaf4ed),
                mantle: hex(0xf2e9e1),
                surface0: hex(0xf4ede8),
                surface1: hex(0xdfdad9),
                surface2: hex(0xcecacd),
                overlay: hex(0xcecacd),
                text: hex(0x575279),
                subtext: hex(0x797593),
                accent: hex(0xd7827e),
                red: hex(0xb4637a),
                green: hex(0x286983),
                yellow: hex(0xea9d34),
                blue: hex(0x56949f),
                purple: hex(0x907aa9),
                cyan: hex(0x56949f),
                orange: hex(0xd7827e),
            },
            // https://www.nordtheme.com/docs/colors-and-palettes
            NamedTheme::Nord => Spec {
                dark: true,
                base: hex(0x2e3440),
                mantle: hex(0x292e39),
                surface0: hex(0x3b4252),
                surface1: hex(0x434c5e),
                surface2: hex(0x4c566a),
                overlay: hex(0x4c566a),
                text: hex(0xeceff4),
                subtext: hex(0xd8dee9),
                accent: hex(0x88c0d0),
                red: hex(0xbf616a),
                green: hex(0xa3be8c),
                yellow: hex(0xebcb8b),
                blue: hex(0x81a1c1),
                purple: hex(0xb48ead),
                cyan: hex(0x8fbcbb),
                orange: hex(0xd08770),
            },
            // https://draculatheme.com/spec
            NamedTheme::Dracula => Spec {
                dark: true,
                base: hex(0x282a36),
                mantle: hex(0x21222c),
                surface0: hex(0x343746),
                surface1: hex(0x44475a),
                surface2: hex(0x515469),
                overlay: hex(0x6272a4),
                text: hex(0xf8f8f2),
                subtext: hex(0xbdc0d0),
                accent: hex(0xbd93f9),
                red: hex(0xff5555),
                green: hex(0x50fa7b),
                yellow: hex(0xf1fa8c),
                blue: hex(0x8be9fd),
                purple: hex(0xbd93f9),
                cyan: hex(0x8be9fd),
                orange: hex(0xffb86c),
            },
            // https://github.com/folke/tokyonight.nvim (night)
            NamedTheme::TokyoNight => Spec {
                dark: true,
                base: hex(0x1a1b26),
                mantle: hex(0x16161e),
                surface0: hex(0x24283b),
                surface1: hex(0x292e42),
                surface2: hex(0x3b4261),
                overlay: hex(0x414868),
                text: hex(0xc0caf5),
                subtext: hex(0xa9b1d6),
                accent: hex(0x7aa2f7),
                red: hex(0xf7768e),
                green: hex(0x9ece6a),
                yellow: hex(0xe0af68),
                blue: hex(0x7aa2f7),
                purple: hex(0xbb9af7),
                cyan: hex(0x7dcfff),
                orange: hex(0xff9e64),
            },
            // https://github.com/morhetz/gruvbox
            NamedTheme::GruvboxDark => Spec {
                dark: true,
                base: hex(0x282828),
                mantle: hex(0x1d2021),
                surface0: hex(0x32302f),
                surface1: hex(0x3c3836),
                surface2: hex(0x504945),
                overlay: hex(0x665c54),
                text: hex(0xebdbb2),
                subtext: hex(0xa89984),
                accent: hex(0xfe8019),
                red: hex(0xfb4934),
                green: hex(0xb8bb26),
                yellow: hex(0xfabd2f),
                blue: hex(0x83a598),
                purple: hex(0xd3869b),
                cyan: hex(0x8ec07c),
                orange: hex(0xfe8019),
            },
            NamedTheme::GruvboxLight => Spec {
                dark: false,
                base: hex(0xfbf1c7),
                mantle: hex(0xf2e5bc),
                surface0: hex(0xebdbb2),
                surface1: hex(0xd5c4a1),
                surface2: hex(0xbdae93),
                overlay: hex(0xbdae93),
                text: hex(0x3c3836),
                subtext: hex(0x7c6f64),
                accent: hex(0xaf3a03),
                red: hex(0x9d0006),
                green: hex(0x79740e),
                yellow: hex(0xb57614),
                blue: hex(0x076678),
                purple: hex(0x8f3f71),
                cyan: hex(0x427b58),
                orange: hex(0xaf3a03),
            },
            // https://ethanschoonover.com/solarized/
            NamedTheme::SolarizedLight => Spec {
                dark: false,
                base: hex(0xfdf6e3),
                mantle: hex(0xf5efdc),
                surface0: hex(0xeee8d5),
                surface1: hex(0xe0dac6),
                surface2: hex(0xd3cdb9),
                overlay: hex(0x93a1a1),
                text: hex(0x586e75),
                subtext: hex(0x839496),
                accent: hex(0x268bd2),
                red: hex(0xdc322f),
                green: hex(0x859900),
                yellow: hex(0xb58900),
                blue: hex(0x268bd2),
                purple: hex(0x6c71c4),
                cyan: hex(0x2aa198),
                orange: hex(0xcb4b16),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_round_trip() {
        for t in NamedTheme::ALL {
            assert_eq!(NamedTheme::from_key(&t.key()), Some(t), "{}", t.key());
        }
        assert_eq!(
            NamedTheme::from_key("rose-pine-dawn"),
            Some(NamedTheme::RosePineDawn)
        );
    }

    #[test]
    fn old_and_new_theme_settings_load() {
        use crate::settings::ThemeChoice;
        let old: ThemeChoice = serde_json::from_str("\"Dark\"").unwrap();
        assert_eq!(old, ThemeChoice::Dark);
        let new = ThemeChoice::Named(NamedTheme::Nord);
        let text = serde_json::to_string(&new).unwrap();
        assert_eq!(serde_json::from_str::<ThemeChoice>(&text).unwrap(), new);
    }

    #[test]
    fn text_reads_on_the_background() {
        // Relative luminance contrast, WCAG style: at least 4.5 for body text.
        fn lum(c: Color32) -> f32 {
            let f = |x: u8| {
                let v = f32::from(x) / 255.0;
                if v <= 0.03928 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * f(c.r()) + 0.7152 * f(c.g()) + 0.0722 * f(c.b())
        }
        for t in NamedTheme::ALL {
            let s = t.spec();
            let (a, b) = (lum(s.text), lum(s.base));
            let ratio = (a.max(b) + 0.05) / (a.min(b) + 0.05);
            assert!(ratio >= 4.5, "{}: {ratio}", t.name());
            assert_eq!(s.dark, b < 0.2, "{}", t.name());
        }
    }
}
