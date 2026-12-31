use super::*;
use crate::model::Rank;

/// `norm|norm art,art n=numeral i=inciso l=literal reg`, one per citation, joined by ` ; `.
fn show(cites: &[Cite]) -> String {
    let one = |c: &Cite| {
        let norms: Vec<_> = c
            .norms
            .iter()
            .map(|(r, n)| format!("{}:{n}", r.slug()))
            .collect();
        let articles: Vec<_> = c
            .articles
            .iter()
            .map(|l| match l.kind() {
                crate::model::LabelKind::Provision => format!("d{}.{}", l.group(), l.number()),
                _ => l.short(),
            })
            .collect();
        let mut out = vec![norms.join("|"), articles.join(",")];
        for (key, value) in [("n", &c.numeral), ("i", &c.inciso), ("l", &c.literal)] {
            out.extend(value.as_ref().map(|v| format!("{key}={v}")));
        }
        out.extend(c.regulation.then(|| "reg".to_string()));
        out.retain(|p| !p.is_empty());
        out.join(" ")
    };
    cites.iter().map(one).collect::<Vec<_>>().join(" ; ")
}

fn check(parser: fn(&str) -> Vec<Cite>, cases: &[(&str, &str)]) {
    let wrong: Vec<_> = cases
        .iter()
        .map(|(text, want)| (text, want, show(&parser(text))))
        .filter(|(_, want, got)| *want != got)
        .map(|(text, want, got)| format!("{text}\n    want {want}\n    got  {got}"))
        .collect();
    assert!(
        wrong.is_empty(),
        "{} wrong\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

#[test]
fn citations_as_people_type_them() {
    check(
        parse,
        &[
            ("art 1351 cc", "dleg:295 1351"),
            ("CC 1351", "dleg:295 1351"),
            ("1351 cc", "dleg:295 1351"),
            ("art. 1351 del Código Civil", "dleg:295 1351"),
            ("codigo civil articulo 1351", "dleg:295 1351"),
            ("código civil 1984", "dleg:295 1984"),
            ("art. 1.351 del CC", "dleg:295 1351"),
            ("art1351 cc", "dleg:295 1351"),
            ("ley 29733 articulo 14", "ley:29733 14"),
            ("codigo prosesal sivil art 50", "rm:010-93-jus|dleg:768 50"),
            ("const. art 139", "const:1993 139"),
            ("art. 77 C.T.", "ds:133-2013-ef 77"),
            ("C.C. art. 1969", "dleg:295 1969"),
            ("articulo 5 inciso a. del cod. civil", "dleg:295 5 i=a"),
            ("cod trib art 27", "ds:133-2013-ef 27"),
            ("ley gral de sociedades art 9", "ley:26887 9"),
            ("contitucion politica art 2", "const:1993 2"),
            ("ley de licencia por maternidad", ""),
            ("ley de barcos", ""),
            ("art. 21 R.L.I.R.", "21-R"),
            ("art. 5 C.P.Const.", "5-C"),
            ("art. 5 C.P. Const.", "5"),
            ("art. 5 CP Constitucional", "5"),
            ("art. 5 CP, constitucion art 2", "dleg:635 5 ; const:1993 2"),
            ("ley general de socidades art 9", "ley:26887 9"),
            ("ley general de salud art 9", "ley:26842 9"),
            ("igv art. 18", "ds:055-99-ef 18"),
            ("me cobran igv en la boleta", ""),
            ("Ley 29733, art. 14", "ley:29733 14"),
            ("Ley N° 29733", "ley:29733"),
            ("Ley Nº 29733", "ley:29733"),
            ("ley nro. 29733", "ley:29733"),
            ("ley numero 29733", "ley:29733"),
            ("Ley 27,444", "ley:27444"),
            ("ley 27.444 art. 10", "ley:27444 10"),
            ("ley orgánica 27972 art 40", "ley:27972 40"),
            ("d. leg. 1057", "dleg:1057"),
            ("D.Leg. N° 728", "dleg:728"),
            ("dleg 1057 art 3", "dleg:1057 3"),
            ("decreto legislativo 295 artículo 5", "dleg:295 5"),
            ("decreto ley 19990", "dley:19990"),
            ("D.L. 1057", "dleg:1057|dley:1057"),
            ("DL 728", "dleg:728|dley:728"),
            ("DL 19990 art 47", "dley:19990|dleg:19990 47"),
            ("DL 25593", "dley:25593|dleg:25593"),
            ("DS 003-97-TR art 34", "ds:003-97-tr|ds:003-1997-tr 34"),
            ("ds 3-97-tr", "ds:003-97-tr|ds:003-1997-tr|ds:3-97-tr"),
            ("D.S. N° 003-1997-TR", "ds:003-1997-tr|ds:003-97-tr"),
            ("DS 003 97 TR", "ds:003-97-tr|ds:003-1997-tr"),
            ("decreto supremo 016-2024-JUS", "ds:016-2024-jus"),
            ("DU 010-2025", "du:010-2025"),
            ("RM 050-2013-TR", "rm:050-2013-tr"),
            ("TUO de la LPCL", "ds:003-97-tr|dleg:728"),
            (
                "texto unico ordenado de la ley de productividad y competitividad laboral art 29",
                "ds:003-97-tr|dleg:728 29",
            ),
            (
                "TUO de la Ley N° 27444",
                "ds:006-2026-jus|ley:27444",
            ),
            ("LPAG art 207", "ds:006-2026-jus|ley:27444 207"),
            ("constitucion 2 inciso 24", "const:1993 2 i=24"),
            (
                "inciso 24 del artículo 2 de la Constitución",
                "const:1993 2 i=24",
            ),
            ("constitución 1993", "const:1993"),
            ("108-B del código penal", "dleg:635 108-B"),
            ("108b cp", "dleg:635 108-B"),
            ("codigo penal 108 b", "dleg:635 108-B"),
            ("articulo 108° - B codigo penal", "dleg:635 108-B"),
            ("artículos 4, 5 y 7 de la ley 29783", "ley:29783 4,5,7"),
            ("artículos 4 al 7 del código civil", "dleg:295 4,5,6,7"),
            ("título preliminar art. V código civil", "dleg:295 V"),
            (
                "art. IV del título preliminar de la LPAG",
                "ds:006-2026-jus|ley:27444 IV",
            ),
            ("codigo civil titulo preliminar V", "dleg:295 V"),
            (
                "literal e) del artículo 29 de la LPCL",
                "ds:003-97-tr|dleg:728 29 l=e",
            ),
            ("art 40.1 de la ley 27444", "ley:27444 40 n=40.1"),
            ("reglamento de la ley 29733 art 5", "ley:29733 5 reg"),
            (
                "reglamento de la ley de proteccion de datos personales",
                "ds:016-2024-jus",
            ),
            (
                "qué dice el art 5 del cp y el 1351 del cc",
                "dleg:635 5 ; dleg:295 1351",
            ),
            ("Única Disposición Complementaria Derogatoria", "d5.0"),
            (
                "primera disposicion complementaria final de la ley 29783",
                "ley:29783 d2.1",
            ),
            ("artículo primero de la ley 28970", "ley:28970 1"),
            ("codigo del consumidor 97", "ley:29571 97"),
            ("CPC", "rm:010-93-jus|dleg:768"),
        ],
    );
}

#[test]
fn questions_without_a_citation() {
    for text in [
        "el 14 de julio",
        "2 años",
        "tengo 3 hijos y 2 años sin trabajo",
        "la ley dice 5 años",
        "por ley 30 días de vacaciones",
        "constitución de una empresa",
        "una moto de 110 cc",
        "me deben 1351 soles",
        "soy de la ley antigua",
        "el decreto 5",
        "vivo hace 15 años en un terreno",
        "la sunat me cobra algo del 2015",
        "me mandaron los papeles al cp de mi barrio",
        "mis derechos en el 2023",
    ] {
        assert_eq!(show(&parse(text)), "", "{text}");
    }
}

#[test]
fn numbers_next_to_a_norm_that_are_not_articles() {
    check(
        parse,
        &[
            ("código penal 1991", "dleg:635"),
            ("ley 29733 14 de julio", "ley:29733"),
            ("código civil 30 días", "dleg:295"),
            ("ley 29783, 5 trabajadores; 2 años", "ley:29783"),
        ],
    );
}

#[test]
fn citations_inside_legal_text() {
    check(
        parse_strict,
        &[
            ("Modifícase el artículo 34 del Decreto Supremo N° 003-97-TR, en los términos", "ds:003-97-tr|ds:003-1997-tr 34"),
            ("de conformidad con la Ley Nº 27444, Ley del Procedimiento Administrativo General", "ley:27444"),
            ("artículos 4, 5 y 7 de la Ley N° 29783", "ley:29783 4,5,7"),
            ("Derógase la Ley N° 1234, el artículo 5 de la Ley N° 29571 y", "ley:1234 ; ley:29571 5"),
            ("El artículo 5 de la presente norma", "5"),
            ("el Código Civil, Decreto Legislativo N° 295", "dleg:295"),
            ("Texto Único Ordenado de la Ley N° 27444, aprobado por Decreto Supremo N° 004-2019-JUS, artículo 10",
             "ds:004-2019-jus|ds:006-2026-jus|ley:27444 10"),
            ("numeral 2.1 del artículo 2 del Decreto de Urgencia N° 010-2025", "du:010-2025 2 n=2.1"),
            ("artículo 108-B del Código Penal", "dleg:635 108-B"),
            ("Única Disposición Complementaria Transitoria de la Ley 30057", "ley:30057 d3.0"),
            ("El plazo es de 10 días. Código Civil 30 personas", "dleg:295"),
            ("dentro de los 1351 casos y 5 cc", ""),
            ("el 14 de julio de 1997, 2 años", ""),
            ("Resolución Ministerial N° 050-2013-TR", "rm:050-2013-tr"),
            ("la constitución de garantías", ""),
            ("las disposiciones relativas a la constitución, organización y registro", ""),
            ("conforme a la Constitución, organización y registro", "const:1993"),
        ],
    );
}

#[test]
fn an_organic_law_is_cited_as_the_law_it_is() {
    let cites = parse("ley 27972 art. 40");
    assert_eq!(cites[0].norms, [(Rank::Ley, "27972".into())]);
}

#[test]
fn ranges_cover_the_citation_exactly() {
    let text = "¿Qué señala el artículo 14° de la Ley Nº 29733, señor?";
    let cites = parse(text);
    assert_eq!(
        &text[cites[0].start..cites[0].end],
        "artículo 14° de la Ley Nº 29733"
    );
    assert_eq!(parse(""), []);
    for noise in [
        "art",
        "ley n°",
        "tuo de la",
        "reglamento de la",
        "disposición",
        "art. 99999 cc",
        "ds 003-",
        "ñ°",
        "titulo preliminar",
    ] {
        parse(noise);
        parse_strict(noise);
    }
}

#[test]
fn long_chains_and_lists_have_an_end() {
    let start = std::time::Instant::now();
    parse(&"1.".repeat(2000));
    parse(&"num 1 ".repeat(700));
    let list = (0..200).map(|n| format!("a {} ", 61 * (n + 2))).collect::<String>();
    let cites = parse(&format!("arts. 61 {list} del Código Civil"));
    assert!(cites.iter().all(|c| c.articles.len() <= 100));
    assert!(start.elapsed().as_secs() < 2, "{:?}", start.elapsed());
}
