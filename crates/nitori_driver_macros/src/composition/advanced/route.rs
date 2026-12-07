//! Project tree needs that contain an `Under` through the driver's generic
//! route walker instead of generating the traversal.
//!
//! The generated code gives the walker route types (`Stop` and `Down` in
//! `nitori_driver::driver::route_walk`) and, for each member, a closure that
//! takes the member's fields. Walking, locating nodes and building addresses
//! are generic code in the driver crate.
//!
//! Shared plans borrow the root node once and descend to each place. Plans
//! with an exclusive borrow first compute the owned values (keys, wakers,
//! At selections) with short shared borrows, then descend along the lend
//! point's route once, splitting each row from its child stores and walking
//! the members of each Under from its anchor's store.
//!
//! [`projection`] returns nothing for a plan it does not cover; the caller
//! then uses the fixed and emitted projections.

mod exclusive;
mod shared;

use crate::composition::driver_crate::DriverCrate;

use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};

use super::{
    Model,
    emit::{kind_context, lent_clock, wake_box},
    resolve::{Column, Plan, Selection},
};

fn has_under(selection: &Selection<'_>) -> bool {
    match selection {
        Selection::Under { .. } => true,
        Selection::At { need, .. } | Selection::Capability { need, .. } => has_under(need),
        Selection::List(items) => items.iter().any(has_under),
        _ => false,
    }
}

/// The projection body, when the plan has an `Under` and is covered.
pub(super) fn projection(
    model: &Model<'_>,
    origin: usize,
    plan: &Plan<'_>,
    marker: &TokenStream,
) -> Option<TokenStream> {
    if !plan.needs.iter().any(has_under) {
        return None;
    }
    let common = Common {
        model,
        marker,
        reasons: Vec::new(),
        fresh: 0,
    };
    let (body, reasons) = if plan.needs.iter().any(Selection::is_exclusive) {
        let mut generator = exclusive::Exclusive::new(common, origin);
        let body = generator.projection(plan);
        (body, generator.c.reasons)
    } else {
        let mut generator = shared::Shared::new(common);
        let body = generator.projection(plan);
        (body, generator.c.reasons)
    };
    reasons.is_empty().then_some(body)
}

fn walk() -> TokenStream {
    quote!(#DriverCrate::driver::route_walk)
}

fn parts(model: &Model<'_>) -> TokenStream {
    let q = &model.composition.target;
    quote!(#DriverCrate::call::PartsOf<#q>)
}

/// The typed route from `from` down to `to`.
fn route_type(model: &Model<'_>, from: usize, to: usize) -> TokenStream {
    let walk = walk();
    let end = &model.nodes[to].view.kind;
    let mut route = quote!(#walk::Stop<#end>);
    let mut child = to;
    while child != from {
        let parent = model.nodes[child]
            .parent
            .expect("a route edge has a parent");
        let parent_kind = &model.nodes[parent].view.kind;
        let child_kind = &model.nodes[child].view.kind;
        route = quote!(#walk::Down<#parent_kind, #child_kind, #route>);
        child = parent;
    }
    route
}

/// Kinds from the root down to `kind`.
fn chain_to(model: &Model<'_>, kind: usize) -> Vec<usize> {
    let mut chain = model.chain(kind).collect::<Vec<_>>();
    chain.reverse();
    chain
}

fn depth(model: &Model<'_>, kind: usize) -> usize {
    model.chain(kind).count() - 1
}

fn field(model: &Model<'_>, column: Column) -> TokenStream {
    let field = &model.nodes[column.kind].components[column.slot].field;
    quote!(#field)
}

fn key_value(key: &TokenStream, ty: &TokenStream) -> TokenStream {
    quote!({
        let key: #ty = ::core::clone::Clone::clone(#key);
        key
    })
}

/// What both generators share.
struct Common<'m, 'a> {
    model: &'m Model<'a>,
    marker: &'m TokenStream,
    /// Why the plan is not covered, one entry for each kind of reason. An
    /// empty list means the generated body is complete.
    reasons: Vec<String>,
    fresh: usize,
}

impl Common<'_, '_> {
    /// Records that the plan is not covered; the value is a placeholder.
    fn refuse(&mut self, reason: &str) -> TokenStream {
        if !self.reasons.iter().any(|known| known == reason) {
            self.reasons.push(reason.to_owned());
        }
        quote!(())
    }

    fn fresh(&mut self, prefix: &str) -> Ident {
        self.fresh += 1;
        format_ident!("_{prefix}_{}", self.fresh)
    }

    /// The node of `kind` on the route of an At selection, which must be
    /// live, as a statement binding its node and key. `_root` is the shared
    /// root node.
    fn locate(
        &mut self,
        selected: &Ident,
        kind: usize,
        label: &TokenStream,
    ) -> (Ident, Ident, TokenStream) {
        let (node, key) = (self.fresh("node"), self.fresh("key"));
        let statement = self.locate_as(&node, &key, selected, kind, label);
        (node, key, statement)
    }

    fn locate_as(
        &self,
        node: &Ident,
        key: &Ident,
        selected: &Ident,
        kind: usize,
        label: &TokenStream,
    ) -> TokenStream {
        let walk = walk();
        let route = route_type(self.model, 0, kind);
        let parts = parts(self.model);
        let marker = self.marker;
        quote! {
            let (#node, #key) = #walk::locate_ref::<#route, #parts, #marker, _>(_root, &#selected, #label);
        }
    }

    /// The value of a need that reads no node: a context of the operation.
    fn context(&mut self, selection: &Selection<'_>) -> Option<TokenStream> {
        Some(match selection {
            Selection::Requests(kind) => {
                let cx = kind_context(*kind);
                quote!(#cx.requests)
            }
            Selection::Clock(clock) => lent_clock(clock),
            Selection::Wakes(priority) => wake_box(priority),
            Selection::EmptyContribution(value) => value.clone(),
            _ => return None,
        })
    }
}
