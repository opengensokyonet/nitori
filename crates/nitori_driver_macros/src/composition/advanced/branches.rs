//! Generate the short loans of a branch list and of a reaction firing.

use proc_macro2::TokenStream;
use quote::quote;
use syn::{Error, Result, Type};

use super::{Answers, Model, Projection, project_with_state};
use crate::composition::{
    answer,
    declarations::spelling,
    needs::{Needs, diagnostic, items, type_word},
};

pub(super) fn project(
    model: &Model<'_>,
    answers: &Answers,
    origin: usize,
    needs: &Needs,
    component_state: bool,
    firing: &[String],
) -> Result<Option<Projection>> {
    for need in &needs.items {
        let Ok((word, arguments)) = type_word(&need.resolved) else {
            continue;
        };
        let (word @ ("SequentialNeeds" | "Fire"), [argument]) =
            (word.as_str(), arguments.as_slice())
        else {
            continue;
        };
        if component_state || needs.items.len() != 1 {
            return Err(diagnostic(
                &need.declared,
                Error::new_spanned(
                    &need.resolved,
                    format!(
                        "{word} holds the tree between short borrows and must be the only input"
                    ),
                ),
            ));
        }
        let checked = match word {
            "SequentialNeeds" => branches(model, answers, origin, argument, firing)?,
            _ => fire(model, answers, origin, argument, firing)?,
        };
        return Ok(Some(wrap(checked, needs.list)));
    }
    Ok(None)
}

/// Shapes a single holding item in the same way as a scalar need or a one-item list.
fn wrap(Projection { position, body }: Projection, list: bool) -> Projection {
    let position = if list {
        quote!(::nitori_driver::nitori_hetero::List![#position])
    } else {
        position
    };
    Projection {
        position,
        body: quote! {
            ::nitori_driver::structure::resolve_node(&root, at.route())?;
            let state = ::nitori_driver::need::ScopeState { root, context, anchor: at.clone() };
            Some(::nitori_driver::need::LoanValues::into_view(
                ::nitori_driver::nitori_hetero::list![#body]
            ))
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
    for (index, branch) in items(list)?.iter().enumerate().rev() {
        let needs = Needs::parse(branch, Type::clone)?;
        let Projection { position, body } =
            project_with_state(model, answers, origin, &needs, None, firing)?;
        positions.push(position);
        table = quote!((
            |state| {
                #reborrow
                let project = move || { let context = context; #body };
                ::nitori_driver::driver::expect_live_plan::<#kind, __NitoriPlan, _>(
                    project(), ::core::concat!("short loan branch ", ::core::stringify!(#index))
                )
            },
            #table,
        ));
    }
    positions.reverse();
    let positions = quote!(::nitori_driver::nitori_hetero::List![#(#positions),*]);
    let position = quote!(::nitori_driver::need::BranchPosition<#q, #kind, #positions>);
    let body = quote!(
        ::nitori_driver::need::Sequential::<#list, #positions, #position>::new(state, #table)
    );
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
        quote!(::nitori_driver::need::BranchPosition<#q, #kind, ::nitori_driver::need::EmptyPos>);
    let reactions = model.reactions(origin, point);
    let reborrow = quote! {
        let root = _state.root.reborrow();
        let at = &_state.anchor;
        let context = &mut *_state.context;
    };
    let mut run = Vec::new();
    for reaction in &reactions {
        let needs = answer(
            model,
            answers,
            reaction,
            super::super::NeedsFor::Reaction(point),
        )?;
        let Projection { position, body } =
            project_with_state(model, answers, origin, &needs, None, &firing)?;
        run.push(quote! {{
            type __NitoriPlan = #reaction;
            #reborrow
            let project = move || { let context = context; #body };
            let view = ::nitori_driver::driver::expect_live_plan::<#kind, __NitoriPlan, _>(
                project(), ::core::concat!("reaction to `", ::core::stringify!(#point), "`")
            );
            <#reaction as ::nitori_driver::react::Reaction<#point>>::run::<#position>(view, _payload);
        }});
    }
    let body = quote! {
        ::nitori_driver::need::Firing::<#point, #position>::new(state, |_state, _payload| {
            ::nitori_driver::driver::check_reactions::<
                #q, #kind, #point, ::nitori_driver::nitori_hetero::List![#(#reactions),*]
            >();
            #(#run)*
        })
    };
    Ok(Projection { position, body })
}
