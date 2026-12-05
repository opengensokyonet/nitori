//! Generate the short loans of a branch list and of a reaction firing.

use crate::composition::driver_crate::DriverCrate;

use proc_macro2::TokenStream;
use quote::quote;
use syn::{Error, Result, Type};

use super::{Answers, ExpansionKey, Model, Projection, project_needs, require_sole_branch};
use crate::composition::{
    answer,
    declarations::spelling,
    list_value,
    needs::{NeedType, Needs, items, type_word},
};

pub(super) fn project(
    model: &Model<'_>,
    answers: &Answers,
    origin: usize,
    needs: &Needs,
    firing: &[String],
    expanding: &[ExpansionKey],
) -> Result<Option<Projection>> {
    for (index, need) in needs.items.iter().enumerate() {
        let Ok((word, arguments)) = type_word(&need.resolved) else {
            continue;
        };
        let (word @ ("SequentialNeeds" | "Fire"), [argument]) =
            (word.as_str(), arguments.as_slice())
        else {
            continue;
        };
        require_sole_branch(needs, &need.declared)?;
        let checked = match word {
            "SequentialNeeds" => branches(
                model,
                answers,
                origin,
                argument,
                firing,
                expanding,
                &needs.item_type(index).arg("SequentialNeeds", 0, 1),
            )?,
            _ => fire(model, answers, origin, argument, firing)?,
        };
        return Ok(Some(wrap(checked, needs.list)));
    }
    Ok(None)
}

/// Shapes a single holding item in the same way as a scalar need or a one-item list.
fn wrap(Projection { position, body }: Projection, list: bool) -> Projection {
    let position = if list {
        quote!(#DriverCrate::nitori_hetero::List![#position])
    } else {
        position
    };
    let values = list_value([quote!(loan)]);
    Projection {
        position,
        body: quote! {
            #DriverCrate::structure::resolve_node(&root, at.route())?;
            let state = #DriverCrate::need::ScopeState { root, context, anchor: at.clone() };
            let loan = #body;
            Some(#DriverCrate::need::LoanValues::into_view(#values))
        },
    }
}

fn reborrow() -> TokenStream {
    quote! {
        let root = state.root.reborrow();
        let at = &state.anchor;
        let context = &mut *state.context;
    }
}

fn branches(
    model: &Model<'_>,
    answers: &Answers,
    origin: usize,
    list: &Type,
    firing: &[String],
    expanding: &[ExpansionKey],
    expected: &NeedType,
) -> Result<Projection> {
    if !matches!(list, Type::Macro(mac) if mac.mac.path.segments.last().is_some_and(|name| name.ident == "List"))
    {
        return Err(Error::new_spanned(
            list,
            "SequentialNeeds expects List![...] of branch needs",
        ));
    }
    let q = &model.composition.name;
    let kind = &model.nodes[origin].view.kind;
    let mut positions = Vec::new();
    let mut table = quote!(());
    let reborrow = reborrow();
    let inputs = items(list)?;
    let mut batch = answers.batch();
    let mut projections = Vec::new();
    for (index, branch) in inputs.iter().enumerate().rev() {
        projections.extend(batch.expand(|| {
            let needs = Needs::parse(branch, Type::clone)?.with_type(expected.list(index));
            let projected = project_needs(model, answers, origin, &needs, firing, expanding)?;
            Ok((index, projected))
        })?);
    }
    batch.complete()?;
    for (index, Projection { position, body }) in projections {
        positions.push(position);
        table = quote!((
            |state| {
                #reborrow
                let project = move || { let context = context; #body };
                #DriverCrate::driver::expect_live_plan::<#kind, __NitoriPlan, _>(
                    project(), ::core::concat!("short loan branch ", ::core::stringify!(#index))
                )
            },
            #table,
        ));
    }
    positions.reverse();
    let positions = quote!(#DriverCrate::nitori_hetero::List![#(#positions),*]);
    let position = quote!(#DriverCrate::need::BranchPosition<#q, #kind, #positions>);
    let (declarations, list_type) = expected.project();
    let body = quote!({
        #declarations
        #DriverCrate::need::Sequential::<#list_type, #positions, #position>::new(state, #table)
    });
    Ok(Projection { position, body })
}

fn fire(
    model: &Model<'_>,
    answers: &Answers,
    origin: usize,
    point: &Type,
    firing: &[String],
) -> Result<Projection> {
    let spelling = spelling(point);
    if firing.contains(&spelling) {
        return Err(Error::new_spanned(
            point,
            format!("reaction cycle fires `{spelling}` again"),
        ));
    }
    let mut firing = firing.to_vec();
    firing.push(spelling);

    let q = &model.composition.name;
    let kind = &model.nodes[origin].view.kind;
    let position =
        quote!(#DriverCrate::need::BranchPosition<#q, #kind, #DriverCrate::need::EmptyPos>);
    let reactions = model.reactions(origin, point);
    let reborrow = quote! {
        let root = _state.root.reborrow();
        let at = &_state.anchor;
        let context = &mut *_state.context;
    };
    let mut run = Vec::new();
    let mut batch = answers.batch();
    for reaction in &reactions {
        let Some(Projection { position, body }) = batch.expand(|| {
            let needs = answer(
                model,
                answers,
                reaction,
                super::super::NeedsFor::Reaction(point),
            )?;
            // A reaction starts its own need expansion. The firing path detects
            // cycles that pass through a reaction.
            project_needs(model, answers, origin, &needs, &firing, &[])
        })?
        else {
            continue;
        };
        run.push(quote! {{
            type __NitoriPlan = #reaction;
            #reborrow
            let project = move || { let context = context; #body };
            let view = #DriverCrate::driver::expect_live_plan::<#kind, __NitoriPlan, _>(
                project(), ::core::concat!("reaction to `", ::core::stringify!(#point), "`")
            );
            <#reaction as #DriverCrate::react::Reaction<#point>>::run::<#position>(view, _payload);
        }});
    }
    batch.complete()?;
    let body = quote! {
        #DriverCrate::need::Firing::<#point, #position>::new(state, |_state, _payload| {
            #DriverCrate::driver::check_reactions::<
                #q, #kind, #point, #DriverCrate::nitori_hetero::List![#(#reactions),*]
            >();
            #(#run)*
        })
    };
    Ok(Projection { position, body })
}
