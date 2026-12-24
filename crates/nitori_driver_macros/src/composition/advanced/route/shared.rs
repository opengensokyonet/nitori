//! Plans that borrow the tree only for reading.
//!
//! The generated code borrows the root node once and descends from it to
//! every place a need reads: the lend point, the node an At selector chose,
//! and the members of each Under. Selectors take the root loan, so their
//! results (and the values an At inside an Under needs for every member)
//! are computed before the loan turns into a shared node.

use crate::composition::driver_crate::DriverCrate;

use proc_macro2::{Ident, TokenStream};
use quote::quote;

use super::{Common, Refusal, Source, field, key_value, parts, route_type, walk};
use crate::composition::{
    advanced::{
        emit::{assemble, deferring, emit_contexts, locator_label, needed_contexts},
        resolve::{Borrow, Plan, Selection},
        selector_name,
    },
    declarations::display_spelling,
    list_value,
};

#[derive(Clone)]
enum SharedPlace {
    /// The lend point, by `at.route()`.
    Lend,
    /// An At target chosen from the lend point.
    At {
        selected: Ident,
        target: usize,
        label: TokenStream,
    },
    /// Inside the projection closure of an Under member.
    Member {
        anchor: usize,
        member: usize,
        /// The key of the anchor node, which is the member's key when the
        /// anchor is the member.
        anchor_key: Ident,
        /// The anchor's node, shared.
        anchor_node: Ident,
        /// The place of the outermost Under: the lend point or an At target.
        top: Box<SharedPlace>,
    },
    /// An At target chosen from an Under member, inside its closure.
    AtInMember {
        selected: Ident,
        label: TokenStream,
        target: usize,
        /// The target's node and key, once located. The root is always live.
        located: Option<(Ident, Ident)>,
    },
}

/// What a member closure needs from its Under.
#[derive(Default)]
struct MemberNeeds {
    /// Values computed per member before the root is borrowed for the loan.
    early: Vec<TokenStream>,
    /// The member's address is used in the loan walk.
    address: bool,
    /// The member's address below the anchor is kept for a nested Under,
    /// which takes the member as its lend point.
    track: bool,
}

pub(super) struct Shared<'m, 'a> {
    pub(super) c: Common<'m, 'a>,
    /// Statements that still need `root` (selectors).
    early: Vec<TokenStream>,
    /// Statements after `_root` holds the root node for the loan.
    prelude: Vec<TokenStream>,
    /// Descents already made: place, kind -> node, key, remaining route.
    nodes: Vec<(String, usize, Ident, Ident, Ident)>,
    member: MemberNeeds,
    /// The lend point's kind.
    origin: usize,
    /// The statement of `prelude` that descends to the lend point, which
    /// finds it live.
    lend_descent: Option<usize>,
}

impl<'m, 'a> Shared<'m, 'a> {
    pub(super) fn new(c: Common<'m, 'a>, origin: usize) -> Self {
        Self {
            c,
            early: Vec::new(),
            prelude: Vec::new(),
            nodes: Vec::new(),
            member: MemberNeeds::default(),
            origin,
            lend_descent: None,
        }
    }

    pub(super) fn projection(&mut self, plan: &Plan<'_>) -> TokenStream {
        let mut unused = Vec::new();
        let values = plan
            .needs
            .iter()
            .enumerate()
            .map(|(index, need)| {
                self.c.need = Some(index);
                self.value(need, &SharedPlace::Lend, &mut unused)
            })
            .collect::<Vec<_>>();
        self.c.need = None;
        let values = list_value(values);
        let contexts = emit_contexts(self.c.model, &needed_contexts(&plan.needs));
        // Without selectors, nothing runs before the prelude but the
        // contexts, so the prelude's descent to the lend point, moved to its
        // front, is the liveness check.
        let live = match self.lend_descent {
            Some(index) if self.early.is_empty() => {
                let descent = self.prelude.remove(index);
                self.prelude.insert(0, descent);
                TokenStream::new()
            }
            _ => self.c.check_lend(self.origin),
        };
        let (early, prelude) = (&self.early, &self.prelude);
        quote! {
            #live
            #(#early)*
            #contexts
            let _root = root.into_node_ref();
            #(#prelude)*
            Some(#DriverCrate::need::LoanValues::into_view(#values))
        }
    }

    fn place_route(place: &SharedPlace) -> TokenStream {
        match place {
            SharedPlace::At { selected, .. } => quote!(#selected.route()),
            _ => quote!(at.route()),
        }
    }

    /// The node of `kind` on the route of a top-level place.
    fn node_at(&mut self, place: &SharedPlace, kind: usize) -> (Ident, Ident, Ident) {
        let place_key = match place {
            SharedPlace::Lend => String::new(),
            SharedPlace::At { selected, .. } => selected.to_string(),
            _ => unreachable!("only top-level places descend from the root"),
        };
        if let Some((_, _, node, key, route)) = self
            .nodes
            .iter()
            .find(|(known, known_kind, ..)| *known == place_key && *known_kind == kind)
        {
            return (node.clone(), key.clone(), route.clone());
        }
        let (node, key, route) = (
            self.c.fresh("node"),
            self.c.fresh("key"),
            self.c.fresh("route"),
        );
        let from = Self::place_route(place);
        let statement = if kind == 0 {
            quote!(let (#node, #key, #route) = (_root, &(), #from);)
        } else {
            let walk = walk();
            let path = route_type(self.c.model, 0, kind);
            let parts = parts(self.c.model);
            let descend =
                quote!(<#path as #walk::RouteWalk<#parts>>::descend_ref(_root, &(), #from));
            match place {
                SharedPlace::At { target, label, .. } => {
                    let target_kind = &self.c.model.nodes[*target].view.kind;
                    let marker = self.c.marker;
                    quote! {
                        let (#node, #key, #route) = #DriverCrate::driver::expect_live_plan::<#target_kind, #marker, _>(
                            #descend, #label
                        );
                    }
                }
                _ => {
                    let live = self.c.require_live(descend);
                    quote!(let (#node, #key, #route) = #live;)
                }
            }
        };
        if matches!(place, SharedPlace::Lend) && kind == self.origin && kind != 0 {
            self.lend_descent = Some(self.prelude.len());
        }
        self.prelude.push(statement);
        self.nodes
            .push((place_key, kind, node.clone(), key.clone(), route.clone()));
        (node, key, route)
    }

    /// The node and key of `kind` on the route of an At target chosen from
    /// an Under member, inside the member's closure.
    fn member_target(
        &mut self,
        place: &SharedPlace,
        kind: usize,
        out: &mut Vec<TokenStream>,
    ) -> (Ident, Ident) {
        let SharedPlace::AtInMember {
            selected,
            label,
            target,
            located,
        } = place
        else {
            unreachable!("only an At in a member locates inside the closure")
        };
        if let Some((node, key)) = located
            && kind == *target
        {
            return (node.clone(), key.clone());
        }
        let (node, key, statement) = self.c.locate(selected, kind, label);
        out.push(statement);
        (node, key)
    }

    fn value(
        &mut self,
        selection: &Selection<'_>,
        place: &SharedPlace,
        out: &mut Vec<TokenStream>,
    ) -> TokenStream {
        let model = self.c.model;
        if let Some(value) = self.c.context(selection) {
            return value;
        }
        match selection {
            Selection::Component(_, Borrow::Exclusive) => {
                unreachable!("shared plans have no exclusive borrow")
            }
            Selection::Component(column, Borrow::Shared) | Selection::Waker(column) => {
                let node = match place {
                    SharedPlace::Lend | SharedPlace::At { .. } => {
                        let node = self.node_at(place, column.kind).0;
                        quote!(#node)
                    }
                    SharedPlace::Member { member, .. } => {
                        if column.kind != *member {
                            return self.c.refuse(Refusal::LeafOutsideMember);
                        }
                        quote!(_member)
                    }
                    SharedPlace::AtInMember { .. } => {
                        let node = self.member_target(place, column.kind, out).0;
                        quote!(#node)
                    }
                };
                if let Selection::Waker(column) = selection {
                    let slot = column.slot;
                    quote!(#DriverCrate::driver::waker_source(#node).component_at(#slot))
                } else {
                    let field = field(model, *column);
                    quote!(&#node.data.#field)
                }
            }
            Selection::Defer {
                kind,
                point,
                runner,
            } => {
                let node = match place {
                    SharedPlace::Lend | SharedPlace::At { .. } => {
                        let node = self.node_at(place, *kind).0;
                        quote!(#node)
                    }
                    SharedPlace::Member { member, .. } => {
                        if kind != member {
                            return self.c.refuse(Refusal::LeafOutsideMember);
                        }
                        quote!(_member)
                    }
                    SharedPlace::AtInMember { .. } => {
                        let node = self.member_target(place, *kind, out).0;
                        quote!(#node)
                    }
                };
                let source = quote!(#DriverCrate::driver::waker_source(#node));
                deferring(model, point, runner, &source)
            }
            Selection::NewKey => unreachable!("constructor loans use fixed projections"),
            Selection::Key(kind, ty) => match place {
                SharedPlace::Lend | SharedPlace::At { .. } => {
                    let key = self.node_at(place, *kind).1;
                    key_value(&quote!(#key), ty)
                }
                SharedPlace::Member {
                    anchor,
                    member,
                    anchor_key,
                    ..
                } => {
                    assert!(
                        kind == member,
                        "invariant: a key need inside an Under is resolved at the Under's member"
                    );
                    if anchor == member {
                        key_value(&quote!(#anchor_key), ty)
                    } else {
                        key_value(&quote!(_key), ty)
                    }
                }
                SharedPlace::AtInMember { .. } => {
                    let key = self.member_target(place, *kind, out).1;
                    key_value(&quote!(#key), ty)
                }
            },
            Selection::Address(_) => match place {
                SharedPlace::Lend => quote!(::core::clone::Clone::clone(at)),
                SharedPlace::At { selected, .. } | SharedPlace::AtInMember { selected, .. } => {
                    quote!(::core::clone::Clone::clone(&#selected))
                }
                SharedPlace::Member { .. } => {
                    self.member.address = true;
                    quote!(::core::clone::Clone::clone(&_maddr))
                }
            },
            Selection::List(items) => {
                let values = items
                    .iter()
                    .map(|item| self.value(item, place, out))
                    .collect::<Vec<_>>();
                list_value(values)
            }
            Selection::Capability { ty, need } => {
                let source = Source::Capability(display_spelling(&ty.to_string()).into());
                let outer = self.c.enter(source);
                let value = self.value(need, place, out);
                self.c.source = outer;
                assemble(model, ty, need, value)
            }
            Selection::Contribution { family, part, need } => {
                let source = Source::Contribution {
                    family: family.clone(),
                    part: part.clone(),
                };
                let outer = self.c.enter(source);
                let value = self.value(need, place, out);
                self.c.source = outer;
                value
            }
            Selection::At {
                target,
                selector,
                need,
                ..
            } => {
                let function = selector_name(model, selector);
                let label = locator_label(selector);
                match place {
                    SharedPlace::Lend => {
                        let selected = self.c.fresh("selected");
                        self.early
                            .push(quote!(let #selected = #function(&root, at.route());));
                        let inner = SharedPlace::At {
                            selected,
                            target: *target,
                            label,
                        };
                        // The selected node must be live whatever the need
                        // reads from it (or from a kind above it).
                        self.node_at(&inner, *target);
                        self.value(need, &inner, out)
                    }
                    SharedPlace::Member { .. } => {
                        // The selector needs the root, which the loan walk
                        // holds; the selections are made in a walk before it.
                        let index = syn::Index::from(self.member.early.len());
                        self.member
                            .early
                            .push(quote!(#function(&root, _maddr.route())));
                        let selected = self.c.fresh("selected");
                        out.push(quote!(let #selected = _e.#index;));
                        // The selected node must be live whatever the need
                        // reads from it (or from a kind above it).
                        let located = (*target != 0).then(|| {
                            let (node, key, statement) = self.c.locate(&selected, *target, &label);
                            out.push(statement);
                            (node, key)
                        });
                        let inner = SharedPlace::AtInMember {
                            selected,
                            label,
                            target: *target,
                            located,
                        };
                        self.value(need, &inner, out)
                    }
                    _ => self.c.refuse(Refusal::NestedAt),
                }
            }
            Selection::Under {
                anchor,
                member,
                need,
            } => match place {
                SharedPlace::Lend | SharedPlace::At { .. } => {
                    self.under(place, *anchor, *member, need)
                }
                SharedPlace::Member { .. } => self.nested_under(place, *anchor, *member, need, out),
                SharedPlace::AtInMember { .. } => self.c.refuse(Refusal::UnderInAtInUnder),
            },
            Selection::Requests(_)
            | Selection::Clock(_)
            | Selection::Wakes(_)
            | Selection::EmptyContribution(_) => unreachable!("contexts are handled above"),
        }
    }

    fn under(
        &mut self,
        place: &SharedPlace,
        anchor: usize,
        member: usize,
        need: &Selection<'_>,
    ) -> TokenStream {
        let model = self.c.model;
        let walk = walk();
        let parts = parts(model);
        let name = self.c.fresh("under");
        let (node, anchor_key, anchor_route) = self.node_at(place, anchor);
        let outer = std::mem::take(&mut self.member);
        let mut body = Vec::new();
        let member_place = SharedPlace::Member {
            anchor,
            member,
            anchor_key,
            anchor_node: node.clone(),
            top: Box::new(place.clone()),
        };
        let value = self.value(need, &member_place, &mut body);
        let needs = std::mem::replace(&mut self.member, outer);
        let route = route_type(model, anchor, member);
        let to_anchor = route_type(model, 0, anchor);
        let from = Self::place_route(place);
        let anchor_address = self.c.fresh("anchor_address");
        if needs.address || !needs.early.is_empty() {
            let address = self
                .c
                .require_live(quote!(#walk::address::<#to_anchor, #parts>(#from)));
            self.early.push(quote!(let #anchor_address = #address;));
        }
        let mut prefix = Vec::new();
        if !needs.early.is_empty() {
            let early = &needs.early;
            let (values, iter) = (self.c.fresh("early"), self.c.fresh("early_iter"));
            let descend = self.c.require_live(quote!(
                <#to_anchor as #walk::RouteWalk<#parts>>::descend_ref(_root, &(), #from)
            ));
            self.early.push(quote! {
                let #values = {
                    let _root = root.node_ref();
                    let (_anchor, _, _) = #descend;
                    #walk::early_ref::<#route, #parts, #walk::WithAddr, _>(_anchor, |_member, _key, _addr| {
                        let _maddr = #walk::join::<#to_anchor, #parts, _>(&#anchor_address, _addr);
                        (#(#early,)*)
                    })
                };
            });
            self.prelude
                .push(quote!(let mut #iter = #values.into_iter();));
            prefix.push(quote!(let _e = #walk::next_early(&mut #iter);));
        }
        let track = if needs.address {
            // A nested Under reads the address as well.
            let addr = if needs.track {
                quote!(::core::clone::Clone::clone(&_addr))
            } else {
                quote!(_addr)
            };
            prefix.push(
                quote!(let _maddr = #walk::join::<#to_anchor, #parts, _>(&#anchor_address, #addr);),
            );
            quote!(WithAddr)
        } else if needs.track {
            quote!(WithAddr)
        } else {
            quote!(NoAddr)
        };
        self.prelude.push(quote! {
            let #name = #walk::collect_ref::<#route, #parts, #walk::#track, _>(
                #node, #walk::BranchMatch::Below(#anchor_route),
                |_member, _key, _addr| {
                    #(#prefix)*
                    #(#body)*
                    #value
                },
            );
        });
        quote!(#name)
    }

    /// An Under in the value of an Under member: its anchor is the member,
    /// the anchor of the enclosing Under or a node above that, which the
    /// member closure reads with a walk of its own.
    fn nested_under(
        &mut self,
        place: &SharedPlace,
        anchor: usize,
        member: usize,
        need: &Selection<'_>,
        out: &mut Vec<TokenStream>,
    ) -> TokenStream {
        let model = self.c.model;
        let SharedPlace::Member {
            anchor: outer_anchor,
            member: outer_member,
            anchor_key,
            anchor_node,
            top,
        } = place
        else {
            unreachable!("only a member place holds a nested Under")
        };
        let walk = walk();
        let parts = parts(model);
        // The nested Under takes the enclosing member as its lend point.
        let here = self.c.fresh("here");
        let (node, branch, key) = if anchor == *outer_member {
            // Keep the member's key where the walk's own closure cannot hide it.
            let key = self.c.fresh("member_key");
            let kind = &model.nodes[*outer_member].view.kind;
            out.push(quote! {
                let #key = _key;
                let #here = #DriverCrate::structure::KeyAddress::<#kind, #kind>::here();
            });
            (
                quote!(_member),
                quote!(#walk::BranchMatch::Below(#here.route())),
                quote!(#key),
            )
        } else if anchor == *outer_anchor {
            self.member.track = true;
            out.push(quote!(let #here = ::core::clone::Clone::clone(&_addr);));
            (
                quote!(#anchor_node),
                quote!(#walk::BranchMatch::Below(#here.route())),
                quote!(#anchor_key),
            )
        } else if super::chain_to(model, *outer_anchor).contains(&anchor) {
            self.member.track = true;
            let (node, key, route) = self.node_at(top, anchor);
            let to_outer = route_type(model, anchor, *outer_anchor);
            let above = self.c.fresh("above");
            let address = self
                .c
                .require_live(quote!(#walk::address::<#to_outer, #parts>(#route)));
            self.prelude.push(quote!(let #above = #address;));
            out.push(quote! {
                let #here = #walk::join::<#to_outer, #parts, _>(&#above, ::core::clone::Clone::clone(&_addr));
            });
            (
                quote!(#node),
                quote!(#walk::BranchMatch::Below(#here.route())),
                quote!(#key),
            )
        } else {
            return self.c.refuse(Refusal::UnderAnchoredBetween);
        };
        let name = self.c.fresh("under");
        let outer = std::mem::take(&mut self.member);
        let mut body = Vec::new();
        let inner_place = SharedPlace::Member {
            anchor,
            member,
            anchor_key: Ident::new("_nested_key", proc_macro2::Span::call_site()),
            anchor_node: Ident::new("_nested_node", proc_macro2::Span::call_site()),

            top: top.clone(),
        };
        let value = self.value(need, &inner_place, &mut body);
        let needs = std::mem::replace(&mut self.member, outer);
        // A third level that reads the address of the member this walk
        // follows sets `track`, but this walk does not keep addresses.
        if needs.address || needs.track || !needs.early.is_empty() {
            return self.c.refuse(Refusal::NestedMemberAddress);
        }
        let route = route_type(model, anchor, member);
        out.push(quote! {
            let _nested_key = #key;
            let _nested_node = #node;
        });
        out.push(quote! {
            let #name = #walk::collect_ref::<#route, #parts, #walk::NoAddr, _>(
                #node, #branch,
                |_member, _key, _addr| {
                    #(#body)*
                    #value
                },
            );
        });
        quote!(#name)
    }
}

/// Whether a need reads only what a shared member projection can give: rows
/// of the member, its key, wakers, contexts and capabilities over those.
fn is_plain(need: &Selection<'_>) -> bool {
    match need {
        Selection::Component(_, borrow) => *borrow == Borrow::Shared,
        Selection::Waker(_)
        | Selection::Defer { .. }
        | Selection::Key(..)
        | Selection::Requests(_)
        | Selection::Clock(_)
        | Selection::Wakes(_)
        | Selection::EmptyContribution(_) => true,
        Selection::List(items) => items.iter().all(is_plain),
        Selection::Capability { need, .. } | Selection::Contribution { need, .. } => is_plain(need),
        Selection::NewKey
        | Selection::Address(_)
        | Selection::Under { .. }
        | Selection::At { .. } => false,
    }
}

/// The projection of a plain need over a member node, shared: the statements
/// and the value inside a closure `|_member, _key|` of a shared walk. None
/// (with a reason recorded) when the need reads more than that.
pub(super) fn member_projection(
    c: &mut Common<'_, '_>,
    anchor: usize,
    member: usize,
    need: &Selection<'_>,
) -> Option<(Vec<TokenStream>, TokenStream)> {
    if !is_plain(need) {
        c.refuse(Refusal::UnderAnchoredAbove);
        return None;
    }
    // Only the member's value is generated, not a projection, so no kind is
    // the lend point.
    let mut shared = Shared::new(
        Common {
            model: c.model,
            marker: c.marker,
            exit: None,
            reasons: Vec::new(),
            need: c.need,
            source: c.source.clone(),
            fresh: c.fresh,
        },
        usize::MAX,
    );
    let place = SharedPlace::Member {
        anchor,
        member,
        anchor_key: Ident::new("_nested_key", proc_macro2::Span::call_site()),
        anchor_node: Ident::new("_nested_node", proc_macro2::Span::call_site()),
        top: Box::new(SharedPlace::Lend),
    };
    let mut body = Vec::new();
    let value = shared.value(need, &place, &mut body);
    c.fresh = shared.c.fresh;
    for refused in &shared.c.reasons {
        c.record(refused.clone());
    }
    shared.c.reasons.is_empty().then_some((body, value))
}
