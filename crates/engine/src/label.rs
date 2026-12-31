//! The place of an article inside its norm.

use serde::{Deserialize, Serialize};

/// Position of an article or provision inside a norm, packed so that it can be compared and looked up.
///
/// Layout: kind (2 bits), provision group (3), number (16), suffix (8).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Label(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LabelKind {
    None,
    Arabic,
    Roman,
    Provision,
}

pub const PROVISION_GROUPS: &[(&str, &str)] = &[
    ("", "Disposición"),
    ("complementaria", "Disposición Complementaria"),
    ("final", "Disposición Complementaria Final"),
    ("transitoria", "Disposición Complementaria Transitoria"),
    ("modificatoria", "Disposición Complementaria Modificatoria"),
    ("derogatoria", "Disposición Complementaria Derogatoria"),
];

const ORDINALS: &[&str] = &[
    "Única", "Primera", "Segunda", "Tercera", "Cuarta", "Quinta", "Sexta", "Séptima", "Octava",
    "Novena", "Décima", "Undécima", "Duodécima", "Decimotercera", "Decimocuarta", "Decimoquinta",
    "Decimosexta", "Decimoséptima", "Decimoctava", "Decimonovena", "Vigésima",
];

impl Label {
    pub const NONE: Label = Label(0);

    fn pack(kind: u32, group: u32, number: u32, suffix: u32) -> Label {
        Label(kind << 27 | group << 24 | number << 8 | suffix)
    }

    pub fn arabic(number: u16, suffix: Option<char>) -> Label {
        Self::pack(1, 0, number.into(), suffix_code(suffix))
    }

    pub fn roman(number: u16) -> Label {
        Self::pack(2, 0, number.into(), 0)
    }

    /// `group` indexes [`PROVISION_GROUPS`]; number 0 is "Única".
    pub fn provision(group: usize, number: u16) -> Label {
        Self::pack(3, group as u32, number.into(), 0)
    }

    pub fn kind(self) -> LabelKind {
        match self.0 >> 27 {
            1 => LabelKind::Arabic,
            2 => LabelKind::Roman,
            3 => LabelKind::Provision,
            _ => LabelKind::None,
        }
    }

    pub fn group(self) -> usize {
        (self.0 >> 24 & 7) as usize
    }

    pub fn number(self) -> u16 {
        (self.0 >> 8) as u16
    }

    pub fn suffix(self) -> Option<char> {
        match self.0 & 0xff {
            0 => None,
            n => Some((b'A' + (n as u8 - 1)) as char),
        }
    }

    /// Text used in a citation: `art. 108-B`, `art. IV del Título Preliminar`.
    pub fn cite(self) -> String {
        match self.kind() {
            LabelKind::None => String::new(),
            LabelKind::Arabic => format!("art. {}", self.short()),
            LabelKind::Roman => format!("art. {} del Título Preliminar", self.short()),
            LabelKind::Provision => {
                let name = PROVISION_GROUPS.get(self.group()).map_or("Disposición", |g| g.1);
                match ORDINALS.get(self.number() as usize) {
                    Some(ordinal) => format!("{ordinal} {name}"),
                    None => format!("{}.ª {name}", self.number()),
                }
            }
        }
    }

    pub fn short(self) -> String {
        match (self.kind(), self.suffix()) {
            (LabelKind::Arabic, Some(suffix)) => format!("{}-{}", self.number(), suffix),
            (LabelKind::Arabic, None) => self.number().to_string(),
            (LabelKind::Roman, _) => roman(self.number()),
            (LabelKind::Provision, _) => self.cite(),
            (LabelKind::None, _) => String::new(),
        }
    }
}

fn suffix_code(suffix: Option<char>) -> u32 {
    match suffix {
        Some(c) if c.is_ascii_alphabetic() => (c.to_ascii_uppercase() as u8 - b'A' + 1).into(),
        _ => 0,
    }
}

pub fn roman(mut n: u16) -> String {
    const PARTS: &[(u16, &str)] =
        &[(50, "L"), (40, "XL"), (10, "X"), (9, "IX"), (5, "V"), (4, "IV"), (1, "I")];
    let mut out = String::new();
    for &(value, digits) in PARTS {
        while n >= value {
            out.push_str(digits);
            n -= value;
        }
    }
    out
}

pub fn parse_roman(text: &str) -> Option<u16> {
    let mut total = 0u16;
    let mut previous = 0u16;
    for c in text.bytes().rev() {
        let value = match c.to_ascii_uppercase() {
            b'I' => 1,
            b'V' => 5,
            b'X' => 10,
            b'L' => 50,
            _ => return None,
        };
        if value < previous {
            total = total.checked_sub(value)?;
        } else {
            total = total.checked_add(value)?;
            previous = value;
        }
    }
    // Reject shapes such as "IIX" that no text uses as a number.
    (total > 0 && roman(total).eq_ignore_ascii_case(text)).then_some(total)
}
