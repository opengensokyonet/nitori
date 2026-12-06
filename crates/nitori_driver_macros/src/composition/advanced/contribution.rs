//! Match a short contribution branch to the declaration for its part and family.

use syn::{Error, Result, Type};

use super::{Model, resolve::list_type};
use crate::composition::{
    declarations::{display_spelling, spelling},
    needs::{items, part_spelling, type_word},
};

#[derive(Default)]
pub(super) struct Match {
    pub registered: Option<Type>,
    pub families: Vec<String>,
}

pub(super) fn find(
    model: &Model<'_>,
    family: &Type,
    composition: &Type,
    part: &Type,
) -> Result<Match> {
    if spelling(&model.composition.target) != spelling(composition) {
        return Err(Error::new_spanned(
            composition,
            "PartNeeds must name this composition",
        ));
    }
    let part_name = part_spelling(model, part)?;
    let owner = model
        .composition
        .parts
        .iter()
        .position(|ty| spelling(ty) == part_name)
        .expect("a registered part has a shares entry");
    let family = spelling(family);
    let mut found = Match::default();
    if let Some(declarations) = &model.parts[owner].contributions {
        visit(declarations, true, &part_name, &family, &mut found)?;
    }
    if let Some(declarations) = &model.composition.contributions {
        visit(declarations, false, &part_name, &family, &mut found)?;
    }
    found.registered = found
        .registered
        .filter(|registered| !matches!(registered, Type::Tuple(tuple) if tuple.elems.is_empty()));
    Ok(found)
}

fn visit(ty: &Type, in_part: bool, part: &str, family: &str, found: &mut Match) -> Result<()> {
    if list_type(ty) {
        for item in items(ty)? {
            visit(&item, in_part, part, family, found)?;
        }
        return Ok(());
    }
    let (word, args) = type_word(ty)?;
    let (candidate, source) = match (in_part, word.as_str(), args.as_slice()) {
        (_, "List0", []) => return Ok(()),
        (true, "Contribution", [family, source]) => (family, source),
        (false, "PartContribution", [owner, family, source]) => {
            if spelling(owner) != part {
                return Ok(());
            }
            (family, source)
        }
        _ => {
            return Err(Error::new_spanned(
                ty,
                "PartNeeds requires a visible list of contribution declarations",
            ));
        }
    };
    let candidate = spelling(candidate);
    if candidate == family {
        if found.registered.is_some() {
            return Err(Error::new_spanned(
                ty,
                format!("more than one contribution for part `{part}` and family `{family}`"),
            ));
        }
        found.registered = Some((*source).clone());
    }
    found.families.push(display_spelling(&candidate));
    Ok(())
}
