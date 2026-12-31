//! How much a unit weighs for reasons other than its words: hierarchy, whether it is in force, and how good its
//! text is. Everything here lowers or raises a result; nothing removes it.

use crate::layout::NormRow;
use crate::model::{Rank, Status, Unit, UnitKind};

/// Status of a unit: a repealed norm has no article in force, whatever the article says of itself.
pub fn status_of(norm: Status, unit: Status) -> Status {
    match (norm, unit) {
        (Status::Repealed, _) | (_, Status::Repealed) => Status::Repealed,
        (Status::InForce, _) | (_, Status::InForce) => Status::InForce,
        _ => Status::Unknown,
    }
}

/// Factor for the relevance of a unit. `named`: how many times other norms name its norm. `region_asked`: the
/// person limited the search to a jurisdiction.
pub fn factor(row: &NormRow, unit: &Unit, named: u32, region_asked: bool) -> f32 {
    let hierarchy = match row.rank {
        Rank::Const => 1.10,
        // A municipal ordinance has the level of a law but only inside its territory.
        Rank::OrdReg | Rank::OrdMun => 0.85,
        rank => match rank.level() {
            2 => 1.08,
            3 => 1.05,
            4 | 5 => 0.95,
            6 => 0.90,
            _ => 0.85,
        },
    };
    let force = match status_of(row.status, unit.status) {
        Status::InForce => 1.05,
        Status::Unknown => 1.0,
        Status::Repealed => 0.55,
    };
    let text = match row.consolidated {
        Some(true) => 1.20,
        None => 1.0,
        Some(false) => 0.96,
    };
    let kind = match unit.kind {
        UnitKind::Article => 1.0,
        UnitKind::Provision => 0.92,
        UnitKind::Annex => 0.85,
        UnitKind::Preamble => 0.75,
        UnitKind::ApprovingArticle => 0.60,
    };
    // Text that amends another norm is a copy of what the amended norm should already say.
    let amends = if unit.flags & Unit::AMENDS != 0 { 0.75 } else { 1.0 };
    // An alternate source repeats what the preferred one holds.
    let alternate = if unit.source > 0 { 0.8 } else { 1.0 };
    let place = if row.jurisdiction != 0 && !region_asked { 0.8 } else { 1.0 };
    let yearly = if unit.flags & Unit::YEARLY != 0 { 0.75 } else { 1.0 };
    // The norms that others lean on are the ones people ask about: up to a third more, at 1000 mentions.
    let leaned_on = 1.0 + 0.1 * (1.0 + named as f32).log10().min(3.0);
    hierarchy * force * text * kind * amends * alternate * place * yearly * leaned_on
}
