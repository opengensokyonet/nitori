//! Borrow projections whose member paths cannot visit a second instance of a kind.

use crate::composition::driver_crate::DriverCrate;

use std::collections::BTreeSet;

use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};

use super::{
    Model,
    emit::{
        assemble, children, column_name, edge_storage, emit_contexts, kind_context, lent_clock,
        locator_label, member_route, needed_contexts, wake_box, waker,
    },
    resolve::{Borrow, Plan, Selection},
    selector_name, sequence,
};
use crate::composition::list_value;

pub(super) fn projection(
    model: &Model<'_>,
    origin: usize,
    plan: &Plan<'_>,
    marker: &TokenStream,
) -> Option<(Option<TokenStream>, TokenStream)> {
    let mut leaves = Vec::new();
    for selection in &plan.needs {
        leaves_at_lend_point(selection, &mut leaves);
    }
    let locators = leaves
        .iter()
        .filter_map(|selection| match selection {
            Selection::At {
                target, selector, ..
            } => Some((*target, *selector)),
            _ => None,
        })
        .collect::<Vec<_>>();
    let initial = quote!(let address = #DriverCrate::structure::resolve_node(&root, at.route())?;);
    let (path_origin, locate) = if locators.iter().all(|(target, _)| *target == 0) {
        // A root selector cannot introduce a second instance of a kind.
        let check = locators
            .iter()
            .map(|&(target, locator)| locator_address(model, target, locator, marker));
        (
            origin,
            quote! {
                #initial
                #(let _ = { #check };)*
            },
        )
    } else if let [(target, locator)] = locators.as_slice()
        && leaves.iter().all(|need| match need {
            Selection::At { .. }
            | Selection::Requests(_)
            | Selection::Clock(_)
            | Selection::Wakes(_)
            | Selection::Address(0) => true,
            Selection::Component(column, _) | Selection::Waker(column) => column.kind == 0,
            _ => false,
        })
    {
        // All fields are borrowed relative to the one selected path.
        let check = locator_address(model, *target, locator, marker);
        (
            *target,
            quote! {
                #DriverCrate::structure::resolve_node(&root, at.route())?;
                let (selected, address) = { #check };
                let at = &selected;
            },
        )
    } else {
        return None;
    };

    let mut routes = BTreeSet::new();
    let mut keys = BTreeSet::new();
    for selection in leaves {
        let need = match selection {
            Selection::At { need, .. } => need,
            other => other,
        };
        if !fixed(model, need, &mut routes, &mut keys) {
            return None;
        }
    }
    let mut kinds: BTreeSet<_> = model.chain(path_origin).collect();
    for &(anchor, member) in &routes {
        kinds.extend(model.chain(member).take_while(|&kind| kind != anchor));
        kinds.insert(anchor);
    }
    let keyed = routes.iter().map(|&(anchor, member)| {
        let route = member_route(model, anchor, member);
        quote!(<#route as #DriverCrate::need::MemberRoute>::HAS_KEYS)
    });
    let singleton = locators.is_empty() && !routes.is_empty();
    let (always_fits, guard) = if routes.is_empty() {
        (true, quote!(true))
    } else if singleton {
        for &(anchor, member) in &routes {
            keys.extend(model.chain(member).take_while(|&kind| kind != anchor));
        }
        let check = single_rows(model, 0, &kinds);
        if check.is_empty() {
            (true, quote!(true))
        } else {
            (
                false,
                quote!('nitori_single_rows: { let _node = &root; #check true }),
            )
        }
    } else {
        (false, quote!(false))
    };
    // Along a single known path the route's keys suffice to borrow the rows.
    // Other plans still use the resolved handles when selecting their origin.
    let by_key = locators.is_empty();
    let locate = if by_key { TokenStream::new() } else { locate };
    let steps = model.chain(path_origin).collect::<Vec<_>>();
    let read_keys = by_key || steps.iter().any(|kind| keys.contains(kind));
    let read_route = read_keys.then(|| quote!(let _route = at.route();));
    let steps = steps.windows(2).rev().map(|edge| {
        let (child, parent) = (edge[0], edge[1]);
        let handle = handle(child);
        let parent_kind = &model.nodes[parent].view.kind;
        let child_kind = &model.nodes[child].view.kind;
        let key = lookup_key(child);
        let read_key = read_keys.then(|| quote! {
            let step = #DriverCrate::driver::child_key_step::<#parent_kind, #child_kind, _>(_route)?;
            let #key = step.key;
            let _route = step.below;
        });
        let read_handle = (!by_key).then(|| quote!(
            let (#handle, address) = #DriverCrate::driver::child_address::<#parent_kind, #child_kind, _>(&address)?;
        ));
        quote!(#read_handle #read_key)
    });
    let check_address = if by_key {
        let present = present(origin);
        quote!(if !#present || _route.below_here().is_some() { return None; })
    } else {
        quote!(let _ = address;)
    };
    let row = rows(model, plan, 0, path_origin, &kinds, &keys, by_key);
    let contexts = emit_contexts(model, &needed_contexts(&plan.needs));
    let values = plan
        .needs
        .iter()
        .map(|need| materialize(model, need, origin, singleton));
    let values = list_value(values);
    let values = quote!(#DriverCrate::need::LoanValues::into_view(#values));
    let body = quote! {
        #locate
        #read_route
        #(#steps)*
        let _node_0 = Some(root.into_parts());
        #row
        #check_address
        #contexts
        Some(#values)
    };
    let fits = (!always_fits).then(|| quote!(!(false #(|| #keyed)*) || #guard));
    Some((fits, body))
}

fn single_rows(model: &Model<'_>, kind: usize, kinds: &BTreeSet<usize>) -> TokenStream {
    let parent = &model.nodes[kind].view.kind;
    let guards = children(model, kind).filter(|child| kinds.contains(child)).map(|child| {
        let ty = &model.nodes[child].view.kind;
        let rest = single_rows(model, child, kinds);
        quote! {
            let mut _children = #DriverCrate::driver::child_storage_ref::<#parent, #ty, _, _>(_node).iter();
            if let Some((_, _node)) = _children.next() {
                if _children.next().is_some() {
                    break 'nitori_single_rows false;
                }
                #rest
            }
        }
    });
    quote!(#(#guards)*)
}

fn locator_address(
    model: &Model<'_>,
    target: usize,
    locator: &super::Locator,
    marker: &TokenStream,
) -> TokenStream {
    let label = locator_label(locator);
    let selector = selector_name(model, locator);
    let kind = &model.nodes[target].view.kind;
    quote! {
        let selected = #selector(&root, at.route());
        let selected_address = #DriverCrate::driver::expect_live_plan::<#kind, #marker, _>(
            #DriverCrate::structure::resolve_node(&root, selected.route()), #label
        );
        (selected, selected_address)
    }
}

fn leaves_at_lend_point<'s, 'a>(selection: &'s Selection<'a>, leaves: &mut Vec<&'s Selection<'a>>) {
    match selection {
        Selection::List(items) => {
            for item in items {
                leaves_at_lend_point(item, leaves);
            }
        }
        Selection::EmptyContribution(_) => {}
        _ => leaves.push(selection),
    }
}

fn fixed(
    model: &Model<'_>,
    selection: &Selection<'_>,
    routes: &mut BTreeSet<(usize, usize)>,
    keys: &mut BTreeSet<usize>,
) -> bool {
    match selection {
        Selection::At { .. } => false,
        Selection::Capability { need, .. } => fixed(model, need, routes, keys),
        Selection::Key(kind, _) => {
            keys.insert(*kind);
            true
        }
        Selection::Address(kind) => {
            keys.extend(model.chain(*kind).filter(|kind| *kind != 0));
            true
        }
        Selection::Under {
            anchor,
            member,
            need,
            ..
        } => {
            routes.insert((*anchor, *member));
            fixed(model, need, routes, keys)
        }
        Selection::List(items) => items.iter().all(|item| fixed(model, item, routes, keys)),
        _ => true,
    }
}

fn key_binding(kind: usize) -> Ident {
    format_ident!("_key_{kind}")
}

fn lookup_key(kind: usize) -> Ident {
    format_ident!("_lookup_key_{kind}")
}

fn handle(kind: usize) -> Ident {
    format_ident!("_handle_{kind}")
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
    by_key: bool,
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
            let borrow = if by_key {
                let key = lookup_key(child);
                quote!(#store.get_key_mut(#key))
            } else {
                let handle = handle(child);
                quote!(#store.get_mut(#handle))
            };
            bindings.push(quote!(#next));
            values.push((borrow, quote!(None)));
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
        return quote!(let #exists = #current.is_some(););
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
        .map(|child| rows(model, plan, child, origin, kinds, keys, by_key));
    quote! {
        let #exists = #current.is_some();
        let (#(#bindings,)*) = if let Some(_row) = #current {
            #(#wakers)*
            #split
            (#(#values,)*)
        } else {
            (#(#empty,)*)
        };
        #(#rest)*
    }
}

fn materialize(
    model: &Model<'_>,
    need: &Selection<'_>,
    origin: usize,
    singleton: bool,
) -> TokenStream {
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
        Selection::Address(kind) => {
            let keys = model
                .chain(*kind)
                .rev()
                .skip(1)
                .map(key_binding)
                .collect::<Vec<_>>();
            let address = sequence::address(model, *kind, &keys);
            quote!({
                #(let #keys = #keys?;)*
                #address
            })
        }
        Selection::At { need, .. } => materialize(model, need, origin, singleton),
        Selection::Capability { ty, need } => {
            assemble(model, ty, need, materialize(model, need, origin, singleton))
        }
        Selection::Requests(kind) => {
            let cx = kind_context(*kind);
            quote!(#cx.requests)
        }
        Selection::Clock(clock) => lent_clock(clock),
        Selection::Wakes(priority) => wake_box(priority),
        Selection::EmptyContribution(value) => value.clone(),
        Selection::List(items) => {
            let values = items
                .iter()
                .map(|item| materialize(model, item, origin, singleton));
            list_value(values)
        }
        Selection::Under {
            anchor,
            member,
            need,
            ..
        } => {
            let route = member_route(model, *anchor, *member);
            let exists = present(*member);
            let value = materialize(model, need, *member, singleton);
            if singleton {
                let mut keys = quote!(#DriverCrate::nitori_hetero::list::List0);
                let mut path = quote!(#DriverCrate::need::Here);
                for child in model.chain(*member).take_while(|child| child != anchor) {
                    let parent = model.nodes[child].parent.expect("route has an edge");
                    let storage = edge_storage(model, parent, child);
                    path = quote!(#DriverCrate::need::Below<#storage, #path>);
                    let key = key_binding(child);
                    keys = quote!(<#path>::prepend_key(#key?, #keys));
                }
                let own = super::resolve::within(model, origin, *member)
                    || super::resolve::within(model, *member, origin);
                return quote!({
                    let member = if #exists { Some((#keys, #value, #own)) } else { None };
                    <#route as #DriverCrate::need::MemberRoute>::collect(member)
                });
            }
            quote!({
                let value = if #exists { Some(#value) } else { None };
                <#route as #DriverCrate::need::MemberRoute>::from_single(value)
            })
        }
    }
}
