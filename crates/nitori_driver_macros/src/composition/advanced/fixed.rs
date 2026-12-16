//! Lend rows fixed by the lend point's address or by optional child stores.
//! Every row and child store is split just once, even when several needs
//! share the same path or select members at different depths.

use crate::composition::driver_crate::DriverCrate;

use std::collections::BTreeSet;

use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};

use super::{
    Model,
    emit::{
        children, column_name, deferring, edge_storage, emit_contexts, kind_context, lent_clock,
        needed_contexts, wake_box, waker,
    },
    resolve::{Borrow, Plan, Selection},
};
use crate::composition::list_value;

/// Ordinary flat needs follow the lend point's route by key. A constructor
/// can also select an `Under` whose entire route is proved optional.
pub(super) fn projection(model: &Model<'_>, origin: usize, plan: &Plan<'_>) -> TokenStream {
    let mut keys = BTreeSet::new();
    let mut kinds: BTreeSet<_> = model.chain(origin).collect();
    for selection in &plan.needs {
        collect_keys(selection, &mut keys);
        if let Selection::Under { member, .. } = selection {
            kinds.extend(model.chain(*member));
        }
    }
    // Along a single known path the route's keys suffice to borrow the rows.
    let steps = model.chain(origin).collect::<Vec<_>>();
    let steps = steps.windows(2).rev().map(|edge| {
        let (child, parent) = (edge[0], edge[1]);
        let parent_kind = &model.nodes[parent].view.kind;
        let child_kind = &model.nodes[child].view.kind;
        let key = lookup_key(child);
        quote! {
            let step = #DriverCrate::driver::child_key_step::<#parent_kind, #child_kind, _>(_route)?;
            let #key = step.key;
            let _route = step.below;
        }
    });
    let present = present(origin);
    let row = rows(model, plan, 0, origin, &kinds, &keys);
    let contexts = emit_contexts(model, &needed_contexts(&plan.needs));
    let values = list_value(plan.needs.iter().map(|need| materialize(model, need)));
    let values = quote!(#DriverCrate::need::LoanValues::into_view(#values));
    quote! {
        let _route = at.route();
        #(#steps)*
        let _node_0 = Some(root.into_parts());
        #row
        if !#present || ::core::option::Option::is_some(&_route.below_here()) { return None; }
        #contexts
        Some(#values)
    }
}

fn collect_keys(selection: &Selection<'_>, keys: &mut BTreeSet<usize>) {
    match selection {
        Selection::List(items) => {
            for item in items {
                collect_keys(item, keys);
            }
        }
        Selection::Contribution { need, .. } => collect_keys(need, keys),
        Selection::Key(kind, _) => {
            keys.insert(*kind);
        }
        _ => {}
    }
}

fn defer_source(kind: usize) -> Ident {
    format_ident!("_defer_source_{kind}")
}

fn key_binding(kind: usize) -> Ident {
    format_ident!("_key_{kind}")
}

fn lookup_key(kind: usize) -> Ident {
    format_ident!("_lookup_key_{kind}")
}

fn node(kind: usize) -> Ident {
    format_ident!("_node_{kind}")
}

fn present(kind: usize) -> Ident {
    format_ident!("_present_{kind}")
}

fn rows(
    model: &Model<'_>,
    plan: &Plan<'_>,
    kind: usize,
    origin: usize,
    kinds: &BTreeSet<usize>,
    keys: &BTreeSet<usize>,
) -> TokenStream {
    let current = node(kind);
    let exists = present(kind);
    let mut bindings = Vec::new();
    let mut values = Vec::new();
    for (&column, &borrow) in plan.fields.iter().filter(|(column, _)| column.kind == kind) {
        let field = &model.nodes[kind].components[column.slot].field;
        let name = column_name(column, "field");
        match borrow {
            Borrow::Shared => {
                bindings.push(quote!(#name));
                values.push((quote!(Some(&_row.data.#field)), quote!(None)));
            }
            Borrow::Exclusive => {
                bindings.push(quote!(mut #name));
                values.push((quote!(Some(&mut _row.data.#field)), quote!(None)));
            }
        }
    }
    let wakers = plan
        .wakers
        .iter()
        .filter(|column| column.kind == kind)
        .map(|&column| {
            let name = column_name(column, "waker");
            bindings.push(quote!(#name));
            values.push((quote!(Some(#name)), quote!(None)));
            let value = waker(column.slot, &format_ident!("_row"));
            quote!(let #name = #value;)
        })
        .collect::<Vec<_>>();
    let defers = plan
        .defers
        .contains(&kind)
        .then(|| {
            let name = defer_source(kind);
            bindings.push(quote!(#name));
            values.push((quote!(Some(#name)), quote!(None)));
            quote!(let #name = #DriverCrate::driver::waker_source(&_row);)
        })
        .into_iter()
        .collect::<Vec<_>>();
    let descendants = children(model, kind)
        .filter(|child| kinds.contains(child))
        .collect::<Vec<_>>();
    let stores = descendants
        .iter()
        .map(|index| format_ident!("_store_{index}"))
        .collect::<Vec<_>>();
    let q = &model.composition.target;
    let types = descendants.iter().map(|&child| {
        let ty = &model.nodes[child].view.kind;
        let storage = edge_storage(model, kind, child);
        quote!(#DriverCrate::structure::ChildMut<'_, #storage, #ty, #DriverCrate::call::PartsOf<#q>>)
    });
    for (&child, store) in descendants.iter().zip(&stores) {
        let next = node(child);
        if model.chain(origin).any(|on_path| child == on_path) {
            // An equal key in the route can differ from the stored key.
            // Keep the stored key when the loan exposes it to its caller.
            if keys.contains(&child) {
                let key = key_binding(child);
                let lookup = lookup_key(child);
                bindings.push(quote!((#key, #next)));
                values.push((
                    quote!(#store.iter_mut().find(|(key, _)| *key == #lookup)
                        .map_or((None, None), |(key, node)| (Some(key), Some(node)))),
                    quote!((None, None)),
                ));
                continue;
            }
            let key = lookup_key(child);
            bindings.push(quote!(#next));
            values.push((quote!(#store.get_key_mut(#key)), quote!(None)));
        } else if keys.contains(&child) {
            let key = key_binding(child);
            bindings.push(quote!((#key, #next)));
            values.push((
                quote!(#store.iter_mut().next().map_or((None, None), |(key, node)| (Some(key), Some(node)))),
                quote!((None, None)),
            ));
        } else {
            bindings.push(quote!(#next));
            values.push((
                quote!(#store.iter_mut().next().map(|(_, node)| node)),
                quote!(None),
            ));
        }
    }
    if bindings.is_empty() {
        return quote!(let #exists = ::core::option::Option::is_some(&#current););
    }
    let split = if stores.is_empty() {
        TokenStream::new()
    } else {
        quote! {
            let stores: #DriverCrate::nitori_hetero::List![#(#types),*] =
                #DriverCrate::nitori_hetero::list::Sculpt::sculpt(_row.children.into_mut()).selected;
            let #DriverCrate::nitori_hetero::list_pat![#(#stores),*] = stores;
        }
    };
    let (values, empty): (Vec<_>, Vec<_>) = values.into_iter().unzip();
    let rest = descendants
        .into_iter()
        .map(|child| rows(model, plan, child, origin, kinds, keys));
    quote! {
        let #exists = ::core::option::Option::is_some(&#current);
        let (#(#bindings,)*) = if let Some(_row) = #current {
            #(#wakers)*
            #(#defers)*
            #split
            (#(#values,)*)
        } else {
            (#(#empty,)*)
        };
        #(#rest)*
    }
}

fn materialize(model: &Model<'_>, need: &Selection<'_>) -> TokenStream {
    match need {
        Selection::Component(column, mode) => {
            let name = column_name(*column, "field");
            match mode {
                Borrow::Shared => quote!(#name?),
                Borrow::Exclusive => quote!(#name.take()?),
            }
        }
        Selection::Waker(column) => {
            let name = column_name(*column, "waker");
            quote!(#name?)
        }
        Selection::Key(kind, ty) => {
            let key = key_binding(*kind);
            quote!({
                let key: #ty = ::core::clone::Clone::clone(#key?);
                key
            })
        }
        Selection::Requests(kind) => {
            let cx = kind_context(*kind);
            quote!(#cx.requests)
        }
        Selection::Clock(clock) => lent_clock(clock),
        Selection::Wakes(priority) => wake_box(priority),
        Selection::Defer {
            kind,
            point,
            runner,
        } => {
            let source = defer_source(*kind);
            deferring(model, point, runner, &quote!(#source?))
        }
        Selection::EmptyContribution(value) => value.clone(),
        Selection::List(items) => list_value(items.iter().map(|item| materialize(model, item))),
        Selection::Contribution { need, .. } => materialize(model, need),
        Selection::NewKey => quote!(::core::clone::Clone::clone(new_key)),
        Selection::Under {
            anchor,
            member,
            need,
        } => {
            let path = super::emit::member_route(model, *anchor, *member);
            let exists = present(*member);
            let value = materialize(model, need);
            quote!(<#path as #DriverCrate::need::MemberRoute>::from_single(
                if #exists { Some(#value) } else { None }
            ))
        }
        Selection::Address(_) | Selection::At { .. } | Selection::Capability { .. } => {
            unreachable!("fixed projections use no selectors, addresses or capabilities")
        }
    }
}
