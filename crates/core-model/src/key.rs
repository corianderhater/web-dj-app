//! Musical keys in standard and Camelot notation.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Key {
    /// Pitch class of the tonic, 0 = C.
    pub tonic: u8,
    pub minor: bool,
}

const MAJOR: [&str; 12] = ["C", "Db", "D", "Eb", "E", "F", "F#", "G", "Ab", "A", "Bb", "B"];
const MINOR: [&str; 12] = ["Cm", "C#m", "Dm", "Ebm", "Em", "Fm", "F#m", "Gm", "Abm", "Am", "Bbm", "Bm"];

impl Key {
    pub fn name(self) -> &'static str {
        if self.minor { MINOR[self.tonic as usize % 12] } else { MAJOR[self.tonic as usize % 12] }
    }

    pub fn camelot(self) -> String {
        // Camelot numbers walk the circle of fifths; 8A is A minor, 8B is C major.
        let major_tonic = if self.minor { (self.tonic + 3) % 12 } else { self.tonic % 12 };
        let n = (major_tonic as u32 * 7 + 7) % 12 + 1;
        format!("{n}{}", if self.minor { 'A' } else { 'B' })
    }

    /// Reads musical ("F#m", "Gbmin", "A maj"), Camelot ("8A") and Open Key ("1m") names.
    pub fn parse(s: &str) -> Option<Key> {
        let s = s.trim();
        let first = s.chars().next()?;
        if first.is_ascii_digit() {
            let digits: String = s.chars().take_while(|c| c.is_ascii_digit()).collect();
            let n: u8 = digits.parse().ok().filter(|n| (1..=12).contains(n))?;
            // Open Key counts the same circle from C, seven steps behind Camelot.
            let (minor, n) = match s[digits.len()..].trim() {
                "A" | "a" => (true, n),
                "B" | "b" => (false, n),
                "m" | "M" => (true, (n + 6) % 12 + 1),
                "d" | "D" => (false, (n + 6) % 12 + 1),
                _ => return None,
            };
            let code = format!("{n}{}", if minor { 'A' } else { 'B' });
            return (0..12).map(|tonic| Key { tonic, minor }).find(|k| k.camelot() == code);
        }
        let base: i32 = match first.to_ascii_uppercase() {
            'C' => 0, 'D' => 2, 'E' => 4, 'F' => 5, 'G' => 7, 'A' => 9, 'B' => 11,
            _ => return None,
        };
        let mut rest = &s[1..];
        let mut shift = 0;
        if let Some(r) = rest.strip_prefix(['#', '♯']) {
            (shift, rest) = (1, r);
        } else if let Some(r) = rest.strip_prefix(['b', '♭']) {
            (shift, rest) = (-1, r);
        }
        let rest = rest.trim();
        let minor = match rest {
            "" | "M" | "maj" | "Maj" | "major" | "Major" => false,
            "m" | "min" | "Min" | "minor" | "Minor" => true,
            _ => return None,
        };
        Some(Key { tonic: (base + shift).rem_euclid(12) as u8, minor })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn camelot_wheel() {
        for (name, code) in [("Am", "8A"), ("C", "8B"), ("F#m", "11A"), ("E", "12B"), ("Abm", "1A"), ("Db", "3B"), ("Bbm", "3A")] {
            let k = Key::parse(name).unwrap();
            assert_eq!(k.camelot(), code, "{name}");
            assert_eq!(Key::parse(code), Some(k), "{code}");
            assert_eq!(k.name(), name);
        }
        assert_eq!(Key::parse("Gbmin"), Key::parse("F#m"));
        for (open, name) in [("1m", "Am"), ("1d", "C"), ("6m", "Abm"), ("12m", "Dm"), ("7d", "F#"), ("08A", "Am")] {
            assert_eq!(Key::parse(open), Key::parse(name), "{open}");
        }
        assert_eq!(Key::parse("13A"), None);
        assert_eq!(Key::parse("hello"), None);
    }
}
