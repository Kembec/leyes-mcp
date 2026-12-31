//! Folding, tokenising and stemming of Spanish text.
//!
//! Everything works on text without accents, because people search without them: `indemnizacion`
//! and `indemnización` have to be the same term on both sides.

/// Lower-case ASCII form of a character, or `None` when it separates words.
pub fn fold_char(c: char) -> Option<char> {
    match c {
        'a'..='z' | '0'..='9' => Some(c),
        'A'..='Z' => Some(c.to_ascii_lowercase()),
        'á' | 'à' | 'ä' | 'â' | 'ã' | 'Á' | 'À' | 'Ä' | 'Â' | 'Ã' => Some('a'),
        'é' | 'è' | 'ë' | 'ê' | 'É' | 'È' | 'Ë' | 'Ê' => Some('e'),
        'í' | 'ì' | 'ï' | 'î' | 'Í' | 'Ì' | 'Ï' | 'Î' => Some('i'),
        'ó' | 'ò' | 'ö' | 'ô' | 'õ' | 'Ó' | 'Ò' | 'Ö' | 'Ô' | 'Õ' => Some('o'),
        'ú' | 'ù' | 'ü' | 'û' | 'Ú' | 'Ù' | 'Ü' | 'Û' => Some('u'),
        'ñ' | 'Ñ' => Some('n'),
        'ç' | 'Ç' => Some('c'),
        _ => None,
    }
}

/// Combining marks appear when a source is not NFC; they join the previous letter.
fn is_combining(c: char) -> bool {
    ('\u{0300}'..='\u{036f}').contains(&c)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token {
    pub start: usize,
    pub end: usize,
    pub folded: String,
}

/// Where the word goes on when a line break cuts it at the hyphen in `at`: `suple-` / `mentario`. Both
/// halves have the same case; anything else (`1990-` / `TR`, a dash before a name) is not one word.
fn resumes(text: &str, at: usize, hyphen: char) -> Option<usize> {
    let before = text[..at].chars().next_back().filter(|c| c.is_alphabetic())?;
    let rest = &text[at + hyphen.len_utf8()..];
    let next_line = rest.trim_start_matches([' ', '\t', '\r']).strip_prefix('\n')?.trim_start();
    let after = next_line.chars().next().filter(|c| c.is_alphabetic())?;
    (before.is_lowercase() == after.is_lowercase()).then(|| text.len() - next_line.len())
}

/// Calls `f(start, end, folded)` for every word, without allocating per word. A word cut by the end of a
/// line is one word.
pub fn for_each_word(text: &str, mut f: impl FnMut(usize, usize, &str)) {
    let mut word = String::with_capacity(32);
    let mut start = 0;
    let mut end = 0;
    let mut resume = 0;
    for (at, c) in text.char_indices() {
        if at < resume {
            continue;
        }
        if matches!(c, '-' | '\u{ad}') && !word.is_empty() {
            if let Some(next) = resumes(text, at, c) {
                resume = next;
                continue;
            }
        }
        if let Some(folded) = fold_char(c) {
            if word.is_empty() {
                start = at;
            }
            word.push(folded);
            end = at + c.len_utf8();
        } else if is_combining(c) && !word.is_empty() {
            end = at + c.len_utf8();
        } else if !word.is_empty() {
            f(start, end, &word);
            word.clear();
        }
    }
    if !word.is_empty() {
        f(start, end, &word);
    }
}

pub fn words(text: &str) -> Vec<Token> {
    let mut out = Vec::new();
    for_each_word(text, |start, end, folded| out.push(Token { start, end, folded: folded.into() }));
    out
}

/// Folded words joined by one space, the form used to compare names.
pub fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for_each_word(text, |_, _, w| {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(w);
    });
    out
}

/// Key shared by the spellings that sound the same in Peru: `prosesal sivil` and `procesal civil`.
/// Takes a folded word.
pub fn sound(folded: &str) -> String {
    let w = folded.as_bytes();
    let at = |i: usize| w.get(i).copied().unwrap_or(b' ');
    let soft = |i: usize| matches!(at(i), b'e' | b'i');
    let mut out = String::with_capacity(w.len());
    let mut i = 0;
    while i < w.len() {
        let (key, used) = match (w[i], at(i + 1)) {
            (b'c', b'h') => ('#', 2),
            (b'c', _) if soft(i + 1) => ('s', 1),
            (b'c', _) => ('k', 1),
            (b'q', b'u') if soft(i + 2) => ('k', 2),
            (b'g', b'u') if soft(i + 2) => ('g', 2),
            (b'g', _) if soft(i + 1) => ('j', 1),
            (b'l', b'l') => ('y', 2),
            (b'z' | b'x', _) => ('s', 1),
            (b'v', _) => ('b', 1),
            (b'h', _) => (' ', 1),
            (other, _) => (other as char, 1),
        };
        if key != ' ' && !out.ends_with(key) {
            out.push(key);
        }
        i += used;
    }
    out
}

/// Whether `typed` is `word`, a long one, with a letter missing after the first. An added or changed letter is
/// not taken for a slip: it makes another word («maternidad» and «paternidad», «barcos» and «bancos»).
pub fn lacks_a_letter(typed: &str, word: &str) -> bool {
    let (typed, word) = (typed.as_bytes(), word.as_bytes());
    if typed.len() < 6 || typed.len() + 1 != word.len() {
        return false;
    }
    let at = typed.iter().zip(word).take_while(|(a, b)| a == b).count();
    at > 0 && typed[at..] == word[at + 1..]
}

const STOPWORDS: &[&str] = &[
    "a", "al", "algo", "ante", "aquel", "aquella", "asi", "aun", "aunque", "bajo", "cada", "como",
    "con", "contra", "cual", "cuales", "cuando", "cuya", "cuyo", "cuyos", "de", "del", "desde",
    "dicha", "dicho", "dichos", "donde", "e", "el", "ella", "ellas", "ellos", "en", "entre", "era",
    "es", "esa", "ese", "eso", "esta", "este", "esto", "estos", "estas", "fue", "ha", "haber",
    "han", "hasta", "hay", "la", "las", "le", "les", "lo", "los", "mas", "me", "mi", "mis", "muy",
    "ni", "no", "nos", "o", "os", "para", "pero", "por", "porque", "pues", "que", "quien",
    "quienes", "se", "sea", "sean", "ser", "si", "sido", "sin", "sobre", "solo", "son", "su",
    "sus", "tal", "tambien", "te", "tiene", "tienen", "tu", "un", "una", "unas", "uno", "unos",
    "y", "ya", "yo", "dice", "puede", "puedo", "pueden", "debe", "deben", "ahi", "qué", "estoy",
    "tengo", "soy", "va", "van", "voy", "hacer", "hace", "hacen", "cuanto", "cuanta", "cuantos",
    "cuantas", "quiero", "saber", "toca", "vale", "ahora", "despues", "antes", "tener", "esa",
    "esos", "esas", "estan", "siguen", "sigue", "dar", "da", "dan", "poner", "otro", "otra",
    "otros", "otras", "todo", "toda", "todos", "todas", "mismo", "misma", "articulo", "articulos",
    "art", "numero", "nro", "presente",
];

pub fn is_stopword(folded: &str) -> bool {
    // The list is short and the caller already filtered by length, so a scan beats a hash here.
    folded.len() <= 9 && STOPWORDS.contains(&folded)
}

/// Longest term kept in the index; longer runs are scanner noise or identifiers nobody types.
const MAX_TERM: usize = 28;

/// The index term of a folded word, or `None` when the word carries no search value.
pub fn term(folded: &str) -> Option<String> {
    if folded.len() > MAX_TERM || is_stopword(folded) {
        return None;
    }
    let digits = folded.bytes().filter(u8::is_ascii_digit).count();
    if digits == folded.len() {
        let trimmed = folded.trim_start_matches('0');
        return (!trimmed.is_empty() && trimmed.len() <= 8).then(|| trimmed.to_string());
    }
    if folded.len() < 2 || (digits > 0 && folded.len() > 12) {
        return None;
    }
    if digits > 0 {
        return Some(folded.to_string());
    }
    Some(stem(folded))
}

/// The first two letters of a set of terms. A stem keeps those of its word, so a word that opens differently
/// has none of the terms, and nobody needs to stem it to know.
pub struct Openings([u32; 32]);

impl Openings {
    pub fn of<'a>(terms: impl Iterator<Item = &'a str>) -> Self {
        let mut seen = [0; 32];
        for term in terms {
            if let [a, b, ..] = term.as_bytes() {
                seen[usize::from(a & 31)] |= 1 << (b & 31);
            }
        }
        Self(seen)
    }

    /// Whether the term of a folded word may be in the set. Numbers always may: they lose their leading zeros.
    pub fn may_hold(&self, folded: &str) -> bool {
        match folded.as_bytes() {
            [b'0'..=b'9', ..] => true,
            [a, b, ..] => self.0[usize::from(a & 31)] & (1 << (b & 31)) != 0,
            _ => false,
        }
    }
}

fn vowel(b: u8) -> bool {
    matches!(b, b'a' | b'e' | b'i' | b'o' | b'u')
}

/// Start of the region where verb endings may be removed (Snowball's RV).
fn region_v(w: &[u8]) -> usize {
    if w.len() < 3 {
        return w.len();
    }
    let next = |from: usize, want_vowel: bool| {
        (from..w.len()).find(|&i| vowel(w[i]) == want_vowel).map_or(w.len(), |i| i + 1)
    };
    if !vowel(w[1]) {
        next(2, true)
    } else if vowel(w[0]) {
        next(2, false)
    } else {
        3
    }
}

/// Start of the region after the first vowel followed by a consonant (Snowball's R1 and R2).
fn region_after(w: &[u8], from: usize) -> usize {
    let mut i = from;
    while i < w.len() && !vowel(w[i]) {
        i += 1;
    }
    while i < w.len() && vowel(w[i]) {
        i += 1;
    }
    (i + 1).min(w.len())
}

fn longest<'a>(word: &str, from: usize, suffixes: &[&'a str]) -> Option<&'a str> {
    suffixes
        .iter()
        .filter(|s| word.len() >= from + s.len() && word.ends_with(**s))
        .max_by_key(|s| s.len())
        .copied()
}

const PRONOUNS: &[&str] = &[
    "me", "se", "sela", "selo", "selas", "selos", "la", "le", "lo", "las", "les", "los", "nos",
];

const NOUN_SUFFIXES: &[&str] = &[
    "anza", "anzas", "ico", "ica", "icos", "icas", "ismo", "ismos", "able", "ables", "ible",
    "ibles", "ista", "istas", "oso", "osa", "osos", "osas", "amiento", "amientos", "imiento",
    "imientos", "adora", "ador", "acion", "adoras", "adores", "aciones", "ante", "antes", "ancia",
    "ancias", "idad", "idades", "iva", "ivo", "ivas", "ivos",
    // Not in Snowball: legal adjectives and nouns that name the same act as the noun in -ación.
    "atorio", "atoria", "atorios", "atorias",
];

const Y_VERB_SUFFIXES: &[&str] =
    &["ya", "ye", "yan", "yen", "yeron", "yendo", "yo", "yas", "yes", "yais", "yamos"];

const VERB_SUFFIXES: &[&str] = &[
    "arian", "arias", "aran", "aras", "ariais", "aria", "areis", "ariamos", "aremos", "ara",
    "are", "erian", "erias", "eran", "eras", "eriais", "eria", "ereis", "eriamos", "eremos", "era",
    "ere", "irian", "irias", "iran", "iras", "iriais", "iria", "ireis", "iriamos", "iremos", "ira",
    "ire", "aba", "ada", "ida", "ia", "iera", "ad", "ed", "id", "ase", "iese", "aste", "iste",
    "an", "aban", "ian", "ieran", "asen", "iesen", "aron", "ieron", "ado", "ido", "ando", "iendo",
    "io", "ar", "er", "ir", "as", "abas", "adas", "idas", "ias", "ieras", "ases", "ieses", "is",
    "ais", "abais", "iais", "arais", "ierais", "aseis", "ieseis", "asteis", "isteis", "ados",
    "idos", "amos", "abamos", "iamos", "imos", "aramos", "ieramos", "iesemos", "asemos",
];

const E_VERB_SUFFIXES: &[&str] = &["en", "es", "eis", "emos"];

/// Word families of legal weight whose root vowel changes, or whose noun ends like a participle, so that
/// suffix stripping alone splits them: `(prefix, stem)`.
const FAMILIES: &[(&str, &str)] = &[("despid", "despid"), ("despedi", "despid")];

/// Spanish Snowball stemmer over folded text.
pub fn stem(folded: &str) -> String {
    if let Some((_, family)) = FAMILIES.iter().find(|(prefix, _)| folded.starts_with(prefix)) {
        return (*family).to_string();
    }
    let mut w = folded.to_string();
    let bytes = folded.as_bytes();
    if bytes.len() < 4 {
        return w;
    }
    let rv = region_v(bytes);
    let r1 = region_after(bytes, 0);
    let r2 = region_after(bytes, r1);

    if let Some(p) = longest(&w, rv, PRONOUNS) {
        let base = &w[..w.len() - p.len()];
        let verb = ["ando", "iendo", "yendo", "ar", "er", "ir"];
        if verb.iter().any(|v| base.len() >= rv + v.len() && base.ends_with(v)) {
            w.truncate(base.len());
        }
    }

    if !strip_noun_suffix(&mut w, r1, r2) && !strip_verb_suffix(&mut w, rv) {
        // Neither a noun nor a verb ending: only the final vowel is left to normalise.
    }

    if let Some(s) = longest(&w, rv, &["os", "a", "o", "i", "e"]) {
        w.truncate(w.len() - s.len());
        if s == "e" && w.ends_with("gu") && w.len() > rv {
            w.pop();
        }
    }
    w
}

fn strip_noun_suffix(w: &mut String, r1: usize, r2: usize) -> bool {
    let replaced = [
        ("logia", "log"),
        ("logias", "log"),
        ("ucion", "u"),
        ("uciones", "u"),
        ("encia", "ente"),
        ("encias", "ente"),
    ];
    for (suffix, with) in replaced.iter().rev() {
        if w.len() >= r2 + suffix.len() && w.ends_with(suffix) {
            w.truncate(w.len() - suffix.len());
            w.push_str(with);
            return true;
        }
    }
    if let Some(base) = longest(w, r1, &["amente"]).map(|s| w.len() - s.len()) {
        w.truncate(base);
        if let Some(s) = longest(w, r2, &["iv", "os", "ic", "ad"]) {
            w.truncate(w.len() - s.len());
        }
        return true;
    }
    if let Some(base) = longest(w, r2, &["mente"]).map(|s| w.len() - s.len()) {
        w.truncate(base);
        return true;
    }
    let Some(suffix) = longest(w, r2, NOUN_SUFFIXES) else { return false };
    w.truncate(w.len() - suffix.len());
    if let Some(s) = longest(w, r2, &["ic", "abil", "iv", "at"]) {
        w.truncate(w.len() - s.len());
    }
    true
}

fn strip_verb_suffix(w: &mut String, rv: usize) -> bool {
    if let Some(s) = longest(w, rv, Y_VERB_SUFFIXES) {
        let base = w.len() - s.len();
        if w[..base].ends_with('u') {
            w.truncate(base);
            return true;
        }
    }
    let verb = longest(w, rv, VERB_SUFFIXES);
    let e_verb = longest(w, rv, E_VERB_SUFFIXES);
    match (verb, e_verb) {
        (Some(v), e) if e.is_none_or(|e| v.len() >= e.len()) => {
            w.truncate(w.len() - v.len());
            true
        }
        (_, Some(e)) => {
            w.truncate(w.len() - e.len());
            if w.ends_with("gu") && w.len() > rv {
                w.pop();
            }
            true
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folds_accents_and_case() {
        assert_eq!(fold("Indemnización, por  DESPIDO"), "indemnizacion por despido");
        assert_eq!(fold("An\u{0303}o"), "ano");
    }

    #[test]
    fn a_word_cut_by_the_end_of_a_line_is_one() {
        assert_eq!(fold("crédito suple-\nmentario"), "credito suplementario");
        assert_eq!(fold("LA REPU- \r\n BLICA"), "la republica");
        assert_eq!(fold("Decreto 003-97-\nTR"), "decreto 003 97 tr");
        assert_eq!(fold("el decreto-\nLey"), "el decreto ley");
        assert_eq!(fold("socio-económico"), "socio economico");
        assert_eq!(fold("cortada-"), "cortada");
    }

    #[test]
    fn word_offsets_point_into_the_original_text() {
        let text = "¿Qué dice la Constitución?";
        let last = words(text).pop().unwrap();
        assert_eq!(&text[last.start..last.end], "Constitución");
    }

    #[test]
    fn inflections_share_a_stem() {
        for (a, b) in [
            ("indemnizacion", "indemnizaciones"),
            ("despido", "despidieron"),
            ("despido", "despedida"),
            ("despedir", "despidio"),
            ("trabajador", "trabajadores"),
            ("arrendamiento", "arrendamientos"),
            ("heredero", "herederos"),
            ("contrato", "contratos"),
            ("pension", "pensiones"),
            ("ley", "leyes"),
            ("declaratoria", "declaracion"),
            ("derogatorias", "derogacion"),
            ("indemnizatorio", "indemnizacion"),
        ] {
            assert_eq!(stem(a), stem(b), "{a} / {b}");
        }
    }

    #[test]
    fn only_a_missing_letter_is_a_slip() {
        for (typed, word) in [("konsitusion", "konstitusion"), ("sosidades", "sosiedades"), ("tributari", "tributario")] {
            assert!(lacks_a_letter(typed, word) && !lacks_a_letter(word, typed), "{typed} / {word}");
        }
        for (typed, word) in [("maternidad", "paternidad"), ("filiasion", "afiliasion"), ("pena", "penal"), ("", "a")] {
            assert!(!lacks_a_letter(typed, word), "{typed} / {word}");
        }
    }

    #[test]
    fn a_word_opens_like_its_term() {
        let roots = ["", "a", "ab", "abr", "arr", "co", "cont", "de", "despid", "ex", "ig", "ley", "oi", "segu", "un"];
        let endings = [PRONOUNS, NOUN_SUFFIXES, Y_VERB_SUFFIXES, VERB_SUFFIXES, E_VERB_SUFFIXES].concat();
        let more = ["logia", "uciones", "encias", "amente", "ivamente", "mente", "abilidad", "guemos", "osos", "e"];
        for root in roots {
            for middle in ["", "ar", "iend", "u"] {
                for ending in endings.iter().chain(&more) {
                    let word = format!("{root}{middle}{ending}");
                    if let Some(term) = term(&word) {
                        assert!(Openings::of([term.as_str()].into_iter()).may_hold(&word), "{word} / {term}");
                    }
                }
            }
        }
        let open = Openings::of(["contrat", "7"].into_iter());
        assert!(open.may_hold("007") && open.may_hold("contratos") && !open.may_hold("arrendatario"));
    }

    #[test]
    fn spellings_that_sound_the_same_share_a_key() {
        for (a, b) in [
            ("procesal", "prosesal"),
            ("civil", "sibil"),
            ("herencia", "erensia"),
            ("ejecucion", "egecusion"),
            ("arbitraje", "arvitrage"),
            ("quiebra", "kiebra"),
        ] {
            assert_eq!(sound(a), sound(b), "{a} / {b}");
        }
        assert_ne!(sound("penal"), sound("civil"));
        assert_ne!(sound("tributario"), sound("tributaria"));
    }

    #[test]
    fn numbers_lose_leading_zeros() {
        assert_eq!(term("003").as_deref(), Some("3"));
        assert_eq!(term("000"), None);
    }

    #[test]
    fn stopwords_carry_no_term() {
        assert_eq!(term("para"), None);
        assert_eq!(term("alimentos").as_deref(), Some("aliment"));
    }
}
