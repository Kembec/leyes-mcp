//! Fragments of real norms, one per way the segmentation can go wrong.

use leyes_engine::model::{Label, Status, UnitKind};
use leyes_segment::{html_to_text, pages_to_text, segment, Segment};

fn units(text: &str, kind: UnitKind) -> Vec<Segment> {
    segment(text).into_iter().filter(|s| s.kind == kind).collect()
}

/// Trap 1: the quoted article belongs to the norm being amended.
#[test]
fn quoted_article_stays_inside_the_one_that_amends() {
    let text = "LEY Nº 32188\nArtículo 1. Modificación del Código Civil\nSe modifican los artículos 3 y 4 del Código Civil, en los siguientes términos:\n“Artículo 3.- Capacidad jurídica\nToda persona tiene capacidad jurídica.\nArtículo 4.- El varón y la mujer tienen igual capacidad.”\nArtículo 2. Vigencia\nLa ley entra en vigor mañana.\n";
    let articles = units(text, UnitKind::Article);
    assert_eq!(articles.iter().map(|s| s.label.number()).collect::<Vec<_>>(), [1, 2]);
    assert!(articles[0].amends && !articles[1].amends);
    assert!(text[articles[0].range.clone()].ends_with("igual capacidad.”"));
    assert_eq!(&text[articles[0].heading.clone().unwrap()], "Modificación del Código Civil");
}

/// Trap 2: the decree that approves has its own article 1.
#[test]
fn approving_decree_and_body_are_told_apart() {
    let text = "DECRETA:\nArtículo 1. Objeto\nApruébase el TUO.\nArtículo 2. Refrendo\nEl decreto es refrendado.\nTEXTO ÚNICO ORDENADO DE LA LEY Nº 27444\nTÍTULO PRELIMINAR\nArtículo I. Ámbito\nLa ley se aplica.\nTÍTULO I\nDel régimen jurídico\nArtículo 1.- Concepto\nSon actos.\nArtículo 2.- Modalidades\nCuando una ley.\nArtículo 3.- Requisitos\nSon requisitos.\n";
    assert_eq!(units(text, UnitKind::ApprovingArticle).len(), 2);
    let body = units(text, UnitKind::Article);
    assert_eq!(body[0].label, Label::roman(1));
    assert_eq!(body.len(), 4);
    assert_eq!(body[1].context, "TÍTULO I: Del régimen jurídico");
    assert!(text[body[0].range.clone()].ends_with("se aplica."));
}

/// Trap 3: SPIJ prints the original, the note, and the text in force.
#[test]
fn only_the_last_version_is_current() {
    let text = "Artículo 5.- Texto original.\n(*) Artículo modificado por el Artículo 1 de la Ley N° 28607, cuyo texto es el siguiente:\n“Artículo 5.- Texto nuevo.”\nArtículo 6.- Otro.\n(*) Artículo derogado por la Ley N° 30000, publicada el 1 de enero de 2013.\nArtículo 7.- Sin nota.\n";
    let articles = units(text, UnitKind::Article);
    assert_eq!(articles.len(), 4);
    let basis = |s: &Segment| &text[s.status_basis.clone().unwrap()];
    assert!(articles[0].superseded && basis(&articles[0]).ends_with("siguiente:"));
    assert_eq!((articles[1].superseded, articles[1].status), (false, Status::InForce));
    assert!(text[articles[1].range.clone()].contains("Texto nuevo"));
    assert_eq!(articles[2].status, Status::Repealed);
    assert!(basis(&articles[2]).starts_with("(*) Artículo derogado"));
    assert_eq!((articles[3].status, articles[3].status_basis.clone()), (Status::Unknown, None));
}

/// El Peruano prints only the current wording, in quotes, with the note after it.
#[test]
fn updated_text_in_quotes_is_an_article() {
    let text = "Artículo 6.- La política.\n“Artículo 7-A.- El Estado reconoce el derecho.” (*) Artículo incorporado por el artículo\núnico de la Ley N° 30588, publicada el 22 de junio de\n2017.\nArtículo 8.- El Estado combate.\n(*) Artículos 9 al 11.- Derogados por la séptima\ndisposición complementaria.\nArtículo 12.- Fin.\n";
    let articles = units(text, UnitKind::Article);
    assert_eq!(articles.iter().map(|s| s.label.number()).collect::<Vec<_>>(), [6, 7, 8, 9, 10, 11, 12]);
    assert_eq!(articles[1].status, Status::InForce);
    assert_eq!(articles[4].status, Status::Repealed);
}

/// Trap 4: a page with two norms.
#[test]
fn the_second_norm_on_the_page_is_cut() {
    let text = "RESOLUCIÓN MINISTERIAL Nº 010-2020-MINAM\nCONSIDERANDO:\nSE RESUELVE:\nArtículo 1.- Aprobar la guía.\nArtículo 2.- Publicar.\nRegístrese, comuníquese y publíquese.\nRESOLUCIÓN MINISTERIAL Nº 011-2020-MINAM\nCONSIDERANDO:\nSE RESUELVE:\nArtículo 1.- Designar a otro.\n";
    let all = segment(text);
    assert_eq!(units(text, UnitKind::Article).len(), 2);
    assert!(all.iter().all(|s| !text[s.range.clone()].contains("011-2020")));
}

#[test]
fn provisions_take_the_group_they_are_under() {
    let text = "Artículo 1. Objeto\nEs este.\nDISPOSICIONES COMPLEMENTARIAS FINALES\nPRIMERA.- Referencias\nUna.\nSEGUNDA.- Plazo\nDos.\nDISPOSICIÓN COMPLEMENTARIA DEROGATORIA\nÚNICA. Derogación\nTres.\n";
    let labels: Vec<_> = units(text, UnitKind::Provision).iter().map(|s| s.label.cite()).collect();
    assert_eq!(labels, [
        "Primera Disposición Complementaria Final",
        "Segunda Disposición Complementaria Final",
        "Única Disposición Complementaria Derogatoria",
    ]);
}

#[test]
fn html_and_pages_become_plain_text() {
    let html = "<head><title>x</title></head><p>Art&iacute;culo&nbsp;1.- <b>Uno</b></p><table><tr><td>a</td><td>b</td></tr></table>";
    assert_eq!(html_to_text(html), "Artículo 1.- Uno\na | b");
    assert_eq!(pages_to_text("2 NORMAS LEGALES ACTUALIZADAS\nArtículo 1.- Uno\n\u{c}"), "Artículo 1.- Uno\n");
}
