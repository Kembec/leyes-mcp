//! HTML entities that a source left in its text (`modificaci&oacute;n`).

use std::borrow::Cow;

const NAMED: &[(&str, &str)] = &[
    ("aacute", "á"), ("eacute", "é"), ("iacute", "í"), ("oacute", "ó"), ("uacute", "ú"), ("ntilde", "ñ"),
    ("Aacute", "Á"), ("Eacute", "É"), ("Iacute", "Í"), ("Oacute", "Ó"), ("Uacute", "Ú"), ("Ntilde", "Ñ"),
    ("iuml", "ï"), ("uuml", "ü"), ("Uuml", "Ü"), ("uml", "¨"), ("ordm", "º"), ("ordf", "ª"), ("deg", "°"), ("quot", "\""),
    ("iquest", "¿"), ("iexcl", "¡"), ("laquo", "«"), ("raquo", "»"), ("ldquo", "“"), ("rdquo", "”"),
    ("lsquo", "‘"), ("rsquo", "’"), ("ndash", "–"), ("mdash", "—"), ("hellip", "…"), ("nbsp", " "), ("shy", ""),
    ("amp", "&"), ("lt", "<"), ("gt", ">"),
];
/// The longest entity worth looking for, without its `&`.
const LONGEST: usize = 9;

/// Each entity becomes its character. What is not one («&c;») stays as it is.
pub fn decode(text: &str) -> Cow<'_, str> {
    if !text.contains('&') {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at + 1..];
        let known = rest.bytes().take(LONGEST).position(|b| b == b';').and_then(|end| Some((end, one(&rest[..end])?)));
        match known {
            Some((end, character)) => {
                out.push_str(&character);
                rest = &rest[end + 1..];
            }
            None => out.push('&'),
        }
    }
    out.push_str(rest);
    Cow::Owned(out)
}

fn one(name: &str) -> Option<String> {
    let Some(code) = name.strip_prefix('#') else {
        return NAMED.iter().find(|(n, _)| *n == name).map(|(_, c)| (*c).to_string());
    };
    let code = match code.strip_prefix(['x', 'X']) {
        Some(hex) => u32::from_str_radix(hex, 16).ok()?,
        None => code.parse().ok()?,
    };
    let character = char::from_u32(code)?;
    match character {
        '\u{a0}' => Some(" ".into()),
        c if c.is_control() => None,
        c => Some(c.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::decode;

    #[test]
    fn an_entity_becomes_its_character_and_the_rest_stays() {
        for (source, clean) in [
            ("modificaci&oacute;n del C&oacute;digo", "modificación del Código"),
            ("N&ordm; 5 &#8211; A&#241;o&#160;2010 &#x2014;", "Nº 5 – Año 2010 —"),
            ("Pérez & Cía; etc., &c; &rut; &", "Pérez & Cía; etc., &c; &rut; &"),
            ("&amp;oacute; &#0; &#xD800;", "&oacute; &#0; &#xD800;"),
            ("á&ñóú;x", "á&ñóú;x"),
        ] {
            assert_eq!(decode(source), clean);
        }
    }
}
