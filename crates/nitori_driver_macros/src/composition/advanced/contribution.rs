//! Match a short contribution branch to the declaration for its part and family.

use syn::{Error, Result, Type};

use super::{Model, resolve::list_type};
use crate::composition::{
    declarations::spelling,
    needs::{items, part_spelling, type_word},
};

pub(super) fn find(
    model: &Model<'_>,
    family: &Type,
    composition: &Type,
    part: &Type,
) -> Result<Option<Type>> {
    if model.composition.name != spelling(composition) {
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
    let mut found = None;
    for (declarations, in_part) in [
        (&model.parts[owner].contributions, true),
        (&model.composition.contributions, false),
    ] {
        if let Some(declarations) = declarations {
            visit(declarations, in_part, &part_name, &family, &mut found)?;
        }
    }
    Ok(found.filter(|ty| !matches!(ty, Type::Tuple(tuple) if tuple.elems.is_empty())))
}

fn visit(
    ty: &Type,
    in_part: bool,
    part: &str,
    family: &str,
    found: &mut Option<Type>,
) -> Result<()> {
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
    if spelling(candidate) == family {
        if found.is_some() {
            return Err(Error::new_spanned(
                ty,
                format!("more than one contribution for part `{part}` and family `{family}`"),
            ));
        }
        *found = Some((*source).clone());
    }
    Ok(())
}
