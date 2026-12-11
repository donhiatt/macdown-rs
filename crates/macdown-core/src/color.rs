//! HTML/CSS color parsing (port of `NSColor+HTML`), used by editor themes.

use crate::color_names::NAMED_COLORS;

/// A color with components in `0.0..=1.0`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rgba {
    pub r: f64,
    pub g: f64,
    pub b: f64,
    pub a: f64,
}

impl Rgba {
    pub const fn new(r: f64, g: f64, b: f64, a: f64) -> Self {
        Self { r, g, b, a }
    }

    /// Parses `RGB` or `RRGGBB` (no leading `#`).
    pub fn from_hex(s: &str) -> Option<Self> {
        let digits = match s.len() {
            3 => 1,
            6 => 2,
            _ => return None,
        };
        if !s.chars().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        let max = if digits == 1 { 15.0 } else { 255.0 };
        let comp = |i: usize| {
            let v = u32::from_str_radix(&s[i * digits..(i + 1) * digits], 16).unwrap();
            v as f64 / max
        };
        Some(Self::new(comp(0), comp(1), comp(2), 1.0))
    }

    /// Parses `#hex`, `rgb(r,g,b)`, `rgba(r,g,b,a)` or a CSS color name.
    pub fn from_html(name: &str) -> Option<Self> {
        if let Some(hex) = name.strip_prefix('#') {
            return Self::from_hex(hex);
        }
        let parts = |trim: &[char], n: usize| -> Option<Vec<f64>> {
            let inner = name.trim_matches(trim);
            let v: Vec<f64> = inner
                .split(',')
                .map(|p| p.trim().parse().unwrap_or(0.0))
                .collect();
            (v.len() == n).then_some(v)
        };
        if name.starts_with("rgba") {
            let v = parts(&['r', 'g', 'b', 'a', '(', ')', ' '], 4)?;
            return Some(Self::new(v[0] / 255.0, v[1] / 255.0, v[2] / 255.0, v[3]));
        }
        if name.starts_with("rgb") {
            let v = parts(&['r', 'g', 'b', '(', ')', ' '], 3)?;
            return Some(Self::new(v[0] / 255.0, v[1] / 255.0, v[2] / 255.0, 1.0));
        }
        let lower = name.to_lowercase();
        NAMED_COLORS
            .iter()
            .find(|(n, _)| *n == lower)
            .and_then(|(_, hex)| Self::from_hex(hex))
    }

    /// 8-bit RGBA, for GUI toolkits.
    pub fn to_u8(self) -> [u8; 4] {
        let q = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        [q(self.r), q(self.g), q(self.b), q(self.a)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_string_to_color() {
        let c = Rgba::from_html("#123456").unwrap();
        assert_eq!(c.r, 0x12 as f64 / 255.0);
        assert_eq!(c.g, 0x34 as f64 / 255.0);
        assert_eq!(c.b, 0x56 as f64 / 255.0);
    }

    #[test]
    fn short_hex() {
        let c = Rgba::from_html("#f00").unwrap();
        assert_eq!((c.r, c.g, c.b), (1.0, 0.0, 0.0));
    }

    #[test]
    fn color_name_to_color() {
        let c = Rgba::from_html("red").unwrap();
        assert_eq!((c.r, c.g, c.b), (1.0, 0.0, 0.0));
        assert_eq!(Rgba::from_html("RebeccaPurple"), None);
        assert!(Rgba::from_html("Tomato").is_some(), "names are case-insensitive");
    }

    #[test]
    fn rgb_and_rgba() {
        let c = Rgba::from_html("rgb(255, 0, 51)").unwrap();
        assert_eq!((c.r, c.g, c.b, c.a), (1.0, 0.0, 0.2, 1.0));
        let c = Rgba::from_html("rgba(0,0,255,0.5)").unwrap();
        assert_eq!((c.b, c.a), (1.0, 0.5));
        assert_eq!(Rgba::from_html("rgb(1,2)"), None);
    }

    #[test]
    fn rejects_bad_hex() {
        assert_eq!(Rgba::from_html("#12345"), None);
        assert_eq!(Rgba::from_html("#zzzzzz"), None);
    }
}
