//! What the projection generators share: the positions of lent values, the
//! names of nodes, columns and contexts, edge storage types, and the lent
//! clock and wake box.

use crate::composition::driver_crate::DriverCrate;

use std::collections::BTreeSet;

use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::Ident;

use super::{
    Model,
    resolve::{Column, Selection},
};

pub(super) fn top_position(
    model: &Model<'_>,
    selections: &[Selection<'_>],
    list: bool,
) -> TokenStream {
    let positions = selections
        .iter()
        .map(|selection| position(model, selection));
    if list {
        quote!(#DriverCrate::nitori_hetero::List![#(#positions),*])
    } else {
        quote!(#(#positions)*)
    }
}

fn position(model: &Model<'_>, selection: &Selection<'_>) -> TokenStream {
    match selection {
        Selection::List(items) => top_position(model, items, true),
        Selection::EmptyContribution(_) => top_position(model, &[], true),
        Selection::Under {
            anchor,
            member,
            need,
            ..
        } => {
            let route = member_route(model, *anchor, *member);
            let inside = position(model, need);
            quote!(#DriverCrate::need::TreePosition<
                <#route as #DriverCrate::need::MemberRoute>::Shape, #inside
            >)
        }
        Selection::Contribution { need, .. } => position(model, need),
        Selection::At { need, .. } | Selection::Capability { need, .. } => {
            let inside = position(model, need);
            quote!(#DriverCrate::need::TreePosition<#DriverCrate::need::Single, #inside>)
        }
        Selection::Address(kind) => {
            let address = address_type(model, *kind);
            quote!(#DriverCrate::need::AddressPosition<#address>)
        }
        _ => quote!(#DriverCrate::need::EmptyPos),
    }
}

fn address_type(model: &Model<'_>, kind: usize) -> TokenStream {
    let root = &model.composition.root;
    let kind = &model.nodes[kind].view.kind;
    quote!(#DriverCrate::structure::KeyAddress<#root, #kind>)
}

pub(in crate::composition) fn children<'a>(
    model: &'a Model<'_>,
    parent: usize,
) -> impl Iterator<Item = usize> + 'a {
    model
        .nodes
        .iter()
        .enumerate()
        .filter_map(move |(kind, node)| (node.parent == Some(parent)).then_some(kind))
}

pub(in crate::composition) fn edge_storage(
    model: &Model<'_>,
    parent: usize,
    child: usize,
) -> TokenStream {
    let parent = &model.nodes[parent].view.kind;
    let child = &model.nodes[child].view.kind;
    quote!(<#parent as #DriverCrate::need::MemberStorage<#child>>::Storage)
}

pub(in crate::composition) fn member_route(
    model: &Model<'_>,
    anchor: usize,
    member: usize,
) -> TokenStream {
    let route = model
        .chain(member)
        .take_while(|&index| index != anchor)
        .collect::<Vec<_>>();
    let mut path = quote!(#DriverCrate::need::Here);
    for child in route {
        let parent = model.nodes[child]
            .parent
            .expect("each route edge has a parent");
        let storage = edge_storage(model, parent, child);
        path = quote!(#DriverCrate::need::Below<#storage, #path>);
    }
    path
}

pub(super) fn column_name(column: Column, prefix: &str) -> Ident {
    format_ident!("_{prefix}_{}_{}", column.kind, column.slot)
}

pub(super) fn kind_context(kind: usize) -> Ident {
    format_ident!("_context_{kind}")
}

pub(super) fn needed_contexts(selections: &[Selection<'_>]) -> BTreeSet<usize> {
    fn collect(selection: &Selection<'_>, needed: &mut BTreeSet<usize>) {
        match selection {
            Selection::Requests(kind) => {
                needed.insert(*kind);
            }
            // `Defer` reads the deferred points of the operation context.
            Selection::Clock(_) | Selection::Wakes(_) | Selection::Defer { .. } => {
                needed.insert(0);
            }
            Selection::List(items) => {
                for item in items {
                    collect(item, needed);
                }
            }
            Selection::At { need, .. }
            | Selection::Under { need, .. }
            | Selection::Capability { need, .. }
            | Selection::Contribution { need, .. } => collect(need, needed),
            Selection::Component(..)
            | Selection::Waker(_)
            | Selection::NewKey
            | Selection::Key(..)
            | Selection::Address(_)
            | Selection::EmptyContribution(_) => {}
        }
    }
    let mut needed = BTreeSet::new();
    for selection in selections {
        collect(selection, &mut needed);
    }
    needed
}

pub(super) fn emit_contexts(model: &Model<'_>, needed: &BTreeSet<usize>) -> TokenStream {
    if needed.is_empty() {
        return quote!(let _ = context;);
    }
    let composition = &model.composition.target;
    let contexts = needed.iter().map(|&i| {
        let kind = &model.nodes[i].view.kind;
        let var = kind_context(i);
        quote!(let #var = #DriverCrate::driver::kind_operation_context::<#composition, #kind, _>(&_contexts);)
    });
    quote! {
        let _contexts = #DriverCrate::driver::operation_context::<#composition>(context);
        #(#contexts)*
    }
}

pub(super) fn lent_clock(clock: &TokenStream) -> TokenStream {
    quote!({
        let clock: &#DriverCrate::need::LentClock<#clock> = _context_0.clock;
        clock
    })
}

pub(super) fn wake_box(priority: &TokenStream) -> TokenStream {
    quote!({
        let wakes: #DriverCrate::need::WakeBox<'_, #priority> = _context_0.wakes;
        wakes
    })
}

/// The handle of `Defer<point>` at the node of the waker source `source`,
/// whose reactions the deferred runner `runner` runs.
pub(super) fn deferring(
    model: &Model<'_>,
    point: &TokenStream,
    runner: Option<u32>,
    source: &TokenStream,
) -> TokenStream {
    let q = &model.composition.target;
    let runner = match runner {
        Some(index) => quote!(::core::option::Option::Some(
            #DriverCrate::driver::DeferredRunnerNumber::new(#index)
        )),
        None => quote!(::core::option::Option::None),
    };
    quote!(#DriverCrate::driver::deferring::<#q, #point>(&_contexts, #source, #runner))
}

pub(super) fn locator_label(locator: &super::Locator) -> TokenStream {
    let select = &locator.select;
    quote!(::core::concat!(
        "At selector `",
        ::core::stringify!(#select),
        "`"
    ))
}

pub(super) fn assemble(
    model: &Model<'_>,
    ty: &TokenStream,
    selection: &Selection<'_>,
    value: TokenStream,
) -> TokenStream {
    let position = position(model, selection);
    quote!(<#ty as #DriverCrate::capability::Capability>::assemble::<#position>(#value))
}

pub(super) fn waker(slot: usize, node: &Ident) -> TokenStream {
    quote!(#DriverCrate::driver::waker_source(&#node).component_at(#slot))
}
