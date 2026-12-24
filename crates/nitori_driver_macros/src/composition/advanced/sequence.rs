//! Generate a scope that reborrows the tree for each child.

use crate::composition::driver_crate::DriverCrate;

use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};
use syn::{Error, Result, Type};

use super::{
    Answers, ExpansionKey, Model, Projection, ProjectionScope, position, project_in,
    require_sole_branch, route,
};
use crate::composition::{
    declarations::spelling,
    list_value,
    needs::{Needs, component, diagnostic, type_word},
};

pub(super) fn project(
    model: &Model<'_>,
    answers: &Answers,
    origin: usize,
    inputs: &Needs,
    firing: &[String],
    expanding: &[ExpansionKey],
    marker: &TokenStream,
) -> Result<Option<Projection>> {
    for (index, need) in inputs.items.iter().enumerate() {
        let Ok((word, args)) = type_word(&need.resolved) else {
            continue;
        };
        let ("EachChild", [anchor, child, inner]) = (word.as_str(), args.as_slice()) else {
            continue;
        };
        require_sole_branch(inputs, &need.declared)?;
        let result = (|| {
            let expected = inputs.item_type(index);
            let matched = component(model, origin, anchor, None)?;
            let inner =
                Needs::parse(inner, Type::clone)?.with_type(expected.arg("EachChild", 2, 3));
            let check = matched.check(model, &expected.arg("EachChild", 0, 3), anchor);
            let anchor = matched.node;
            let candidates = model
                .nodes
                .iter()
                .enumerate()
                .filter(|(_, node)| {
                    node.parent == Some(anchor)
                        && node
                            .components
                            .iter()
                            .any(|field| spelling(field.ty) == spelling(child))
                })
                .map(|(index, _)| index)
                .collect::<Vec<_>>();
            let [child_kind] = candidates.as_slice() else {
                return Err(Error::new_spanned(
                    child,
                    format!(
                        "EachChild needs one direct child kind carrying `{}`; found {}",
                        spelling(child),
                        candidates.len(),
                    ),
                ));
            };
            let Projection { position, body } = build(
                model,
                answers,
                [origin, anchor, *child_kind],
                &inner,
                inputs.list,
                firing,
                expanding,
                marker,
            )?;
            Ok(Projection {
                position,
                body: quote!(#check #body),
            })
        })()
        .map_err(|error| diagnostic(&need.declared, error))?;
        return Ok(Some(result));
    }
    Ok(None)
}

#[allow(clippy::too_many_arguments)]
fn build(
    model: &Model<'_>,
    answers: &Answers,
    [origin, anchor, child]: [usize; 3],
    inputs: &Needs,
    list: bool,
    firing: &[String],
    expanding: &[ExpansionKey],
    marker: &TokenStream,
) -> Result<Projection> {
    let q = &model.composition.target;
    let anchor_kind = &model.nodes[anchor].view.kind;
    let child_kind = &model.nodes[child].view.kind;
    let Projection {
        position: inner_position,
        body: inner_body,
    } = project_in(
        ProjectionScope::ShortLoan,
        model,
        answers,
        child,
        inputs,
        firing,
        expanding,
        marker,
    )?;
    let scope_position = position::named(
        model,
        answers,
        &quote! {
            type Inner = #inner_position;
            type Scope = #DriverCrate::need::ChildScopePosition<
                #q, #anchor_kind, #child_kind, #DriverCrate::need::EmptyPos
            >;
        },
    );
    let position = if list {
        quote!(#DriverCrate::nitori_hetero::List![#scope_position])
    } else {
        scope_position.clone()
    };

    let (extract_anchor, anchor_keys) = steps(model, anchor, false);
    let anchor_address = address(model, anchor, &anchor_keys);
    let (read_anchor, _) = steps(model, anchor, true);
    let child_store = quote! {{
        let _route = state.anchor.route();
        let _node = &state.root;
        #read_anchor
        #DriverCrate::driver::child_storage_ref::<#anchor_kind, #child_kind, _, _>(_node)
    }};
    let child_key = format_ident!("key_{}", anchor_keys.len());
    let mut keys = anchor_keys;
    keys.push(child_key.clone());
    let child_address = address(model, child, &keys);
    let origin_kind = &model.nodes[origin].view.kind;
    let child_needs = inputs.ty().project();
    let values = list_value([quote!(scope)]);
    let live = route::live(model, origin);
    let body = quote! {
        let _: &#DriverCrate::structure::KeyAddress<_, #origin_kind> = at;
        #live?;
        let anchor = {
            let _route = at.route();
            #extract_anchor
            #anchor_address
        };
        let scope = #DriverCrate::need::Scope::<#child_needs, #scope_position>::new(
            #DriverCrate::need::ScopeState::owned(root, context, anchor),
            |state, slot| #child_store.next_key(slot),
            |state, key| {
                let children = #child_store;
                children.key(children.find(key)?)
            },
            |state, key| {
                let address = || {
                    let _route = state.anchor.route();
                    #extract_anchor
                    let #child_key = key;
                    Some(#child_address)
                };
                let at = #DriverCrate::driver::expect_live_plan::<#anchor_kind, #marker, _>(
                    address(), "child scope anchor"
                );
                let at = &at;
                let root = state.root.reborrow();
                let context = &mut *state.context;
                #DriverCrate::driver::expect_live_plan::<#child_kind, #marker, _>(
                    #inner_body, "child scope member"
                )
            },
        );
        Some(#DriverCrate::need::LoanValues::into_view(#values))
    };
    Ok(Projection { position, body })
}

fn path_to(model: &Model<'_>, kind: usize) -> Vec<usize> {
    model.chain(kind).rev().collect()
}

fn steps(model: &Model<'_>, kind: usize, read: bool) -> (TokenStream, Vec<Ident>) {
    let path = path_to(model, kind);
    let mut keys = Vec::new();
    let steps = path
        .windows(2)
        .enumerate()
        .map(|(depth, edge)| {
            let parent = &model.nodes[edge[0]].view.kind;
            let child = &model.nodes[edge[1]].view.kind;
            let key = format_ident!("key_{depth}");
            keys.push(key.clone());
            let locate = read.then(|| quote! {
            let store = #DriverCrate::driver::child_storage_ref::<#parent, #child, _, _>(_node);
            let _node = store.get(store.find(#key)?)?;
        });
            quote! {
                let step = #DriverCrate::driver::child_key_step::<#parent, #child, _>(_route)?;
                let #key = step.key;
                let _route = step.below;
                #locate
            }
        })
        .collect();
    (steps, keys)
}

pub(super) fn address(model: &Model<'_>, kind: usize, keys: &[Ident]) -> TokenStream {
    let path = path_to(model, kind);
    let target = &model.nodes[kind].view.kind;
    let mut address = quote!(#DriverCrate::structure::KeyAddress::<#target, #target>::here());
    for (edge, key) in path.windows(2).zip(keys).rev() {
        let parent = &model.nodes[edge[0]].view.kind;
        let child = &model.nodes[edge[1]].view.kind;
        address = quote!(#DriverCrate::structure::KeyAddress::<#parent, #parent>::below::<#child, _, #target>(
            ::core::clone::Clone::clone(#key), #address,
        ));
    }
    address
}
