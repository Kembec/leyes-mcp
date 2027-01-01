//! What acts on a norm and what it acts on, each with the literal text that says so.

use crate::answer::{Link, NotServed, Trace, TraceAnswer};
use crate::container::DataError;
use crate::engine::{cite_of, cites, describe, Engine};
use crate::model::{Edge, Label, Relation};

const MOST_LINKS: usize = 25;

impl Engine {
    /// `relation: None` gives every relation, the ones that change the text first.
    pub fn trace(&self, citation: &str, relation: Option<Relation>) -> Result<TraceAnswer, DataError> {
        let mut answer = TraceAnswer { trace: None, unserved: Vec::new(), cut: self.meta.cut.clone() };
        let Some(cite) = cites(citation).into_iter().next() else {
            answer.unserved.push(NotServed::NotUnderstood { citation: citation.trim().to_string() });
            return Ok(answer);
        };
        let number = match self.resolve(&cite, citation)? {
            Ok((number, _)) => number,
            // The relations of a norm whose text is not held are still known. Its notes go with the norm.
            Err(NotServed::TextNotHeld { citation, norm, .. }) => {
                let number = self.tables.norm_number(&norm.id);
                answer.unserved.push(NotServed::TextNotHeld { citation, norm, notes: Vec::new() });
                match number {
                    Some(number) => number,
                    None => return Ok(answer),
                }
            }
            Err(reason) => {
                answer.unserved.push(reason);
                return Ok(answer);
            }
        };
        let label = cite.articles.first().copied();
        let mut edges: Vec<(bool, Edge)> = Vec::new();
        // What names the whole norm also reaches the article.
        let received = self.tables.edges_to(number)?;
        edges.extend(
            received
                .into_iter()
                .filter(|e| label.is_none_or(|l| e.to_label == l || (e.to_label == Label::NONE && changes(e.relation))))
                .map(|e| (true, e)),
        );
        for edge in self.tables.edges_from(number)? {
            if label.is_none_or(|l| self.tables.unit(edge.unit).is_ok_and(|u| u.label == l)) {
                edges.push((false, edge));
            }
        }
        edges.retain(|(_, e)| relation.is_none_or(|r| e.relation == r) && e.from != e.to);
        let total = edges.len();
        edges.sort_by_cached_key(|(received, e)| {
            let day = self.tables.row(if *received { e.from } else { e.to }).map_or(i64::MIN, |r| r.published.into());
            (order(e.relation), !received, -day, e.from, e.to, e.to_label)
        });
        let mut links = Vec::new();
        for (received, edge) in edges.into_iter().take(MOST_LINKS) {
            let unit = self.tables.unit(edge.unit)?;
            links.push(Link {
                relation: edge.relation.slug(),
                direction: if received { "received" } else { "made" },
                other: self.brief(if received { edge.from } else { edge.to })?,
                article: (edge.to_label != Label::NONE).then(|| edge.to_label.cite()),
                stated_in: cite_of(&self.tables.norm(unit.norm)?, unit.label),
                evidence: self.tables.text(edge.evidence_at, edge.evidence_len.into())?,
            });
        }
        let norm = self.tables.norm(number)?;
        answer.trace = Some(Trace {
            norm: describe(&norm, 0, norm.status),
            article: label.map(|l| l.cite()),
            links,
            total,
        });
        Ok(answer)
    }
}

fn changes(relation: Relation) -> bool {
    matches!(relation, Relation::Modifies | Relation::Repeals | Relation::Incorporates)
}

fn order(relation: Relation) -> u8 {
    match relation {
        Relation::Repeals => 0,
        Relation::Modifies => 1,
        Relation::Incorporates => 2,
        Relation::Regulates => 3,
        Relation::Cites => 4,
    }
}
