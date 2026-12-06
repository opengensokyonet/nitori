//! Project wrappers around a loan that retains the tree between short borrows.

use crate::composition::driver_crate::DriverCrate;

use proc_macro2::TokenStream;
use quote::quote;
use syn::{Result, Type};

use super::{
    Answers, ExpansionKey, Model, Projection, check_expansion, contribution, emit, locator,
    project_needs, require_sole_branch, selector_name,
};
use crate::composition::{
    NeedsFor, answer, list_value,
    needs::{NeedType, Needs, diagnostic, type_word},
};

pub(super) fn project(
    model: &Model<'_>,
    answers: &Answers,
    origin: usize,
    needs: &Needs,
    firing: &[String],
    expanding: &[ExpansionKey],
    marker: &TokenStream,
) -> Result<Option<Projection>> {
    for (index, need) in needs.items.iter().enumerate() {
        let ty = &need.resolved;
        let at_need = |error| diagnostic(&need.declared, error);
        // A nested list can retain the tree only through a wrapper.
        if super::resolve::list_type(ty) {
            let inner = Needs::parse(ty, Type::clone)
                .map_err(at_need)?
                .with_type(needs.item_type(index));
            if let Some(holding) =
                holding_input(model, answers, &inner, expanding, true).map_err(at_need)?
            {
                require_sole_branch(needs, &holding)?;
                let projected =
                    project_needs(model, answers, origin, &inner, firing, expanding, marker)?;
                return Ok(Some(wrap_list(projected, needs.list)));
            }
            continue;
        }
        let Ok((word, args)) = type_word(ty) else {
            continue;
        };
        let projected = match (word.as_str(), args.as_slice()) {
            ("At", [target, inner]) => {
                let inputs = Needs::parse(inner, Type::clone)
                    .map_err(at_need)?
                    .with_type(needs.item_type(index).arg("At", 1, 2));
                if holding_input(model, answers, &inputs, expanding, false)
                    .map_err(at_need)?
                    .is_none()
                {
                    continue;
                }
                require_sole_branch(needs, &need.declared)?;
                relocate(model, answers, target, &inputs, firing, expanding, marker)
                    .map_err(at_need)?
            }
            ("Cap" | "PartNeeds", _) => {
                let expected = needs.item_type(index);
                let Some((inputs, expanding)) =
                    declared_inputs(model, answers, &word, &args, expanding, Some(&expected))
                        .map_err(at_need)?
                else {
                    continue;
                };
                if holding_input(model, answers, &inputs, &expanding, false)
                    .map_err(at_need)?
                    .is_none()
                {
                    continue;
                }
                require_sole_branch(needs, &need.declared)?;
                let projected =
                    project_needs(model, answers, origin, &inputs, firing, &expanding, marker)
                        .map_err(at_need)?;
                if let ("Cap", [capability]) = (word.as_str(), args.as_slice()) {
                    assemble(capability, projected)
                } else {
                    projected
                }
            }
            _ => continue,
        };
        return Ok(Some(wrap_list(projected, needs.list)));
    }
    Ok(None)
}

fn holding_input(
    model: &Model<'_>,
    answers: &Answers,
    needs: &Needs,
    expanding: &[ExpansionKey],
    wrapped_only: bool,
) -> Result<Option<Type>> {
    for need in &needs.items {
        let ty = &need.resolved;
        if super::resolve::list_type(ty) {
            let inputs = Needs::parse(ty, Type::clone)?;
            if let Some(holding) = holding_input(model, answers, &inputs, expanding, wrapped_only)?
            {
                return Ok(Some(holding));
            }
        } else if holds_tree(model, answers, ty, expanding, wrapped_only)? {
            return Ok(Some(need.declared.clone()));
        }
    }
    Ok(None)
}

fn holds_tree(
    model: &Model<'_>,
    answers: &Answers,
    ty: &Type,
    expanding: &[ExpansionKey],
    wrapped_only: bool,
) -> Result<bool> {
    let Ok((word, args)) = type_word(ty) else {
        return Ok(false);
    };
    match (word.as_str(), args.as_slice()) {
        ("EachChild" | "SequentialNeeds" | "Fire", _) => Ok(!wrapped_only),
        ("At", [_, inner]) => {
            let inputs = Needs::parse(inner, Type::clone)?;
            Ok(holding_input(model, answers, &inputs, expanding, false)?.is_some())
        }
        ("Cap" | "PartNeeds", _) => {
            let Some((inputs, expanding)) =
                declared_inputs(model, answers, &word, &args, expanding, None)?
            else {
                return Ok(false);
            };
            Ok(holding_input(model, answers, &inputs, &expanding, false)?.is_some())
        }
        _ => Ok(false),
    }
}

fn declared_inputs(
    model: &Model<'_>,
    answers: &Answers,
    word: &str,
    args: &[&Type],
    expanding: &[ExpansionKey],
    declared: Option<&NeedType>,
) -> Result<Option<(Needs, Vec<ExpansionKey>)>> {
    let contribution;
    let (source, binding) = match (word, args) {
        ("Cap", [capability]) => (*capability, NeedsFor::Capability),
        ("PartNeeds", [family, composition, part]) => {
            contribution = contribution::find(model, family, composition, part)?.registered;
            let Some(registered) = &contribution else {
                return Ok(None);
            };
            (registered, NeedsFor::Contribute { family, declared })
        }
        _ => return Ok(None),
    };
    let key = check_expansion(source, &binding, expanding)?;
    let inputs = answer(model, answers, source, binding)?;
    let mut expanding = expanding.to_vec();
    expanding.push(key);
    Ok(Some((inputs, expanding)))
}

fn wrap_list(Projection { position, body }: Projection, list: bool) -> Projection {
    if !list {
        return Projection { position, body };
    }
    let values = list_value([quote!(view)]);
    Projection {
        position: quote!(#DriverCrate::nitori_hetero::List![#position]),
        body: quote! {
            let view = { #body }?;
            Some(#values)
        },
    }
}

fn assemble(capability: &Type, Projection { position, body }: Projection) -> Projection {
    Projection {
        position: quote!(#DriverCrate::need::TreePosition<#DriverCrate::need::Single, #position>),
        body: quote! {
            let view = { #body }?;
            Some(<#capability as #DriverCrate::capability::Capability>::assemble::<#position>(view))
        },
    }
}

fn relocate(
    model: &Model<'_>,
    answers: &Answers,
    target: &Type,
    inputs: &Needs,
    firing: &[String],
    expanding: &[ExpansionKey],
    marker: &TokenStream,
) -> Result<Projection> {
    let (target, selector) = locator(model, target)?;
    let name = selector_name(model, selector);
    let label = emit::locator_label(selector);
    let kind = &model.nodes[target].view.kind;
    let Projection { position, body } =
        project_needs(model, answers, target, inputs, firing, expanding, marker)?;
    Ok(Projection {
        position: quote!(#DriverCrate::need::TreePosition<#DriverCrate::need::Single, #position>),
        body: quote! {
            #DriverCrate::structure::resolve_node(&root, at.route())?;
            let selected = #name(&root, at.route());
            let at = &selected;
            let view = (move || { let context = context; #body })();
            Some(#DriverCrate::driver::expect_live_plan::<#kind, #marker, _>(view, #label))
        },
    })
}
