//! What counts as a right answer, by class of question.

use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub norm: String,
    /// `None`: the norm as a whole is the answer.
    pub article: Option<String>,
}

pub fn targets(case: &Value, field: &str) -> Vec<Target> {
    let items = case[field].as_array().map(Vec::as_slice).unwrap_or_default();
    items
        .iter()
        .filter_map(|t| {
            let article = t["article"].as_str().map(str::to_string);
            Some(Target { norm: t["norm_id"].as_str()?.to_string(), article })
        })
        .collect()
}

/// "Código Civil, art. 1351" to "1351"; roman numerals and suffixes stay as printed.
fn article_of(citation: &str) -> Option<&str> {
    let (_, tail) = citation.rsplit_once("art. ")?;
    tail.split([' ', ',', ';']).next()
}

/// An id may carry the date that tells two norms with the same number apart.
fn same_norm(id: &str, wanted: &str) -> bool {
    id == wanted || id.strip_prefix(wanted).is_some_and(|rest| rest.starts_with(':'))
}

fn is(target: &Target, id: &str, citation: &str) -> bool {
    let article = target.article.as_deref();
    same_norm(id, &target.norm)
        && article.is_none_or(|a| article_of(citation).is_some_and(|found| found.eq_ignore_ascii_case(a)))
}

/// Position, from 1, of the first search result that is any of `targets`.
pub fn position(answer: &Value, targets: &[Target]) -> Option<usize> {
    let results = answer["results"].as_array()?;
    let hit = |r: &Value| {
        let (id, citation) = (r["norm"]["id"].as_str(), r["citation"].as_str());
        targets.iter().any(|t| is(t, id.unwrap_or_default(), citation.unwrap_or_default()))
    };
    results.iter().position(hit).map(|at| at + 1)
}

/// Whether `read_law` gave back a text that is one of `targets`, or named one among the candidates it offers.
pub fn read_right(answer: &Value, targets: &[Target]) -> bool {
    let readings = answer["readings"].as_array().map(Vec::as_slice).unwrap_or_default();
    let given = readings.iter().any(|r| {
        let id = r["norm"]["id"].as_str().unwrap_or_default();
        let passages = r["passages"].as_array().map(Vec::as_slice).unwrap_or_default();
        passages.iter().any(|p| targets.iter().any(|t| is(t, id, p["citation"].as_str().unwrap_or_default())))
    });
    let unserved = answer["unserved"].as_array().map(Vec::as_slice).unwrap_or_default();
    given
        || unserved.iter().filter(|u| u["reason"] == "ambiguous").any(|u| {
            let candidates = u["candidates"].as_array().map(Vec::as_slice).unwrap_or_default();
            candidates.iter().any(|c| targets.iter().any(|t| same_norm(c["id"].as_str().unwrap_or_default(), &t.norm)))
        })
}

/// A citation of something that does not exist is right only when no text comes back and the answer says why.
pub fn refused(answer: &Value) -> bool {
    let empty = |field: &str| answer[field].as_array().is_none_or(Vec::is_empty);
    empty("readings") && !empty("unserved")
}

/// Whether some result is one of the replaced norms and is shown as repealed.
pub fn shown_repealed(answer: &Value, replaced: &[Target]) -> bool {
    let results = answer["results"].as_array().map(Vec::as_slice).unwrap_or_default();
    results.iter().any(|r| {
        let id = r["norm"]["id"].as_str().unwrap_or_default();
        r["norm"]["status"] == "repealed" && replaced.iter().any(|t| same_norm(id, &t.norm))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn target(norm: &str, article: Option<&str>) -> Target {
        Target { norm: norm.into(), article: article.map(Into::into) }
    }

    #[test]
    fn the_article_has_to_match_and_not_only_the_norm() {
        let answer = json!({"results": [
            {"citation": "Código Civil, art. 135", "norm": {"id": "pe:dleg:295"}},
            {"citation": "Código Civil, art. 1351", "norm": {"id": "pe:dleg:295"}},
        ]});
        assert_eq!(position(&answer, &[target("pe:dleg:295", Some("1351"))]), Some(2));
        assert_eq!(position(&answer, &[target("pe:dleg:295", None)]), Some(1));
        assert_eq!(position(&answer, &[target("pe:dleg:29", None)]), None);
    }

    #[test]
    fn a_neighbour_article_is_not_a_refusal() {
        assert!(refused(&json!({"readings": [], "unserved": [{"reason": "not_held"}]})));
        assert!(!refused(&json!({"readings": [{}], "unserved": [{"reason": "no_such_article"}]})));
        assert!(!refused(&json!({"readings": [], "unserved": []})));
    }
}
