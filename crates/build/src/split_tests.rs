use super::*;
use leyes_engine::model::Rank;

fn norm(rank: Rank, number: &str) -> NormRef {
    (rank, number.into())
}

fn shared<'a>(text: &'a str, norms: &[NormRef], ordered: bool) -> Vec<(Option<usize>, &'a str)> {
    split(text, norms, ordered).into_iter().map(|p| (p.norm, &text[p.range])).collect()
}

const DATA_LAW: &str = "LEY DE PROTECCIÓN DE\nDATOS PERSONALES\nLEY Nº 29733\n\
Artículo 1. Objeto de la Ley\nLa presente Ley tiene el objeto de garantizar el derecho.\n\
Artículo 2. Definiciones\nEl reglamento aprobado por Decreto Supremo N° 016-2024-JUS las desarrolla.\n\
Artículo 3. Ámbito de aplicación\nLa presente Ley es de aplicación a los datos.\n";

const DATA_DECREE: &str = "REGLAMENTO DE LA LEY Nº 29733\nLEY DE PROTECCIÓN DE\nDATOS PERSONALES\n\
DECRETO SUPREMO\nN° 016-2024-JUS\nDECRETA:\nArtículo 1. Aprobación\nApruébase el Reglamento.\n\
Artículo 2. Publicación\nPublíquese.\nREGLAMENTO DE LA LEY Nº 29733\nLEY DE PROTECCIÓN DE\n\
DATOS PERSONALES\nArtículo 1. El consentimiento\nEl titular.\nArtículo 2. Características\nLibre.\n";

#[test]
fn the_regulation_and_the_decree_that_approves_it_leave_the_law() {
    let norms = [norm(Rank::Ley, "29733"), norm(Rank::Ds, "016-2024-jus")];
    let text = format!("{DATA_LAW}{DATA_DECREE}");
    assert_eq!(shared(&text, &norms, false), [(Some(0), DATA_LAW), (Some(1), DATA_DECREE)]);
}

#[test]
fn numbers_that_start_again_without_a_title_belong_to_nobody() {
    let norms = [norm(Rank::Ley, "29733"), norm(Rank::Ds, "016-2024-jus")];
    let text =
        format!("{DATA_LAW}CONSIDERANDO:\nDECRETA:\nArtículo 1.- Objeto\nUno.\nArtículo 2.- Fin\nDos.\n");
    let parts = shared(&text, &norms, false);
    assert_eq!(parts.iter().map(|p| p.0).collect::<Vec<_>>(), [Some(0), None]);
    assert!(!parts[0].1.contains("Artículo 1.- Objeto"));
}

#[test]
fn a_decree_the_catalogue_does_not_list_is_not_given_to_the_one_it_lists() {
    let norms = [norm(Rank::Ley, "19990"), norm(Rank::Ds, "011-74-tr")];
    let text = format!(
        "{DATA_LAW}REGLAMENTO UNIFICADO\nDECRETO SUPREMO\nNº 354-2020-EF\nDECRETA:\nArtículo 1.- Aprobación\nUno.\n"
    );
    assert_eq!(shared(&text, &norms, false)[1].0, None);
}

#[test]
fn an_ordered_text_stays_with_its_decree() {
    let norms = [norm(Rank::Ds, "004-2019-jus"), norm(Rank::Ley, "27444")];
    let text = "TEXTO ÚNICO ORDENADO DE LA LEY Nº 27444\nDECRETO SUPREMO\nN° 004-2019-JUS\nDECRETA:\n\
Artículo 1.- Aprobación\nApruébase.\nArtículo 2.- Derogación\nDeróguese.\n\
TEXTO ÚNICO ORDENADO DE LA LEY Nº 27444\nArtículo I. Objeto\nUno.\nArtículo 1. Concepto\nDos.\n";
    assert_eq!(shared(text, &norms, true), [(Some(0), text)]);
}

#[test]
fn a_regulation_without_number_in_its_title_needs_a_single_decree_left() {
    let norms = [norm(Rank::Ley, "27735"), norm(Rank::Ds, "005-2002-tr")];
    let regulation = "NORMAS REGLAMENTARIAS DE LA LEY QUE\nREGULA LAS GRATIFICACIONES\nDECRETA:\n\
Artículo 1.- Ámbito de aplicación\nUno.\nArtículo 2.- Configuración\nDos.\n";
    let text = format!("{DATA_LAW}{regulation}");
    assert_eq!(shared(&text, &norms, false)[1], (Some(1), regulation));
    let two = [norms[0].clone(), norms[1].clone(), norm(Rank::Ds, "017-2002-tr")];
    assert_eq!(shared(&text, &two, false)[1].0, None);
}
