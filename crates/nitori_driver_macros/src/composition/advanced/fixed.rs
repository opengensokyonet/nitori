//! Borrow projections whose member paths cannot visit a second instance of a kind.

use std::collections::BTreeSet;

use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};

use super::{
    Model,
    emit::{
        assemble, children, column_name, edge_storage, kind_context, lent_clock, locator_label,
        member_route, wake_box,
    },
    resolve::{Borrow, Column, Plan, Selection},
    selector_name, sequence,
};

pub(super) fn projection(
    model: &Model<'_>,
    origin: usize,
    plan: &Plan<'_>,
    state: Option<Column>,
) -> Option<(TokenStream, TokenStream)> {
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
    let initial =
        quote!(let address = ::nitori_driver::structure::resolve_node(&root, at.route())?;);
    let (path_origin, locate) = if locators.iter().all(|(target, _)| *target == 0) {
        // A root selector cannot introduce a second instance of a kind.
        let check = locators
            .iter()
            .map(|&(target, locator)| locator_address(model, target, locator));
        (
            origin,
            quote! {
                #initial
                #(let _ = { #check };)*
            },
        )
    } else if let [(target, locator)] = locators.as_slice()
        && state.is_none_or(|state| state.kind == 0)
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
        let check = locator_address(model, *target, locator);
        (
            *target,
            quote! {
                ::nitori_driver::structure::resolve_node(&root, at.route())?;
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
    let keyed = routes.into_iter().map(|(anchor, member)| {
        let route = member_route(model, anchor, member);
        quote!(<#route as ::nitori_driver::need::MemberRoute>::HAS_KEYS)
    });
    let steps = model.chain(path_origin).collect::<Vec<_>>();
    let read_keys = steps.iter().any(|kind| keys.contains(kind));
    let read_route = read_keys.then(|| quote!(let _route = at.route();));
    let steps = steps.windows(2).rev().map(|edge| {
        let (child, parent) = (edge[0], edge[1]);
        let handle = handle(child);
        let parent_kind = &model.nodes[parent].view.kind;
        let child_kind = &model.nodes[child].view.kind;
        let key = key_binding(child);
        let read_key = read_keys.then(|| quote! {
            let step = ::nitori_driver::driver::child_key_step::<#parent_kind, #child_kind, _>(_route)?;
            let #key = Some(step.key);
            let _route = step.below;
        });
        quote! {
            let (#handle, address) = ::nitori_driver::driver::child_address::<#parent_kind, #child_kind, _>(&address)?;
            #read_key
        }
    });
    let row = rows(model, plan, 0, path_origin, &kinds, &keys);
    let q = &model.composition.name;
    let contexts = model.nodes.iter().enumerate().map(|(i, node)| {
        let kind = &node.view.kind;
        let var = kind_context(i);
        quote!(let #var = ::nitori_driver::driver::kind_operation_context::<#q, #kind, _>(&_contexts);)
    });
    let values = plan.needs.iter().map(|need| materialize(model, need));
    let values = quote!(::nitori_driver::need::LoanValues::into_view(
        ::nitori_driver::nitori_hetero::list![#(#values),*]
    ));
    let result = if let Some(state) = state {
        let field = column_name(state, "field");
        quote!(::nitori_driver::component::ComponentView { state: #field.take()?, needs: #values })
    } else {
        values
    };
    let body = quote! {
        #locate
        #read_route
        #(#steps)*
        let _ = address;
        let _node_0 = Some(root.into_parts());
        #row
        let _contexts = ::nitori_driver::driver::operation_context::<#q>(context);
        #(#contexts)*
        Some(#result)
    };
    Some((quote!(false #(|| #keyed)*), body))
}

fn locator_address(model: &Model<'_>, target: usize, locator: &super::Locator) -> TokenStream {
    let label = locator_label(locator);
    let selector = selector_name(model, locator);
    let kind = &model.nodes[target].view.kind;
    quote! {
        let selected = #selector(&root, at.route());
        let selected_address = ::nitori_driver::driver::expect_live_plan::<#kind, __NitoriPlan, _>(
            ::nitori_driver::structure::resolve_node(&root, selected.route()), #label
        );
        (selected, selected_address)
    }
}

fn leaves_at_lend_point<'s, 'a>(selection: &'s Selection<'a>, leaves: &mut Vec<&'s Selection<'a>>) {
    if let Selection::List(items) = selection {
        for item in items {
            leaves_at_lend_point(item, leaves);
        }
    } else {
        leaves.push(selection);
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
            let slot = column.slot;
            quote!(let #name = ::nitori_driver::driver::waker_source(&_row).component_at(#slot);)
        })
        .collect::<Vec<_>>();
    let descendants = children(model, kind)
        .filter(|child| kinds.contains(child))
        .collect::<Vec<_>>();
    let stores = descendants
        .iter()
        .map(|index| format_ident!("_store_{index}"))
        .collect::<Vec<_>>();
    let q = &model.composition.name;
    let types = descendants.iter().map(|&child| {
        let ty = &model.nodes[child].view.kind;
        let storage = edge_storage(model, kind, child);
        quote!(::nitori_driver::structure::ChildMut<'_, #storage, #ty, ::nitori_driver::call::PartsOf<#q>>)
    });
    for (&child, store) in descendants.iter().zip(&stores) {
        let next = node(child);
        if model.chain(origin).any(|on_path| child == on_path) {
            let handle = handle(child);
            bindings.push(quote!(#next));
            values.push((quote!(#store.get_mut(#handle)), quote!(None)));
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
            let stores: ::nitori_driver::nitori_hetero::List![#(#types),*] =
                ::nitori_driver::nitori_hetero::list::Sculpt::sculpt(_row.children.into_mut()).selected;
            let ::nitori_driver::nitori_hetero::list_pat![#(#stores),*] = stores;
        }
    };
    let (values, empty): (Vec<_>, Vec<_>) = values.into_iter().unzip();
    let rest = descendants
        .into_iter()
        .map(|child| rows(model, plan, child, origin, kinds, keys));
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
        Selection::At { need, .. } => materialize(model, need),
        Selection::Capability { ty, need } => assemble(model, ty, need, materialize(model, need)),
        Selection::Requests(kind) => {
            let cx = kind_context(*kind);
            quote!(#cx.requests)
        }
        Selection::Clock(clock) => lent_clock(clock),
        Selection::Wakes(priority) => wake_box(priority),
        Selection::List(items) => {
            let values = items.iter().map(|item| materialize(model, item));
            quote!(::nitori_driver::nitori_hetero::list![#(#values),*])
        }
        Selection::Under {
            anchor,
            member,
            need,
            ..
        } => {
            let route = member_route(model, *anchor, *member);
            let exists = present(*member);
            let value = materialize(model, need);
            quote!({
                let value = if #exists { Some(#value) } else { None };
                <#route as ::nitori_driver::need::MemberRoute>::from_single(value)
            })
        }
    }
}
