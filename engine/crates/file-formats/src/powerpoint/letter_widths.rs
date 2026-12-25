//! How wide letters are, in thousandths of their size: measured in the fonts that most slides are written in. Other
//! fonts are compared with Arial by the average width of an English text.

use unicode_normalization::char::decompose_canonical;

/// From the space to the tilde.
const ARIAL: [u16; 95] = [
    278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556,
    556, 556, 556, 556, 556, 556, 556, 278, 278, 584, 584, 584, 556, 1015, 667, 667, 722, 722, 667,
    611, 778, 722, 278, 500, 667, 556, 833, 722, 778, 667, 778, 722, 667, 611, 722, 667, 944, 667,
    667, 611, 278, 278, 278, 469, 556, 333, 556, 556, 500, 556, 556, 278, 556, 556, 222, 222, 500,
    222, 833, 556, 556, 556, 556, 333, 500, 278, 556, 500, 722, 500, 500, 500, 334, 260, 334, 584,
];

const CALIBRI: [u16; 95] = [
    226, 326, 401, 498, 507, 715, 682, 221, 303, 303, 498, 498, 250, 306, 252, 386, 507, 507, 507,
    507, 507, 507, 507, 507, 507, 507, 268, 268, 498, 498, 498, 463, 894, 579, 544, 533, 615, 488,
    459, 631, 623, 252, 319, 520, 420, 855, 646, 662, 517, 673, 543, 459, 487, 642, 567, 890, 519,
    487, 468, 307, 386, 307, 498, 498, 291, 479, 525, 423, 525, 498, 305, 471, 525, 229, 239, 455,
    229, 799, 525, 527, 525, 525, 349, 391, 335, 525, 452, 715, 433, 453, 395, 314, 460, 314, 498,
];

const TIMES: [u16; 95] = [
    250, 333, 408, 500, 500, 833, 778, 180, 333, 333, 500, 564, 250, 333, 250, 278, 500, 500, 500,
    500, 500, 500, 500, 500, 500, 500, 278, 278, 564, 564, 564, 444, 921, 722, 667, 667, 722, 611,
    556, 722, 722, 333, 389, 722, 611, 889, 722, 722, 556, 722, 667, 556, 611, 722, 722, 944, 722,
    722, 611, 333, 278, 333, 469, 500, 333, 444, 500, 444, 500, 444, 333, 500, 500, 278, 278, 500,
    278, 778, 500, 500, 500, 500, 333, 389, 278, 500, 500, 722, 500, 500, 444, 480, 200, 480, 541,
];

/// Parts of names of fonts, and how wide their letters are compared with Arial. The first that fits counts.
const COMPARED_WITH_ARIAL: [(&str, f64); 26] = [
    ("arial narrow", 0.82),
    ("aptos narrow", 0.89),
    ("aptos", 0.97),
    ("condensed", 0.75),
    ("cambria", 0.97),
    ("candara", 0.95),
    ("corbel", 0.93),
    ("constantia", 0.98),
    ("century", 1.07),
    ("franklin", 0.96),
    ("gill sans", 0.92),
    ("tw cen", 0.89),
    ("verdana", 1.14),
    ("lucida", 1.10),
    ("trebuchet", 1.02),
    ("comic", 1.05),
    ("rockwell", 1.04),
    ("garamond", 0.85),
    ("montserrat", 1.13),
    ("poppins", 1.13),
    ("open sans", 1.05),
    ("consol", 1.22),
    ("courier", 1.33),
    ("mono", 1.33),
    ("menlo", 1.33),
    ("avenir next", 1.05),
];

/// How much wider bold letters are.
const BOLD: f64 = 1.05;

/// The widths of the letters of a font.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct LetterWidths {
    latin: &'static [u16; 95],
    factor: f64,
}

impl LetterWidths {
    pub(super) fn of(font: &str, is_bold: bool) -> Self {
        let font = font.to_lowercase();
        let (latin, factor) = if font.contains("calibri") || font.contains("carlito") {
            (&CALIBRI, 1.0)
        } else if font.contains("times") {
            (&TIMES, 1.0)
        } else {
            let known = COMPARED_WITH_ARIAL.iter();
            let factor = known
                .filter(|(name, _)| font.contains(name))
                .map(|(_, factor)| *factor);
            (&ARIAL, factor.into_iter().next().unwrap_or(1.0))
        };
        Self {
            latin,
            factor: if is_bold { factor * BOLD } else { factor },
        }
    }

    /// The width of a text in letters of size 1.
    pub(super) fn width(&self, text: &str) -> f64 {
        text.chars().map(|sign| self.width_of(sign)).sum()
    }

    fn width_of(&self, sign: char) -> f64 {
        if let Some(width) = self.latin_width(sign) {
            return width;
        }
        match sign {
            _ if is_wide(sign) => 1.0,
            // Hangul.
            '\u{ac00}'..='\u{d7a3}' => 0.92,
            // Marks above and below other letters.
            '\u{300}'..='\u{36f}'
            | '\u{591}'..='\u{5c7}'
            | '\u{610}'..='\u{61a}'
            | '\u{64b}'..='\u{65f}'
            | '\u{e31}'
            | '\u{e34}'..='\u{e3a}'
            | '\u{e47}'..='\u{e4e}'
            | '\u{200b}'..='\u{200f}' => 0.0,
            // Arabic.
            '\u{600}'..='\u{6ff}' => 0.45,
            '\u{2013}' | '\u{2018}'..='\u{201f}' => 0.4 * self.factor,
            sign if sign.is_whitespace() => 0.27,
            _ => {
                // "é" is as wide as "e".
                let mut first = None;
                decompose_canonical(sign, |part| {
                    first.get_or_insert(part);
                });
                let base = first.and_then(|first| self.latin_width(first));
                let usual = if sign.is_uppercase() { 0.68 } else { 0.55 };
                base.unwrap_or(usual * self.factor)
            }
        }
    }

    fn latin_width(&self, sign: char) -> Option<f64> {
        let at = u32::from(sign).checked_sub(0x20)?;
        let width = self.latin.get(usize::try_from(at).ok()?)?;
        Some(f64::from(*width) / 1000.0 * self.factor)
    }
}

/// Whether a line can end on either side of it, as with Chinese and Japanese signs.
pub(super) fn is_wide(sign: char) -> bool {
    matches!(sign, '\u{2e80}'..='\u{a4cf}' | '\u{f900}'..='\u{faff}' | '\u{ff00}'..='\u{ff60}' | '\u{20000}'..='\u{3ffff}')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is_near(is: f64, wanted: f64) {
        assert!((is - wanted).abs() < 1e-9, "{is} instead of {wanted}");
    }

    #[test]
    fn each_font_has_its_own_widths() {
        let width = |font, is_bold| LetterWidths::of(font, is_bold).width("Wi");
        is_near(width("Arial", false), 0.944 + 0.222);
        is_near(width("Calibri Light", false), 0.890 + 0.229);
        is_near(width("Times New Roman", false), 0.944 + 0.278);
        is_near(width("A font nobody knows", false), width("Arial", false));
        is_near(width("Verdana", false), width("Arial", false) * 1.14);
        is_near(width("Arial Narrow", false), width("Arial", false) * 0.82);
        assert!(width("Calibri", true) > width("Calibri", false));
    }

    #[test]
    fn letters_of_other_scripts_have_widths_too() {
        let widths = LetterWidths::of("Arial", false);
        is_near(widths.width("\u{e9}\u{dc}"), widths.width("eU"));
        is_near(widths.width("\u{4e2d}\u{6587}\u{3002}"), 3.0);
        is_near(widths.width("\u{ac00}"), 0.92);
        // Vowel marks of Arabic, Hebrew and Thai stand above or below other letters.
        is_near(widths.width("\u{64e}\u{5b8}\u{e35}\u{301}\u{200b}"), 0.0);
        assert!(widths.width("\u{416}") > widths.width("\u{436}"));
    }
}
