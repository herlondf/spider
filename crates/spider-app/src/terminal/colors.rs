//! Terminal colors in the app's theme: the 16 ANSI colors per theme, the
//! 256-color cube and grays, true color, and the cell attributes (bold
//! brightens, dim fades, inverse swaps).

use eframe::egui::Color32;

/// The colors a theme gives the terminal.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Scheme {
    pub foreground: Color32,
    pub background: Color32,
    pub cursor: Color32,
    pub selection: Color32,
    /// Black, red, green, yellow, blue, magenta, cyan, white, then the bright ones.
    pub ansi: [Color32; 16],
}

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

impl Scheme {
    /// For the dark theme: the panel colors with soft ANSI colors.
    pub fn dark(background: Color32, foreground: Color32, accent: Color32) -> Self {
        Self {
            foreground,
            background,
            cursor: accent,
            selection: Color32::from_rgba_unmultiplied(0x5B, 0x8D, 0xEF, 0x60),
            ansi: [
                rgb(0x3B3E45),
                rgb(0xE5675F),
                rgb(0x8FC66E),
                rgb(0xE5B65C),
                rgb(0x5FA3E8),
                rgb(0xC680DD),
                rgb(0x4FC1C9),
                rgb(0xC9CDD4),
                rgb(0x6B707A),
                rgb(0xFF8A80),
                rgb(0xB0E08C),
                rgb(0xFFD47A),
                rgb(0x8CC4FF),
                rgb(0xE0A6F2),
                rgb(0x7EE0E6),
                rgb(0xF4F5F7),
            ],
        }
    }

    /// For the light theme: darker colors that read on white.
    pub fn light(background: Color32, foreground: Color32, accent: Color32) -> Self {
        Self {
            foreground,
            background,
            cursor: accent,
            selection: Color32::from_rgba_unmultiplied(0x3A, 0x7B, 0xD5, 0x50),
            ansi: [
                rgb(0x24262B),
                rgb(0xC0392B),
                rgb(0x3D8A2E),
                rgb(0x9A6A00),
                rgb(0x2F6FBE),
                rgb(0x9B3FB0),
                rgb(0x1F8A93),
                rgb(0xA4A8B0),
                rgb(0x5C6068),
                rgb(0xE0473A),
                rgb(0x4FA63C),
                rgb(0xB88200),
                rgb(0x3E86DE),
                rgb(0xB654CE),
                rgb(0x26A3AD),
                rgb(0xD7DAE0),
            ],
        }
    }

    /// For the high-contrast theme: saturated colors on black.
    pub fn high_contrast(background: Color32, foreground: Color32, accent: Color32) -> Self {
        Self {
            foreground,
            background,
            cursor: accent,
            selection: Color32::from_rgba_unmultiplied(0x4D, 0xA3, 0xFF, 0x80),
            ansi: [
                rgb(0x000000),
                rgb(0xFF5555),
                rgb(0x55FF55),
                rgb(0xFFFF55),
                rgb(0x6EA8FF),
                rgb(0xFF66FF),
                rgb(0x55FFFF),
                rgb(0xE6E6E6),
                rgb(0x9A9A9A),
                rgb(0xFF8080),
                rgb(0x9CFF9C),
                rgb(0xFFFF9C),
                rgb(0x9CC6FF),
                rgb(0xFF9CFF),
                rgb(0x9CFFFF),
                rgb(0xFFFFFF),
            ],
        }
    }

    /// An indexed color: the scheme's 16, then the 6×6×6 cube and 24 grays.
    pub fn indexed(&self, i: u8) -> Color32 {
        match i {
            0..=15 => self.ansi[i as usize],
            16..=231 => {
                let i = i - 16;
                let level = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
                Color32::from_rgb(level(i / 36), level((i / 6) % 6), level(i % 6))
            }
            _ => {
                let v = 8 + (i - 232) * 10;
                Color32::from_rgb(v, v, v)
            }
        }
    }

    /// The colors a cell is painted with: (text, background), `None` for the
    /// panel background.
    pub fn cell_colors(&self, cell: &CellStyle) -> (Color32, Option<Color32>) {
        let mut fg = match cell.fg {
            vt100::Color::Default => self.foreground,
            // Bold text in one of the 8 basic colors shows the bright one.
            vt100::Color::Idx(i) if cell.bold && i < 8 => self.indexed(i + 8),
            vt100::Color::Idx(i) => self.indexed(i),
            vt100::Color::Rgb(r, g, b) => Color32::from_rgb(r, g, b),
        };
        let mut bg = match cell.bg {
            vt100::Color::Default => None,
            vt100::Color::Idx(i) => Some(self.indexed(i)),
            vt100::Color::Rgb(r, g, b) => Some(Color32::from_rgb(r, g, b)),
        };
        if cell.inverse {
            let back = bg.unwrap_or(self.background);
            bg = Some(fg);
            fg = back;
        }
        if cell.dim {
            fg = mix(fg, bg.unwrap_or(self.background), 0.45);
        }
        (fg, bg)
    }
}

/// The attributes that decide a cell's colors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CellStyle {
    pub fg: vt100::Color,
    pub bg: vt100::Color,
    pub bold: bool,
    pub dim: bool,
    pub italic: bool,
    pub underline: bool,
    pub inverse: bool,
}

impl CellStyle {
    pub fn of(cell: &vt100::Cell) -> Self {
        Self {
            fg: cell.fgcolor(),
            bg: cell.bgcolor(),
            bold: cell.bold(),
            dim: cell.dim(),
            italic: cell.italic(),
            underline: cell.underline(),
            inverse: cell.inverse(),
        }
    }
}

/// `a` moved toward `b` by `t` (0 = a, 1 = b).
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scheme() -> Scheme {
        Scheme::dark(Color32::BLACK, Color32::WHITE, Color32::RED)
    }

    #[test]
    fn indexed_colors() {
        let s = scheme();
        assert_eq!(s.indexed(1), s.ansi[1]);
        assert_eq!(s.indexed(16), Color32::from_rgb(0, 0, 0));
        assert_eq!(s.indexed(21), Color32::from_rgb(0, 0, 255));
        assert_eq!(s.indexed(196), Color32::from_rgb(255, 0, 0));
        assert_eq!(s.indexed(231), Color32::from_rgb(255, 255, 255));
        assert_eq!(s.indexed(232), Color32::from_rgb(8, 8, 8));
        assert_eq!(s.indexed(255), Color32::from_rgb(238, 238, 238));
    }

    #[test]
    fn cell_attributes() {
        let s = scheme();
        let plain = CellStyle::default();
        assert_eq!(s.cell_colors(&plain), (Color32::WHITE, None));
        let red = CellStyle {
            fg: vt100::Color::Idx(1),
            ..plain
        };
        assert_eq!(s.cell_colors(&red).0, s.ansi[1]);
        let bold_red = CellStyle { bold: true, ..red };
        assert_eq!(s.cell_colors(&bold_red).0, s.ansi[9]);
        let rgb = CellStyle {
            fg: vt100::Color::Rgb(1, 2, 3),
            bg: vt100::Color::Rgb(4, 5, 6),
            ..plain
        };
        let (fg, bg) = s.cell_colors(&rgb);
        assert_eq!(fg, Color32::from_rgb(1, 2, 3));
        assert_eq!(bg, Some(Color32::from_rgb(4, 5, 6)));
        let inverse = CellStyle {
            inverse: true,
            ..plain
        };
        assert_eq!(
            s.cell_colors(&inverse),
            (Color32::BLACK, Some(Color32::WHITE))
        );
        let dim = CellStyle { dim: true, ..plain };
        let (fg, _) = s.cell_colors(&dim);
        assert!(fg.r() < 255 && fg.r() > 0);
    }

    #[test]
    fn parsed_output_keeps_its_colors() {
        let mut p = vt100::Parser::new(
            std::num::NonZeroU16::new(2).unwrap(),
            std::num::NonZeroU16::new(20).unwrap(),
            0,
        );
        p.process(b"\x1b[1;31mE\x1b[0m\x1b[38;2;10;20;30mT\x1b[48;5;21mB\x1b[7mI");
        let cell = |c| CellStyle::of(p.screen().cell(0, c).unwrap());
        let s = scheme();
        assert_eq!(s.cell_colors(&cell(0)).0, s.ansi[9]);
        assert_eq!(s.cell_colors(&cell(1)).0, Color32::from_rgb(10, 20, 30));
        assert_eq!(
            s.cell_colors(&cell(2)).1,
            Some(Color32::from_rgb(0, 0, 255))
        );
        // Inverse: the blue background becomes the text color.
        assert_eq!(s.cell_colors(&cell(3)).0, Color32::from_rgb(0, 0, 255));
    }
}
