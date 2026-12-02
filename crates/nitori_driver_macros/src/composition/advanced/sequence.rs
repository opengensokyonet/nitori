//! Generate a scope that reborrows the tree for each child.

use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};
use syn::{Error, Result, Type};

use super::{Model, Projection, uses_tree};
use crate::composition::{
    declarations::spelling,
    needs::{Needs, component, diagnostic, type_word},
};

pub(super) fn project(
    model: &Model<'_>,
    origin: usize,
    inputs: &Needs,
    component_state: bool,
) -> Result<Option<Projection>> {
    for need in &inputs.items {
        let Ok((word, args)) = type_word(&need.resolved) else {
            continue;
        };
        let ("EachChild", [anchor, child, inner]) = (word.as_str(), args.as_slice()) else {
            continue;
        };
        let result = (|| {
            if component_state || inputs.items.len() != 1 {
                return Err(Error::new_spanned(&need.resolved, "EachChild holds the tree while reborrowing its children and must be the only input"));
            }
            let (anchor, _) = component(model, origin, anchor, None)?;
            let candidates = model.nodes.iter().enumerate().filter(|(_, node)| {
                node.parent == Some(anchor)
                    && node.components.iter().any(|field| spelling(field.ty) == spelling(child))
            }).map(|(index, _)| index).collect::<Vec<_>>();
            let [child_kind] = candidates.as_slice() else {
                return Err(Error::new_spanned(child, format!(
                    "EachChild needs one direct child kind carrying `{}`; found {}",
                    spelling(child), candidates.len(),
                )));
            };
            build(model, origin, anchor, *child_kind, inner, inputs.list)
        })().map_err(|error| diagnostic(&need.declared, error))?;
        return Ok(Some(result));
    }
    Ok(None)
}

fn build(
    model: &Model<'_>,
    origin: usize,
    anchor: usize,
    child: usize,
    inner: &Type,
    list: bool,
) -> Result<Projection> {
    let inputs = Needs::parse(inner, Type::clone)?;
    let q = &model.composition.name;
    let anchor_kind = &model.nodes[anchor].view.kind;
    let child_kind = &model.nodes[child].view.kind;
    let (inner_position, inner_body) = if uses_tree(model, child, &inputs) {
        let Projection { position, body } = super::project(model, child, &inputs)?;
        (position, body)
    } else {
        let view = &model.nodes[child].view.name;
        let fields = inputs.fields(model, child)?;
        let values = (0..fields.len()).map(|index| format_ident!("need_{index}"));
        (
            quote!(::nitori_driver::need::EmptyPos),
            quote! {
                ::nitori_driver::driver::compile_loans!(
                    ChildLoan [@project #view<'a>] { lend ChildFields { #(#fields),* } }
                );
                let view = <#q as ::nitori_driver::driver::OperationView<#child_kind>>::view(root, at, context)?;
                let fields = ChildFields::__project_view(view);
                Some(::nitori_driver::need::LoanValues::into_view(
                    ::nitori_driver::nitori_hetero::list![#(fields.#values),*]
                ))
            },
        )
    };
    let scope_position = quote!(::nitori_driver::need::ChildScopePosition<#q, #anchor_kind, #child_kind, #inner_position>);
    let position = if list {
        quote!(::nitori_driver::nitori_hetero::List![#scope_position])
    } else {
        scope_position.clone()
    };

    let (extract_anchor, anchor_keys) = steps(model, anchor, false);
    let anchor_address = address(model, anchor, &anchor_keys);
    let (read_anchor, _) = steps(model, anchor, true);
    let child_key = format_ident!("key_{}", anchor_keys.len());
    let mut keys = anchor_keys;
    keys.push(child_key.clone());
    let child_address = address(model, child, &keys);
    let origin_kind = &model.nodes[origin].view.kind;
    let body = quote! {
        let _: &::nitori_driver::structure::KeyAddress<_, #origin_kind> = at;
        ::nitori_driver::structure::resolve_node(&root, at.route())?;
        let anchor = {
            let _route = at.route();
            #extract_anchor
            #anchor_address
        };
        let scope = ::nitori_driver::need::Scope::<#inner, #scope_position>::new(
            ::nitori_driver::need::ScopeState { root, context, anchor },
            |state, slot| {
                let _route = state.anchor.route();
                let _node = &state.root;
                #read_anchor
                ::nitori_driver::driver::child_storage_ref::<#anchor_kind, #child_kind, _, _>(_node)
                    .next_key(slot)
            },
            |state, key, f| {
                let address = || {
                    let _route = state.anchor.route();
                    #extract_anchor
                    let #child_key = key;
                    Some(#child_address)
                };
                let at = address().expect("a child scope retains its anchor");
                let at = &at;
                let root = state.root.reborrow();
                let context = &mut *state.context;
                let project = || { #inner_body };
                let inputs = project().expect("a child scope only visits live children");
                f(key, inputs);
            },
        );
        Some(::nitori_driver::need::LoanValues::into_view(
            ::nitori_driver::nitori_hetero::list![scope]
        ))
    };
    Ok(Projection { position, body })
}

fn route(model: &Model<'_>, kind: usize) -> Vec<usize> {
    model.chain(kind).rev().collect()
}

fn steps(model: &Model<'_>, kind: usize, read: bool) -> (TokenStream, Vec<Ident>) {
    let path = route(model, kind);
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
            let store = ::nitori_driver::driver::child_storage_ref::<#parent, #child, _, _>(_node);
            let _node = store.get(store.find(#key)?)?;
        });
            quote! {
                let step = ::nitori_driver::driver::child_key_step::<#parent, #child, _>(_route)?;
                let #key = step.key;
                let _route = step.below;
                #locate
            }
        })
        .collect();
    (steps, keys)
}

fn address(model: &Model<'_>, kind: usize, keys: &[Ident]) -> TokenStream {
    let path = route(model, kind);
    let target = &model.nodes[kind].view.kind;
    let mut address = quote!(::nitori_driver::structure::KeyAddress::<#target, #target>::here());
    for (edge, key) in path.windows(2).zip(keys).rev() {
        let parent = &model.nodes[edge[0]].view.kind;
        let child = &model.nodes[edge[1]].view.kind;
        address = quote!(::nitori_driver::structure::KeyAddress::<#parent, #parent>::below::<#child, _, #target>(
            ::core::clone::Clone::clone(#key), #address,
        ));
    }
    address
}
