//! Project tree needs through the driver's generic route walker instead of
//! generating the traversal.
//!
//! The generated code gives the walker route types (`Stop` and `Down` in
//! `nitori_driver::driver::route_walk`) and, for each member, a closure that
//! takes the member's fields. Walking, locating nodes and building addresses
//! are generic code in the driver crate.
//!
//! Shared plans borrow the root node once and descend to each place. Plans
//! with an exclusive borrow first compute the owned values (keys, wakers,
//! At selections) with short shared borrows, then descend along the lend
//! point's route once (or the route of an At target that has an exclusive
//! borrow), splitting each row from its child stores and walking the members
//! of each Under from its anchor's store. Unders over one store whose routes
//! part below it share one walk up to the parting node and walk the rest of
//! each route from that node's children, and an Under in a member's value
//! that reads the whole tree above the member makes the walk take its members
//! apart first and build the values after it.
//!
//! [`projection`] returns the [`Refusal`]s for a plan it does not cover; the
//! caller turns them into compile errors that say how to change the needs.

mod exclusive;
mod shared;

use crate::composition::driver_crate::DriverCrate;

use std::rc::Rc;

use proc_macro2::{Ident, Span, TokenStream};
use quote::{format_ident, quote, quote_spanned};

use super::{
    Model, Needs, ProjectionScope,
    emit::{kind_context, lent_clock, wake_box},
    resolve::{Column, Plan, Selection},
};

/// The projection body, or why the plan is not covered.
pub(super) fn projection(
    model: &Model<'_>,
    origin: usize,
    plan: &Plan<'_>,
    needs: &Needs,
    marker: &TokenStream,
    scope: ProjectionScope,
) -> Result<TokenStream, Vec<Refused>> {
    // Every route checks the lend point, either explicitly or by descending
    // to it. Short loans must exit only this projection on a missing node.
    let exit = match scope {
        ProjectionScope::Enclosing => None,
        ProjectionScope::ShortLoan => Some(quote_spanned!(Span::mixed_site()=> '__nitori_route)),
    };
    let common = Common {
        exit: exit.as_ref(),
        model,
        marker,
        reasons: Vec::new(),
        need: None,
        source: None,
        fresh: 0,
    };
    let (body, reasons) = if plan.needs.iter().any(Selection::is_exclusive) {
        let mut generator = exclusive::Exclusive::new(common, origin, needs);
        let body = generator.projection(plan);
        (body, generator.c.reasons)
    } else {
        let mut generator = shared::Shared::new(common, origin);
        let body = generator.projection(plan);
        (body, generator.c.reasons)
    };
    if reasons.is_empty() {
        let checks = &plan.checks;
        Ok(match exit {
            None => quote!(#(#checks)* #body),
            Some(label) => quote!(#label: { let context = context; #(#checks)* #body }),
        })
    } else {
        Err(reasons)
    }
}

/// A [`Refusal`] and the top-level need of the plan that causes it, when one
/// does: the need being generated, or the later of the needs that conflict.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct Refused {
    pub(super) reason: Refusal,
    pub(super) need: Option<usize>,
    /// The outermost need expansion (`Cap` or `PartNeeds`) the plan was in
    /// when the refusal was recorded: the one the user wrote in the needs.
    pub(super) source: Option<Rc<Source>>,
}

/// Where the needs a refusal is about come from, when the user did not write
/// them out in the needs themselves.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) enum Source {
    /// The needs of a capability, as spelled in `Cap`.
    Capability(Rc<str>),
    /// The needs of a part's contribution to a family, read through `PartNeeds`.
    Contribution { family: Rc<str>, part: Rc<str> },
}

impl Source {
    /// The needs, as a noun phrase for a message.
    fn describe(&self) -> String {
        match self {
            Self::Capability(name) => format!("the needs of the capability `{name}`"),
            Self::Contribution { family, part } => {
                format!("the needs of the contribution of `{part}` to the family `{family}`")
            }
        }
    }
}

/// Why the generators do not cover a plan. The documentation of each variant
/// gives the internal reason it stands for; [`Refusal::message`] is what the
/// user reads.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Refusal {
    /// "Mut with nested routes": exclusive Unders whose routes part more than
    /// once below a shared node, or beside an Under anchored at that node.
    PartingRoutes,
    /// "Mut with an address below a fork": a member of a parted route needs
    /// its address or an At.
    PartedMemberAddress,
    /// "Under leaf outside its member kind".
    LeafOutsideMember,
    /// "nested At".
    NestedAt,
    /// "nested Under in an At".
    UnderInAtInUnder,
    /// "Mut with Under in At".
    UnderInAtBesideMut,
    /// "nested Under": an Under in a place that takes no Under.
    NestedUnder,
    /// "nested Under anchored between".
    UnderAnchoredBetween,
    /// "nested Under member needs an address".
    NestedMemberAddress,
    /// "nested Under anchored above its member".
    UnderAnchoredAbove,
    /// "Mut with rows below a walked member".
    RowsBelowMember,
    /// "Mut with At ref" at the lend point: an At row on the first edge of
    /// the lend point's route.
    AtRowOnLendRoute,
    /// "Mut with At ref" in an Under member: a component row that an At in the
    /// member reads, beside exclusive borrows, other than a root row or the
    /// row of a node the At borrows exclusively.
    AtOutsideMember,
    /// "Mut in At beside other rows".
    AtMutBesideRows,
    /// "Two uses of a member's children".
    MemberChildrenTwice,
    /// "Mut with an Under on a node a walk passes".
    UnderOnPassedNode,
}

impl Refusal {
    /// The kind of need the error points at: the first need that holds it.
    pub(super) fn subject(self) -> &'static str {
        match self {
            Self::NestedAt
            | Self::UnderInAtBesideMut
            | Self::AtRowOnLendRoute
            | Self::AtOutsideMember
            | Self::AtMutBesideRows => "At",
            _ => "Under",
        }
    }

    /// Whether the refusal comes from the combination of several needs, so
    /// that every need in the combination would cause it again. It is
    /// reported once, at the first need of the combination.
    fn is_combination(self) -> bool {
        matches!(
            self,
            Self::PartingRoutes
                | Self::PartedMemberAddress
                | Self::RowsBelowMember
                | Self::AtRowOnLendRoute
                | Self::AtMutBesideRows
                | Self::UnderOnPassedNode
        )
    }

    /// The compile error text for the user. `source` is the capability
    /// (`Cap`) or contribution (`PartNeeds`) whose needs the refused need
    /// belongs to, when it does.
    pub(super) fn message(self, source: Option<&Source>) -> String {
        let Some(source) = source else {
            return self.general().to_owned();
        };
        let needs = source.describe();
        match self {
            Self::LeafOutsideMember => {
                let (reads, remedy) = match source {
                    Source::Capability(_) => (
                        format!("{needs} requested in this `Under` read"),
                        "request the capability outside the `Under`, or use a capability whose \
                         needs stay on the member",
                    ),
                    Source::Contribution { .. } => (
                        format!("{needs}, requested through `PartNeeds` in this `Under`, read"),
                        "request `PartNeeds` outside the `Under`, or use a contribution whose \
                         needs stay on the member",
                    ),
                };
                format!(
                    "inside an `Under`, a component need must belong to the member kind the \
                     `Under` selects, but {reads} a component of another kind; {remedy}"
                )
            }
            _ => format!(
                "{}; the unsupported need is part of {needs}",
                self.general()
            ),
        }
    }

    fn general(self) -> &'static str {
        match self {
            Self::PartingRoutes => {
                "this combination of `Under` needs that borrow exclusively is not supported: their \
                 member routes part below a shared node more than once, or beside an `Under` \
                 anchored at that node; request some of the `Under` needs separately"
            }
            Self::PartedMemberAddress => {
                "`OwnAddress` and `At` are not supported in an `Under` whose route parts from \
                 the route of another exclusively borrowing `Under`; request them in a separate need"
            }
            Self::LeafOutsideMember => {
                "inside an `Under`, a component need must belong to the member kind the `Under` \
                 selects; request a component of another kind outside the `Under`"
            }
            Self::NestedAt => {
                "an `At` cannot be nested in this position; select the final node with a single \
                 `At`, placed directly in the needs or in an `Under`"
            }
            Self::UnderInAtInUnder => {
                "an `Under` inside an `At` that is inside another `Under` is not supported; \
                 move the inner `Under` out of the `At`, or request it in a separate need"
            }
            Self::UnderInAtBesideMut => {
                "an `At` holding an `Under` cannot be requested together with an exclusive \
                 borrow (`Mut`); request the `At` in a separate need"
            }
            Self::NestedUnder => {
                "an `Under` cannot be nested in an `Under` that selects its own anchor node, or, \
                 when the needs borrow exclusively, in an `At` inside an `Under`; move the inner \
                 `Under` out, or request it separately"
            }
            Self::UnderAnchoredBetween => {
                "a nested `Under` cannot be anchored at a node between the anchor and the member \
                 of the `Under` that holds it; anchor it at the enclosing member or above the \
                 enclosing anchor, or request it separately"
            }
            Self::NestedMemberAddress => {
                "a nested `Under` cannot read `OwnAddress`, use `At`, or hold another `Under` \
                 anchored at or above its own anchor; flatten the nesting, or request the \
                 address, the `At` or the innermost `Under` separately"
            }
            Self::UnderAnchoredAbove => {
                "a nested `Under` anchored above the member of its enclosing `Under` must start \
                 at the enclosing anchor, select members below the enclosing member, read only \
                 their components, keys and wakers, and be the only need that reads below the \
                 enclosing member; request it separately otherwise"
            }
            Self::RowsBelowMember => {
                "a component of the lend point's route lies below the member kind of an `Under` \
                 that borrows exclusively; request the two in separate needs"
            }
            Self::AtRowOnLendRoute => {
                "an `At` that reads a component cannot be requested beside an exclusive borrow \
                 through the same child of the lend point's route, because the selection could \
                 name the node that is borrowed exclusively; request the `At` in a separate need"
            }
            Self::AtOutsideMember => {
                "inside an `Under` of needs that borrow exclusively, an `At` can read only root \
                 components, or the components of the member and of the node it selects when it \
                 borrows them exclusively itself; request this `At` in a separate need"
            }
            Self::AtMutBesideRows => {
                "an `At` that borrows exclusively cannot be requested together with components \
                 of the lend point's route, an `Under`, or an `At` on another node; request \
                 it in a separate need"
            }
            Self::MemberChildrenTwice => {
                "inside an `Under`, at most one need may read below the member (a nested \
                 `Under` anchored at the member, or an `At` that selects a node below it); \
                 request the others separately"
            }
            Self::UnderOnPassedNode => {
                "an `Under` that borrows exclusively cannot be anchored on a node that the route \
                 of another `Under` passes through below its own anchor; request one of them \
                 separately"
            }
        }
    }
}

fn walk() -> TokenStream {
    quote!(#DriverCrate::driver::route_walk)
}

fn parts(model: &Model<'_>) -> TokenStream {
    let q = &model.composition.target;
    quote!(#DriverCrate::call::PartsOf<#q>)
}

/// The typed route from `from` down to `to`.
pub(in crate::composition) fn route_type(model: &Model<'_>, from: usize, to: usize) -> TokenStream {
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

/// `Some(())` if the lend point `at`, of the kind `origin`, is live.
pub(super) fn live(model: &Model<'_>, origin: usize) -> TokenStream {
    let q = &model.composition.target;
    let kind = &model.nodes[origin].view.kind;
    quote!(#DriverCrate::__private::lending::live::<#q, #kind>(&root, at.route()))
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
    exit: Option<&'m TokenStream>,
    /// Why the plan is not covered, one entry for each kind of reason. An
    /// empty list means the generated body is complete.
    reasons: Vec<Refused>,
    /// The top-level need being generated.
    need: Option<usize>,
    /// The capability or contribution whose needs are being generated, the
    /// outermost one when they nest.
    source: Option<Rc<Source>>,
    fresh: usize,
}

impl Common<'_, '_> {
    /// Only for fallible steps emitted outside the member closures.
    fn require_live(&self, step: TokenStream) -> TokenStream {
        match self.exit {
            None => quote!(#step?),
            Some(label) => {
                let value = Ident::new("value", proc_macro::Span::def_site().into());
                quote! {
                    match #step {
                        ::core::option::Option::Some(#value) => #value,
                        ::core::option::Option::None => break #label ::core::option::Option::None,
                    }
                }
            }
        }
    }

    /// Checks that the lend point, of the kind `origin`, is live.
    fn check_lend(&self, origin: usize) -> TokenStream {
        let live = self.require_live(live(self.model, origin));
        quote!(#live;)
    }

    /// Records that the plan is not covered; the value is a placeholder.
    fn refuse(&mut self, reason: Refusal) -> TokenStream {
        self.refuse_at(reason, self.need)
    }

    /// Records that the plan is not covered because of the top-level need
    /// `need`.
    fn refuse_at(&mut self, reason: Refusal, need: Option<usize>) -> TokenStream {
        let source = self.source.clone();
        self.record(Refused {
            reason,
            need,
            source,
        })
    }

    fn record(&mut self, refused: Refused) -> TokenStream {
        // A combination of needs is refused once, whichever needs record it.
        let seen = self.reasons.iter().any(|seen| {
            if refused.reason.is_combination() {
                seen.reason == refused.reason && seen.source == refused.source
            } else {
                *seen == refused
            }
        });
        if !seen {
            self.reasons.push(refused);
        }
        quote!(())
    }

    /// Enters the expansion of the needs of `source`, unless one is being
    /// expanded already: the refusal names what the user wrote in the needs.
    /// Returns what to put back in `source` when the expansion ends.
    fn enter(&mut self, source: Source) -> Option<Rc<Source>> {
        let outer = self.source.clone();
        if outer.is_none() {
            self.source = Some(Rc::new(source));
        }
        outer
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
