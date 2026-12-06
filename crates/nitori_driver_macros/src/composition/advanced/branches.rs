//! Generate the short loans of a branch list and of a reaction firing.

use crate::composition::driver_crate::DriverCrate;

use std::collections::{BTreeMap, BTreeSet};

use proc_macro2::{Span, TokenStream};
use quote::{format_ident, quote};
use syn::{Error, Ident, Result, Type};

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
    marker: &TokenStream,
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
                marker,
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

#[allow(clippy::too_many_arguments)]
fn branches(
    model: &Model<'_>,
    answers: &Answers,
    origin: usize,
    list: &Type,
    firing: &[String],
    expanding: &[ExpansionKey],
    expected: &NeedType,
    marker: &TokenStream,
) -> Result<Projection> {
    if !matches!(list, Type::Macro(mac) if mac.mac.path.segments.last().is_some_and(|name| name.ident == "List"))
    {
        return Err(Error::new_spanned(
            list,
            "SequentialNeeds expects List![...] of branch needs",
        ));
    }
    let q = &model.composition.target;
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
            let projected =
                project_needs(model, answers, origin, &needs, firing, expanding, marker)?;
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
                #DriverCrate::driver::expect_live_plan::<#kind, #marker, _>(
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
        #DriverCrate::need::Sequential::<#list_type, #positions, #position>::new(state, &#table)
    });
    Ok(Projection { position, body })
}

struct FireRunner {
    name: Ident,
    definition: TokenStream,
    reachable: BTreeSet<String>,
}

#[derive(Default)]
pub(in crate::composition) struct FireRunners {
    runners: BTreeMap<(usize, String), FireRunner>,
    active: Vec<BTreeSet<String>>,
}

impl FireRunners {
    pub(in crate::composition) fn definitions(&self) -> TokenStream {
        self.runners
            .values()
            .map(|runner| runner.definition.clone())
            .collect()
    }

    fn reuse(&mut self, key: &(usize, String), firing: &[String]) -> Option<Ident> {
        let runner = self.runners.get(key)?;
        // Walk the original expansion again when needed to report the cycle
        // at the nested Fire, including cycles that cross an At relocation.
        if firing.iter().any(|point| runner.reachable.contains(point)) {
            return None;
        }
        if let Some(parent) = self.active.last_mut() {
            parent.extend(runner.reachable.iter().cloned());
        }
        Some(runner.name.clone())
    }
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
    let q = &model.composition.target;
    let kind = &model.nodes[origin].view.kind;
    let position =
        quote!(#DriverCrate::need::BranchPosition<#q, #kind, #DriverCrate::need::EmptyPos>);
    let key = (origin, spelling);
    let cached = answers.fire_runners.borrow_mut().reuse(&key, firing);
    let name = if let Some(name) = cached {
        name
    } else {
        let reactions = model.reactions(origin, point);
        if reactions.is_empty() {
            // There is no registered point type to identify these tokens.
            // Keep empty firings local, with their own Rust type and order check.
            if let Some(parent) = answers.fire_runners.borrow_mut().active.last_mut() {
                parent.insert(key.1);
            }
            let body = quote! {
                #DriverCrate::need::Firing::<#point, #position>::new(state, |_, _| {
                    #DriverCrate::driver::check_reactions::<
                        #q, #kind, #point, #DriverCrate::nitori_hetero::list::List0
                    >();
                })
            };
            return Ok(Projection { position, body });
        }

        let mut nested = firing.to_vec();
        nested.push(key.1.clone());
        answers
            .fire_runners
            .borrow_mut()
            .active
            .push(BTreeSet::new());
        let run = fire_body(model, answers, origin, point, &reactions, &nested);
        let mut runners = answers.fire_runners.borrow_mut();
        let mut reachable = runners.active.pop().expect("the active firing");
        let run = run?;
        reachable.insert(key.1.clone());
        if let Some(parent) = runners.active.last_mut() {
            parent.extend(reachable.iter().cloned());
        }
        let q_name = &model.composition.name;
        let decl_lead = model.composition.impl_decl_lead();
        let where_clause = model.composition.where_clause();
        let name = format_ident!(
            "__nitori_{q_name}_fire_{}",
            runners.runners.len(),
            span = Span::from(proc_macro::Span::def_site()),
        );
        let definition = quote! {
            #[allow(non_snake_case)]
            #[inline]
            fn #name<'t #decl_lead>(
                state: #DriverCrate::need::ScopeState<'t, #q, #kind>,
            ) -> #DriverCrate::need::Firing<'t, #point, #position> #where_clause {
                #DriverCrate::need::Firing::<#point, #position>::new(
                    state, |_state, _payload| { #run },
                )
            }
        };
        runners.runners.insert(
            key,
            FireRunner {
                name: name.clone(),
                definition,
                reachable,
            },
        );
        name
    };
    let body = quote!({
        let firing: #DriverCrate::need::Firing<'_, #point, #position> = #name(state);
        firing
    });
    Ok(Projection { position, body })
}

fn fire_body(
    model: &Model<'_>,
    answers: &Answers,
    origin: usize,
    point: &Type,
    reactions: &[&Type],
    firing: &[String],
) -> Result<TokenStream> {
    let q = &model.composition.target;
    let kind = &model.nodes[origin].view.kind;
    let reborrow = quote! {
        let root = _state.root.reborrow();
        let at = &_state.anchor;
        let context = &mut *_state.context;
    };
    let mut run = Vec::new();
    let mut batch = answers.batch();
    for reaction in reactions {
        let reaction_marker = quote!(#reaction);
        let Some(Projection { position, body }) = batch.expand(|| {
            let needs = answer(
                model,
                answers,
                reaction,
                super::super::NeedsFor::Reaction(point),
            )?;
            // A reaction starts its own need expansion. The firing path detects
            // cycles that pass through a reaction.
            project_needs(
                model,
                answers,
                origin,
                &needs,
                firing,
                &[],
                &reaction_marker,
            )
        })?
        else {
            continue;
        };
        run.push(quote! {{
            #reborrow
            let project = move || { let context = context; #body };
            let view = #DriverCrate::driver::expect_live_plan::<#kind, #reaction, _>(
                project(), ::core::concat!("reaction to `", ::core::stringify!(#point), "`")
            );
            <#reaction as #DriverCrate::react::Reaction<#point>>::run::<#position>(view, _payload);
        }});
    }
    batch.complete()?;
    Ok(quote! {
        #DriverCrate::driver::check_reactions::<
            #q, #kind, #point, #DriverCrate::nitori_hetero::List![#(#reactions),*]
        >();
        #(#run)*
    })
}
