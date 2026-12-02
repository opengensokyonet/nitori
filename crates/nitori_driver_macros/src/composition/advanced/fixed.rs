//! Borrow projections whose member paths cannot visit a second instance of a kind.

use std::collections::BTreeSet;

use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};

use super::{
    Model,
    emit::{children, column_name, edge_storage, kind_context, lent_clock, member_route, wake_box},
    resolve::{Borrow, Column, Plan, Selection},
};

pub(super) fn projection(
    model: &Model<'_>,
    origin: usize,
    plan: &Plan<'_>,
    state: Option<Column>,
) -> Option<(TokenStream, TokenStream)> {
    let mut routes = BTreeSet::new();
    if !plan
        .needs
        .iter()
        .all(|selection| fixed(selection, &mut routes))
        || routes.is_empty()
    {
        return None;
    }

    let mut kinds: BTreeSet<_> = model.chain(origin).collect();
    for &(anchor, member) in &routes {
        kinds.extend(model.chain(member).take_while(|&kind| kind != anchor));
        kinds.insert(anchor);
    }
    let keyed = routes.into_iter().map(|(anchor, member)| {
        let route = member_route(model, anchor, member);
        quote!(<#route as ::nitori_driver::need::MemberRoute>::HAS_KEYS)
    });
    let steps = model.chain(origin).collect::<Vec<_>>();
    let steps = steps.windows(2).rev().map(|edge| {
        let (child, parent) = (edge[0], edge[1]);
        let handle = handle(child);
        let parent_kind = &model.nodes[parent].view.kind;
        let child_kind = &model.nodes[child].view.kind;
        quote! {
            let (#handle, address) = ::nitori_driver::driver::child_address::<#parent_kind, #child_kind, _>(&address)?;
        }
    });
    let row = rows(model, plan, 0, origin, &kinds);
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
        let address = ::nitori_driver::structure::resolve_node(&root, at.route())?;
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

fn fixed(selection: &Selection<'_>, routes: &mut BTreeSet<(usize, usize)>) -> bool {
    match selection {
        Selection::At { .. } | Selection::Key(..) | Selection::Address(_) => false,
        Selection::Under {
            anchor,
            member,
            need,
            ..
        } => {
            routes.insert((*anchor, *member));
            fixed(need, routes)
        }
        Selection::List(items) => items.iter().all(|item| fixed(item, routes)),
        _ => true,
    }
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
                values.push(quote!(Some(&_row.data.#field)));
            }
            Borrow::Exclusive => {
                bindings.push(quote!(mut #name));
                values.push(quote!(Some(&mut _row.data.#field)));
            }
        }
    }
    let wakers = plan.wakers.iter().filter(|column| column.kind == kind).map(|&column| {
        let component = &model.nodes[kind].components[column.slot];
        let field = &component.field;
        let ty = component.ty;
        let name = column_name(column, "waker");
        bindings.push(quote!(#name));
        values.push(quote!(Some(#name)));
        quote!(let #name = ::nitori_driver::driver::waker_source(&_row).component::<#ty>(&_row.data.#field);)
    }).collect::<Vec<_>>();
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
        bindings.push(quote!(#next));
        if model.chain(origin).any(|on_path| child == on_path) {
            let handle = handle(child);
            values.push(quote!(#store.get_mut(#handle)));
        } else {
            values.push(quote!(#store.iter_mut().next().map(|(_, node)| node)));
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
    let empty = values.iter().map(|_| quote!(None));
    let rest = descendants
        .into_iter()
        .map(|child| rows(model, plan, child, origin, kinds));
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
        _ => unreachable!("the fixed projection only emits fixed selections"),
    }
}
