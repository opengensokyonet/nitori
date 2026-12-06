//! Generate a selection pass followed by disjoint row borrows.

use crate::composition::driver_crate::DriverCrate;

use std::collections::BTreeSet;

use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::Ident;

use super::{
    Model,
    resolve::{Borrow, Column, Plan, Selection, within},
    selector_name,
};
use crate::composition::list_value;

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

fn points(kind: usize) -> Ident {
    format_ident!("_points_{kind}")
}

pub(super) fn column_name(column: Column, prefix: &str) -> Ident {
    format_ident!("_{prefix}_{}_{}", column.kind, column.slot)
}

pub(super) fn kind_context(kind: usize) -> Ident {
    format_ident!("_context_{kind}")
}

fn key_name(kind: usize) -> Ident {
    format_ident!("_key_{kind}")
}

pub(super) fn needed_contexts(selections: &[Selection<'_>]) -> BTreeSet<usize> {
    fn collect(selection: &Selection<'_>, needed: &mut BTreeSet<usize>) {
        match selection {
            Selection::Requests(kind) => {
                needed.insert(*kind);
            }
            Selection::Clock(_) | Selection::Wakes(_) => {
                needed.insert(0);
            }
            Selection::List(items) => {
                for item in items {
                    collect(item, needed);
                }
            }
            Selection::At { need, .. }
            | Selection::Under { need, .. }
            | Selection::Capability { need, .. } => collect(need, needed),
            Selection::Component(..)
            | Selection::Waker(_)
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

pub(super) fn projection(
    model: &Model<'_>,
    origin: usize,
    plan: &Plan<'_>,
    marker: &TokenStream,
) -> TokenStream {
    let origin_index = format_ident!("_origin");
    let slots = (0..plan.needs.len())
        .map(|i| format_ident!("_selection_{i}"))
        .collect::<Vec<_>>();
    let values = plan
        .needs
        .iter()
        .zip(&slots)
        .map(|(need, slot)| materialize(model, need, slot, marker));
    let contexts = emit_contexts(model, &needed_contexts(&plan.needs));
    let context_only = plan.needs.iter().all(|need| {
        matches!(
            need,
            Selection::Requests(_) | Selection::Clock(_) | Selection::Wakes(_)
        )
    });
    let values = list_value(values);
    let values = quote!(#DriverCrate::need::LoanValues::into_view(#values));
    if context_only {
        return quote! {
            #DriverCrate::structure::resolve_node(&root, at.route())?;
            #contexts
            Some(#values)
        };
    }

    let point_count = model.nodes.len();
    let point_names = (0..point_count).map(points);
    let topology = topology(model, 0);
    let origin_points = points(origin);
    let field_names = plan.fields.keys().map(|&col| column_name(col, "field"));
    let waker_names = plan.wakers.iter().map(|&col| column_name(col, "waker"));
    let selections = plan
        .needs
        .iter()
        .map(|need| select(model, need, origin, &origin_index, &[], marker));
    let tree = if plan.fields.is_empty() && plan.wakers.is_empty() {
        TokenStream::new()
    } else {
        let rows = borrowed_rows(model, plan, 0);
        quote! {
            {
                let _node = root.into_parts();
                #rows
            }
        }
    };
    let driver = DriverCrate;
    quote! {
        #(let mut #point_names = #driver::driver::ProjectionVec::new();)*
        {
            let _node = &root;
            let _ancestors = [usize::MAX; #point_count];
            #topology
        }
        let #origin_index = #origin_points.iter().position(|point| &point.0 == at)?;
        #(let #slots = #selections;)*
        #(let mut #field_names = #driver::driver::ProjectionVec::new();)*
        #(let mut #waker_names = #driver::driver::ProjectionVec::new();)*
        #tree
        #contexts
        Some(#values)
    }
}

fn topology(model: &Model<'_>, kind: usize) -> TokenStream {
    let kind_ty = &model.nodes[kind].view.kind;
    let mut address = quote!(#DriverCrate::structure::KeyAddress::<#kind_ty, #kind_ty>::here());
    let mut child = kind;
    while let Some(parent) = model.nodes[child].parent {
        let key = key_name(child);
        let parent_ty = &model.nodes[parent].view.kind;
        let child_ty = &model.nodes[child].view.kind;
        address = quote!(#DriverCrate::structure::KeyAddress::<#parent_ty, #parent_ty>::below::<#child_ty, _, #kind_ty>(
            ::core::clone::Clone::clone(#key), #address
        ));
        child = parent;
    }
    let row = points(kind);
    let own_key = if model.nodes[kind].parent.is_some() {
        let key = key_name(kind);
        quote!(::core::clone::Clone::clone(#key))
    } else {
        quote!(())
    };
    let descendants = children(model, kind).map(|child| {
        let child_ty = &model.nodes[child].view.kind;
        let visit = topology(model, child);
        let key = key_name(child);
        quote! {
            for (#key, _node) in #DriverCrate::driver::child_storage_ref::<#kind_ty, #child_ty, _, _>(&_node).iter() {
                #visit
            }
        }
    });
    quote! {
        let mut _ancestors = _ancestors;
        _ancestors[#kind] = #row.len();
        #row.push((#address, _ancestors, #own_key));
        #(#descendants)*
    }
}

fn borrowed_rows(model: &Model<'_>, plan: &Plan<'_>, kind: usize) -> TokenStream {
    let values = plan
        .fields
        .iter()
        .filter(|(column, _)| column.kind == kind)
        .map(|(&col, mode)| {
            let field = &model.nodes[kind].components[col.slot].field;
            let target = column_name(col, "field");
            match mode {
                Borrow::Shared => quote!(#target.push(&_node.data.#field);),
                Borrow::Exclusive => quote!(#target.push(Some(&mut _node.data.#field));),
            }
        });
    let wakers = plan
        .wakers
        .iter()
        .filter(|column| column.kind == kind)
        .map(|&col| {
            let target = column_name(col, "waker");
            let value = waker(col.slot, &format_ident!("_node"));
            quote!(#target.push(#value);)
        });
    let descendants = children(model, kind)
        .filter(|&child| {
            plan.fields
                .keys()
                .chain(&plan.wakers)
                .any(|column| within(model, column.kind, child))
        })
        .collect::<Vec<_>>();
    let visit = if descendants.is_empty() {
        TokenStream::new()
    } else {
        let q = &model.composition.target;
        let stores = descendants
            .iter()
            .map(|index| format_ident!("_store_{index}"))
            .collect::<Vec<_>>();
        let types = descendants.iter().map(|&child| {
            let ty = &model.nodes[child].view.kind;
            let storage = edge_storage(model, kind, child);
            quote!(#DriverCrate::structure::ChildMut<'_, #storage, #ty, #DriverCrate::call::PartsOf<#q>>)
        });
        let loops = descendants.iter().zip(&stores).map(|(&child, store)| {
            let visit = borrowed_rows(model, plan, child);
            quote!(for (_, _node) in #store.iter_mut() { #visit })
        });
        quote! {
            let stores: #DriverCrate::nitori_hetero::List![#(#types),*] =
                #DriverCrate::nitori_hetero::list::Sculpt::sculpt(_node.children.into_mut()).selected;
            let #DriverCrate::nitori_hetero::list_pat![#(#stores),*] = stores;
            #(#loops)*
        }
    };
    quote! {
        #(#wakers)*
        #(#values)*
        #visit
    }
}

fn select(
    model: &Model<'_>,
    need: &Selection<'_>,
    origin: usize,
    index: &Ident,
    members: &[(usize, Ident)],
    marker: &TokenStream,
) -> TokenStream {
    let current = points(origin);
    match need {
        Selection::Component(column, _) | Selection::Waker(column) => {
            let kind = column.kind;
            quote!(#current[#index].1[#kind])
        }
        Selection::Key(..) | Selection::Address(_) => quote!(#index),
        Selection::Requests(_)
        | Selection::Clock(_)
        | Selection::Wakes(_)
        | Selection::EmptyContribution(_) => quote!(()),
        Selection::List(items) => {
            let values = items
                .iter()
                .map(|item| select(model, item, origin, index, members, marker));
            quote!((#(#values,)*))
        }
        Selection::Capability { need, .. } => select(model, need, origin, index, members, marker),
        Selection::At {
            from,
            target,
            selector,
            need,
        } => {
            let current = points(*from);
            let targets = points(*target);
            let at = format_ident!("_at_{}", members.len() + 1);
            let target_kind = &model.nodes[*target].view.kind;
            let locator = locator_label(selector);
            let selector = selector_name(model, selector);
            let inside = select(model, need, *target, &at, members, marker);
            let guards = if need.is_exclusive() {
                members.iter().map(|(kind, member)| quote! {
                    assert_eq!(#targets[#at].1[#kind], #member,
                        "{} in plan `{}` for kind `{}` left an Under member's subtree",
                        #locator, ::core::any::type_name::<#marker>(), ::core::any::type_name::<#target_kind>(),
                    );
                }).collect::<Vec<_>>()
            } else {
                Vec::new()
            };
            quote! {{
                let address = #selector(&root, #current[#index].0.route());
                let #at = #DriverCrate::driver::expect_live_plan::<#target_kind, #marker, _>(
                    #targets.iter().position(|point| point.0 == address), #locator
                );
                #(#guards)*
                #inside
            }}
        }
        Selection::Under {
            anchor,
            member,
            need,
            ..
        } => {
            let members_rows = points(*member);
            let selected = format_ident!("_member_{}", members.len());
            let mut nested = members.to_vec();
            nested.push((*member, selected.clone()));
            let inside = select(model, need, *member, &selected, &nested, marker);
            let mut keys = quote!(#DriverCrate::nitori_hetero::list::List0);
            let mut path = quote!(#DriverCrate::need::Here);
            for child in model.chain(*member).take_while(|index| index != anchor) {
                let parent = model.nodes[child].parent.expect("route has an edge");
                let storage = edge_storage(model, parent, child);
                path = quote!(#DriverCrate::need::Below<#storage, #path>);
                let rows = points(child);
                keys = quote!(<#path>::prepend_key(&#rows[point.1[#child]].2, #keys));
            }
            let own = if within(model, origin, *member) {
                quote!(#current[#index].1[#member] == #selected)
            } else if within(model, *member, origin) {
                quote!(point.1[#origin] == #index)
            } else {
                quote!(false)
            };
            quote! {{
                let anchor = #current[#index].1[#anchor];
                let mut result = #DriverCrate::driver::ProjectionVec::new();
                for (#selected, point) in #members_rows.iter().enumerate() {
                    if point.1[#anchor] == anchor {
                        result.push((#keys, #inside, #own));
                    }
                }
                result
            }}
        }
    }
}

fn materialize(
    model: &Model<'_>,
    need: &Selection<'_>,
    index: &Ident,
    marker: &TokenStream,
) -> TokenStream {
    match need {
        Selection::Component(column, mode) => {
            let name = column_name(*column, "field");
            match mode {
                Borrow::Shared => quote!(#name[#index]),
                Borrow::Exclusive => {
                    let kind = &model.nodes[column.kind].view.kind;
                    let component = model.nodes[column.kind].components[column.slot].ty;
                    quote!(#DriverCrate::driver::expect_live_plan::<#kind, #marker, _>(
                        #name[#index].take(), ::core::concat!("exclusive projection of `", ::core::stringify!(#component), "`")
                    ))
                }
            }
        }
        Selection::Waker(column) => {
            let name = column_name(*column, "waker");
            quote!(#name[#index])
        }
        Selection::Key(kind, key) => {
            let name = points(*kind);
            quote!({
                let key: #key = ::core::clone::Clone::clone(&#name[#index].2);
                key
            })
        }
        Selection::Address(kind) => {
            let name = points(*kind);
            quote!(::core::clone::Clone::clone(&#name[#index].0))
        }
        Selection::Requests(kind) => {
            let cx = kind_context(*kind);
            quote!(#cx.requests)
        }
        Selection::Clock(clock) => lent_clock(clock),
        Selection::Wakes(priority) => wake_box(priority),
        Selection::EmptyContribution(value) => value.clone(),
        Selection::List(items) => {
            let fields = (0..items.len())
                .map(|i| format_ident!("_field_{i}"))
                .collect::<Vec<_>>();
            let values = items
                .iter()
                .zip(&fields)
                .map(|(item, field)| materialize(model, item, field, marker));
            let values = list_value(values);
            quote!({
                let (#(#fields,)*) = #index;
                #values
            })
        }
        Selection::At { need, .. } => materialize(model, need, index, marker),
        Selection::Capability { ty, need } => {
            assemble(model, ty, need, materialize(model, need, index, marker))
        }
        Selection::Under {
            anchor,
            member,
            need,
            ..
        } => {
            let path = member_route(model, *anchor, *member);
            let selected = format_ident!("_member");
            let output = materialize(model, need, &selected, marker);
            quote!(<#path as #DriverCrate::need::MemberRoute>::collect(
                #index.into_iter().map(|(keys, #selected, own)| (keys, #output, own))
            ))
        }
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
