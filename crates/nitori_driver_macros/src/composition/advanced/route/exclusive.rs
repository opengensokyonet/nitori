//! Plans with an exclusive borrow: the values of each need.
//!
//! Owned values (keys, wakers, At selections, addresses) are computed first
//! with short shared borrows of the root node. The rows and members to lend
//! are then taken in one descent along the lend point's route, which
//! [`assemble`] generates from what this module collects.

mod assemble;
mod at;

use crate::composition::driver_crate::DriverCrate;

use std::collections::BTreeMap;

use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};

use super::{
    Common, Needs, Refusal, Source, chain_to, depth, field, key_value, parts, route_type, walk,
};
use crate::composition::{
    advanced::{
        emit::{assemble, deferring, locator_label},
        resolve::{Borrow, Column, Selection},
        selector_name,
    },
    declarations::display_spelling,
    list_value,
};

#[derive(Clone, Copy)]
enum ExclusivePlace<'p> {
    /// The lend point.
    Lend,
    /// An At target chosen from the lend point: owned values, or shared
    /// rows of a target beside the lend point's route.
    At {
        selected: &'p Ident,
        label: &'p TokenStream,
        target: usize,
    },
    /// The anchor of an Under that selects its anchor.
    AnchorMember,
    /// Inside the loan walk of an Under member.
    Member { member: usize },
    /// An At target chosen from an Under member, in the walk before the loan.
    AtInMember {
        selected: &'p Ident,
        label: &'p TokenStream,
        target: usize,
        member: usize,
        /// The needs inside the At write, so the target must be the member
        /// or below it.
        exclusive: bool,
        /// The data of the target when it is below the member.
        target_data: Option<&'p Ident>,
    },
}

/// The Unders walked from one store of an anchor on the lend point's route.
struct Group {
    level: usize,
    first: usize,
    anchor: usize,
    member: usize,
    unders: Vec<UnderLoan>,
    /// The anchor of the Unders, which differs from `anchor` for a walk
    /// forked below the trunk's member.
    origin: usize,
    /// The group whose walk this one forks from, at that group's member.
    trunk: Option<usize>,
    /// The latest top-level need that put an Under in the group.
    need: Option<usize>,
}

struct UnderLoan {
    name: Ident,
    value: TokenStream,
    body: Vec<TokenStream>,
    early: Vec<TokenStream>,
    address: bool,
    waker: bool,
    /// The owned values of the At being generated, which its entry of
    /// `early` returns for the loan walk.
    at_owned: Vec<TokenStream>,
    /// The entry of `early` of that At.
    at_index: usize,
    /// An Under anchored above the member, which the member's value reads in
    /// the stores of every member of the walk.
    above: Option<Above>,
    /// The member's child stores are taken in its closure.
    children: bool,
}

/// What a walk needs from the members of an Under whose value reads the
/// member's children in the stores of all the walk's members.
struct Above {
    /// The first kind below the member that those Unders walk.
    first: usize,
    /// The route from the member to the members of the first such Under.
    tail: TokenStream,
}

/// The At target whose route the loan descends along instead of the lend
/// point's, because it has an exclusive borrow.
struct Descent {
    selected: Ident,
}

pub(super) struct Exclusive<'m, 'a> {
    pub(super) c: Common<'m, 'a>,
    /// Original declarations for checks that depend on storage types.
    declared: &'m Needs,
    /// The lend point's kind. `chain` ends at it until an exclusive `At`
    /// takes the descent to its target.
    origin: usize,
    /// Kinds from the root to the lend point, or to the target of the
    /// exclusive `At` that took the descent.
    chain: Vec<usize>,
    /// Statements before the loan takes the root.
    early: Vec<TokenStream>,
    /// Rows lent on the lend point's route.
    columns: BTreeMap<Column, Borrow>,
    groups: Vec<Group>,
    /// Shared rows of At targets beside the lend point's route: selection,
    /// kind, label, the root's child kind above it, node variable.
    /// The top-level need that took them comes last.
    at_loans: Vec<(Ident, usize, TokenStream, usize, Ident, Option<usize>)>,
    /// Needs of the member closure being generated.
    current: Option<UnderLoan>,
    descent: Option<Descent>,
    /// The anchor of the Under whose member closure is being generated,
    /// when a walk beside the descent runs it.
    walk_anchor: Option<usize>,
    /// Rows of the lend point's route other than the root's are borrowed.
    lend_rows: bool,
    /// The shared node and key of each kind on the lend point's route that
    /// owned values read, found once for all of them.
    lend_nodes: BTreeMap<usize, (Ident, Ident)>,
}

fn column_var(column: Column) -> Ident {
    format_ident!("_column_{}_{}", column.kind, column.slot)
}

impl<'m, 'a> Exclusive<'m, 'a> {
    pub(super) fn new(c: Common<'m, 'a>, origin: usize, declared: &'m Needs) -> Self {
        let chain = chain_to(c.model, origin);
        Self {
            c,
            declared,
            origin,
            chain,
            early: Vec::new(),
            columns: BTreeMap::new(),
            groups: Vec::new(),
            at_loans: Vec::new(),
            current: None,
            descent: None,
            walk_anchor: None,
            lend_rows: false,
            lend_nodes: BTreeMap::new(),
        }
    }

    /// An owned value computed with a short shared borrow of the node of
    /// `kind` on the lend point's route. The owned values of one kind share
    /// one descent; the descent to the lend point itself is the plan's
    /// liveness check (see [`Exclusive::lend_descent`]).
    fn owned_at_lend(
        &mut self,
        kind: usize,
        value: impl FnOnce(&Ident, &Ident) -> TokenStream,
    ) -> TokenStream {
        let name = self.c.fresh("owned");
        let (node, key) = match self.lend_nodes.get(&kind) {
            Some(found) => found.clone(),
            None => {
                let found = (
                    format_ident!("_lend_node_{kind}"),
                    format_ident!("_lend_key_{kind}"),
                );
                if kind != self.origin {
                    let (node, key) = &found;
                    let descend = self.descend_to(kind);
                    self.early.push(quote!(let (#node, #key, _) = #descend;));
                }
                self.lend_nodes.insert(kind, found.clone());
                found
            }
        };
        let value = value(&node, &key);
        self.early.push(quote! {
            let #name = { #value };
        });
        quote!(#name)
    }

    /// An owned value made from the waker source of the node of `kind` at
    /// `place` by `value`: computed with a short shared borrow before the
    /// loan, or from the member's source inside its walk.
    fn node_source(
        &mut self,
        kind: usize,
        place: ExclusivePlace<'_>,
        value: impl Fn(&TokenStream) -> TokenStream,
    ) -> TokenStream {
        let owned =
            |node: &Ident, _: &Ident| value(&quote!(#DriverCrate::driver::waker_source(#node)));
        match place {
            ExclusivePlace::Lend | ExclusivePlace::AnchorMember => self.owned_at_lend(kind, owned),
            ExclusivePlace::At {
                selected, label, ..
            } => {
                let value = self.owned_at_target(selected, label, kind, owned);
                self.early_value(value)
            }
            ExclusivePlace::AtInMember {
                selected, label, ..
            } => {
                let value = self.owned_at_target(selected, label, kind, owned);
                self.at_member_owned(value)
            }
            ExclusivePlace::Member { member } => {
                if kind != member {
                    return self.c.refuse(Refusal::LeafOutsideMember);
                }
                if let Some(current) = &mut self.current {
                    current.waker = true;
                }
                value(&quote!(_source))
            }
        }
    }

    /// The shared descent from the root to the node of `kind` on the lend
    /// point's route, returning early when it is not live.
    fn descend_to(&self, kind: usize) -> TokenStream {
        let walk = walk();
        let parts = parts(self.c.model);
        let route = route_type(self.c.model, 0, kind);
        self.c.require_live(quote!(
            <#route as #walk::RouteWalk<#parts>>::descend_ref(root.node_ref(), &(), at.route())
        ))
    }

    /// The first statement of a plan whose loan does not find the lend point
    /// live itself: whether it is. When owned values read the lend point's
    /// node, the descent that finds it is the check.
    fn lend_descent(&self) -> TokenStream {
        let lend = self.origin;
        match self.lend_nodes.get(&lend) {
            Some((node, key)) => {
                let descend = self.descend_to(lend);
                quote!(let (#node, #key, _) = #descend;)
            }
            None => self.c.check_lend(self.origin),
        }
    }

    fn value(&mut self, selection: &Selection<'_>, place: ExclusivePlace<'_>) -> TokenStream {
        let model = self.c.model;
        if let Some(value) = self.c.context(selection) {
            return value;
        }
        match selection {
            Selection::Component(column, borrow) => match place {
                ExclusivePlace::Lend | ExclusivePlace::AnchorMember => {
                    // The descent to an At target replaces `chain`, so a row of
                    // the lend point's route may be off it then.
                    if column.kind != 0 && self.descent.is_some() {
                        return self.c.refuse(Refusal::AtMutBesideRows);
                    }
                    assert!(
                        self.chain.get(depth(model, column.kind)) == Some(&column.kind),
                        "invariant: without a descent, `chain` ends at the lend point, and the \
                         component of a need resolved at the lend point (or at an Under anchor on \
                         the chain, whose ancestors are on the chain) is on the chain of that node",
                    );
                    if column.kind != 0 {
                        self.lend_rows = true;
                    }
                    self.columns.insert(*column, *borrow);
                    let var = column_var(*column);
                    quote!(#var)
                }
                ExclusivePlace::Member { member } => {
                    if column.kind != member {
                        return self.c.refuse(Refusal::LeafOutsideMember);
                    }
                    let field = field(model, *column);
                    match borrow {
                        Borrow::Shared => quote!(&_data.#field),
                        Borrow::Exclusive => quote!(&mut _data.#field),
                    }
                }
                ExclusivePlace::At {
                    selected,
                    label,
                    target,
                } => self.at_loan(*column, *borrow, selected, label, target),
                ExclusivePlace::AtInMember {
                    target,
                    member,
                    exclusive,
                    target_data,
                    ..
                } => {
                    self.at_member_column(*column, *borrow, member, target, exclusive, target_data)
                }
            },
            Selection::Waker(column) => {
                let slot = column.slot;
                self.node_source(
                    column.kind,
                    place,
                    |source| quote!(#source.component_at(#slot)),
                )
            }
            Selection::Defer {
                kind,
                point,
                runner,
            } => {
                let source = self.node_source(*kind, place, Clone::clone);
                deferring(model, point, runner, &source)
            }
            Selection::NewKey => unreachable!("constructor loans use fixed projections"),
            Selection::Key(kind, ty) => {
                let key = |_: &Ident, key: &Ident| key_value(&quote!(#key), ty);
                match place {
                    ExclusivePlace::Lend | ExclusivePlace::AnchorMember => {
                        self.owned_at_lend(*kind, key)
                    }
                    ExclusivePlace::At {
                        selected, label, ..
                    } => {
                        let value = self.owned_at_target(selected, label, *kind, key);
                        self.early_value(value)
                    }
                    ExclusivePlace::AtInMember {
                        selected, label, ..
                    } => {
                        let value = self.owned_at_target(selected, label, *kind, key);
                        self.at_member_owned(value)
                    }
                    ExclusivePlace::Member { member } if *kind == member => {
                        key_value(&quote!(_key), ty)
                    }
                    ExclusivePlace::Member { .. } => unreachable!(
                        "invariant: a key need inside an Under is resolved at the Under's member"
                    ),
                }
            }
            Selection::Address(kind) => match place {
                ExclusivePlace::Lend => quote!(::core::clone::Clone::clone(at)),
                ExclusivePlace::AnchorMember => {
                    let walk = walk();
                    let parts = parts(model);
                    let route = route_type(model, 0, *kind);
                    let name = self.c.fresh("owned");
                    let address = self
                        .c
                        .require_live(quote!(#walk::address::<#route, #parts>(at.route())));
                    self.early.push(quote!(let #name = #address;));
                    quote!(#name)
                }
                ExclusivePlace::At { selected, .. } => {
                    self.early_value(quote!(::core::clone::Clone::clone(&#selected)))
                }
                ExclusivePlace::AtInMember { selected, .. } => {
                    self.at_member_owned(quote!(::core::clone::Clone::clone(&#selected)))
                }
                ExclusivePlace::Member { .. } => {
                    if let Some(current) = &mut self.current {
                        current.address = true;
                    }
                    quote!(::core::clone::Clone::clone(&_maddr))
                }
            },
            Selection::List(items) => {
                let values = items
                    .iter()
                    .map(|item| self.value(item, place))
                    .collect::<Vec<_>>();
                list_value(values)
            }
            Selection::Capability { ty, need } => {
                let source = Source::Capability(display_spelling(&ty.to_string()).into());
                let outer = self.c.enter(source);
                let value = self.value(need, place);
                self.c.source = outer;
                assemble(model, ty, need, value)
            }
            Selection::Contribution { family, part, need } => {
                let source = Source::Contribution {
                    family: family.clone(),
                    part: part.clone(),
                };
                let outer = self.c.enter(source);
                let value = self.value(need, place);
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
                    ExclusivePlace::Lend => {
                        let selected = self.c.fresh("selected");
                        self.early
                            .push(quote!(let #selected = #function(&root, at.route());));
                        // The selected node must be live whatever the need
                        // reads from it (or from a kind above it).
                        if *target != 0 {
                            let check = self.live_target(&selected, &label, *target);
                            self.early.push(quote!({
                                let _root = root.node_ref();
                                #check
                            }));
                        }
                        self.value(
                            need,
                            ExclusivePlace::At {
                                selected: &selected,
                                label: &label,
                                target: *target,
                            },
                        )
                    }
                    ExclusivePlace::Member { member } => {
                        self.at_in_member(member, *target, function, label, need)
                    }
                    _ => self.c.refuse(Refusal::NestedAt),
                }
            }
            Selection::Under {
                anchor,
                member,
                need,
            } => match place {
                ExclusivePlace::Lend => self.under(*anchor, *member, need),
                ExclusivePlace::At { .. } => self.c.refuse(Refusal::UnderInAtBesideMut),
                ExclusivePlace::Member { member: outer } => {
                    self.nested_under(*anchor, *member, need, outer)
                }
                _ => self.c.refuse(Refusal::NestedUnder),
            },
            Selection::Requests(_)
            | Selection::Clock(_)
            | Selection::Wakes(_)
            | Selection::EmptyContribution(_) => unreachable!("contexts are handled above"),
        }
    }

    /// Computes an owned value at an At target before the loan.
    fn early_value(&mut self, value: TokenStream) -> TokenStream {
        let name = self.c.fresh("owned");
        self.early.push(quote! {
            let #name = {
                let _root = root.node_ref();
                #value
            };
        });
        quote!(#name)
    }

    fn under(&mut self, anchor: usize, member: usize, need: &Selection<'_>) -> TokenStream {
        let model = self.c.model;
        let level = depth(model, anchor);
        if self.descent.is_some() {
            return self.c.refuse(Refusal::AtMutBesideRows);
        }
        assert!(
            self.chain.get(level) == Some(&anchor),
            "invariant: without a descent (refused above), `chain` ends at the lend point, and \
             an Under anchor is found on the chain of the node the need is resolved at",
        );
        if anchor == member {
            let value = self.value(need, ExclusivePlace::AnchorMember);
            let walk = walk();
            return quote!(#walk::single(#value));
        }
        let name = self.c.fresh("under");
        let outer = self.current.replace(UnderLoan {
            name: name.clone(),
            value: TokenStream::new(),
            body: Vec::new(),
            early: Vec::new(),
            address: false,
            waker: false,
            at_owned: Vec::new(),
            at_index: 0,
            above: None,
            children: false,
        });
        let outer_anchor = self.walk_anchor.replace(anchor);
        let value = self.value(need, ExclusivePlace::Member { member });
        self.walk_anchor = outer_anchor;
        let mut loan = std::mem::replace(&mut self.current, outer).expect("set above");
        loan.value = value;
        let first = chain_to(model, member)[level + 1];
        match self
            .groups
            .iter_mut()
            .find(|group| group.level == level && group.first == first && group.member == member)
        {
            Some(group) => {
                group.unders.push(loan);
                group.need = self.c.need;
            }
            // Groups over one store with different members are merged into
            // a fork before generating.
            None => self.groups.push(Group {
                level,
                first,
                anchor,
                member,
                unders: vec![loan],
                origin: anchor,
                trunk: None,
                need: self.c.need,
            }),
        }
        quote!(#name)
    }

    /// An Under in the value of an Under member, anchored at that member: the
    /// member closure walks the member's own children, taking the member as
    /// the lend point.
    fn nested_under(
        &mut self,
        anchor: usize,
        member: usize,
        need: &Selection<'_>,
        outer: usize,
    ) -> TokenStream {
        if anchor != outer {
            return self.nested_above(anchor, member, need, outer);
        }
        if member == anchor {
            // The enclosing member is the nested Under's only member, as for
            // an anchor that is its own member at the top: the value is made
            // in the enclosing closure from the member the closure holds.
            let value = self.value(need, ExclusivePlace::Member { member });
            let walk = walk();
            return quote!(#walk::single(#value));
        }
        let model = self.c.model;
        let name = self.c.fresh("under");
        let enclosing = self.current.replace(UnderLoan {
            name: name.clone(),
            value: TokenStream::new(),
            body: Vec::new(),
            early: Vec::new(),
            address: false,
            waker: false,
            at_owned: Vec::new(),
            at_index: 0,
            above: None,
            children: false,
        });
        let outer_anchor = self.walk_anchor.take();
        let value = self.value(need, ExclusivePlace::Member { member });
        self.walk_anchor = outer_anchor;
        let loan = std::mem::replace(&mut self.current, enclosing).expect("set above");
        if loan.address || !loan.early.is_empty() {
            return self.c.refuse(Refusal::NestedMemberAddress);
        }
        let walk = walk();
        let parts = parts(model);
        let first = chain_to(model, member)[depth(model, anchor) + 1];
        let path = route_type(model, anchor, member);
        let kind = &model.nodes[anchor].view.kind;
        let first_ty = &model.nodes[first].view.kind;
        let children = format_ident!("_children{name}");
        let store = format_ident!("_store{name}");
        let here = format_ident!("_here{name}");
        let slots = format_ident!("_slots{name}");
        let values = format_ident!("_values{name}");
        let source = loan
            .waker
            .then(|| quote!(let _source = #DriverCrate::driver::waker_source(&_member);));
        let body = &loan.body;
        let statements = quote! {
            let #children = _member.children;
            let #store = #walk::child_store_mut::<#kind, #first_ty, #parts>(#children);
            let #here = #DriverCrate::structure::KeyAddress::<#kind, #kind>::here();
            let mut #slots = <#path as #walk::RouteWalk<#parts>>::slots();
            let #values = #walk::walk_mut::<#path, #parts, #walk::NoAddr, _>(
                #store, #here.route(), &mut #slots,
                |_member, _key, _branch, _addr| {
                    #source
                    let _data = _member.data;
                    #(#body)*
                    #value
                },
            );
            let #name = #walk::finish::<<#path as #walk::RouteWalk<#parts>>::Route, _>(#values);
        };
        let Some(enclosing) = &mut self.current else {
            unreachable!("a member place belongs to an Under")
        };
        enclosing.body.push(statements);
        if std::mem::replace(&mut enclosing.children, true) {
            return self.c.refuse(Refusal::MemberChildrenTwice);
        }
        quote!(#name)
    }

    /// An Under in the value of an Under member, anchored at the anchor of
    /// the enclosing walk, over members below the enclosing member. It
    /// takes the enclosing member as its lend point and reads every member
    /// of the walk, so the enclosing walk first takes its members apart
    /// and the values are made after it, which `group_code` arranges.
    fn nested_above(
        &mut self,
        anchor: usize,
        member: usize,
        need: &Selection<'_>,
        outer: usize,
    ) -> TokenStream {
        let model = self.c.model;
        let reason = Refusal::UnderAnchoredAbove;
        let chain = chain_to(model, member);
        let outer_depth = depth(model, outer);
        if self.walk_anchor != Some(anchor)
            || chain.get(outer_depth) != Some(&outer)
            || chain.len() <= outer_depth + 1
        {
            return self.c.refuse(reason);
        }
        let first = chain[outer_depth + 1];
        if self
            .current
            .as_ref()
            .and_then(|loan| loan.above.as_ref())
            .is_some_and(|above| above.first != first)
        {
            return self.c.refuse(reason);
        }
        let Some((body, value)) =
            super::shared::member_projection(&mut self.c, anchor, member, need)
        else {
            return quote!(());
        };
        let walk = walk();
        let parts = parts(model);
        let tail = route_type(model, outer, member);
        let full = route_type(model, anchor, member);
        let name = self.c.fresh("under");
        let statement = quote! {
            let #name = #walk::finish::<<#full as #walk::RouteWalk<#parts>>::Route, _>(
                #walk::collect_stores_ref::<#tail, #parts, _, _>(&_kids[..], _index, |_member, _key| {
                    #(#body)*
                    #value
                }),
            );
        };
        let Some(loan) = &mut self.current else {
            unreachable!("a member place belongs to an Under")
        };
        loan.body.push(statement);
        loan.above.get_or_insert(Above { first, tail });
        quote!(#name)
    }
}
