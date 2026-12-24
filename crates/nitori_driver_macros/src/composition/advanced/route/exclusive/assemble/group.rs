//! The walk of one group of Unders, and the walks of the groups anchored at
//! a member of its walk.

use crate::composition::driver_crate::DriverCrate;

use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};

use super::super::super::{Refusal, chain_to, depth, field, parts, route_type, walk};
use super::super::{Exclusive, column_var};
use crate::composition::advanced::{emit::edge_storage, resolve::Borrow};

mod fork;

/// The runtime message of the three generated `expect`s on rows that a walk
/// leaves in its slots. They hold by the invariants stated where each is
/// generated; no plan or input can reach them, so they are not `None` returns
/// (which would read as "the lend point is gone").
const SLOT_FILLED: &str = "the walk visits the lend point's route (internal invariant)";

/// Where a group's walk runs.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    /// Beside the descent along the lend point's route.
    Top,
    /// Inside the member closure of another walk, anchored at that member;
    /// the shaped members leave the closure through a variable.
    Deposit,
    /// Inside the member closure of the trunk walk, below that member;
    /// the unshaped members are the closure's result.
    Fork,
}

/// The statements of a group's walk, by where they go.
pub(super) struct GroupCode {
    /// Before the loan takes the root.
    pub before: Vec<TokenStream>,
    /// Declarations the walk fills in.
    pub decls: Vec<TokenStream>,
    /// The walk and the shaping of its members.
    pub walk: TokenStream,
    /// After the walk: the rows its slots and chain hold.
    pub after: Vec<TokenStream>,
    /// The members of the walk before shaping.
    pub values: Ident,
}

impl Exclusive<'_, '_> {
    /// Whether the group's walk goes through the lend point's route.
    pub(super) fn is_through(&self, index: usize) -> bool {
        let group = &self.groups[index];
        self.chain.get(group.level + 1) == Some(&group.first)
    }

    /// Splits the groups in `deeper` into those anchored at the member of
    /// `index` and those below it.
    fn nested_groups(&self, index: usize, deeper: &[usize]) -> (Vec<usize>, Vec<usize>) {
        let member_depth = depth(self.c.model, self.groups[index].member);
        let at_member = deeper
            .iter()
            .copied()
            .filter(|&other| self.groups[other].level == member_depth)
            .collect();
        let below = deeper
            .iter()
            .copied()
            .filter(|&other| self.groups[other].level > member_depth)
            .collect();
        (at_member, below)
    }

    /// The deepest level of the lend point's route that the walk of `index`
    /// reaches, with the groups in `deeper` walked inside its member.
    /// Refuses what the walk cannot reach.
    pub(super) fn reach(&mut self, index: usize, deeper: &[usize]) -> usize {
        let model = self.c.model;
        let group = &self.groups[index];
        let member_depth = depth(model, group.member);
        let (at_member, below) = self.nested_groups(index, deeper);
        let passed = deeper
            .iter()
            .any(|&other| self.groups[other].level < member_depth);
        let member_on_route = self.chain.get(member_depth) == Some(&group.member);
        // A row the walk passes is only taken when the walked route and the
        // lend point's route have the same kind at its level.
        let ancestry = chain_to(model, group.member);
        let off_route = self.columns.keys().any(|column| {
            let level = depth(model, column.kind);
            level > group.level && level <= member_depth && ancestry[level] != column.kind
        });
        if off_route {
            self.c
                .refuse_at(Refusal::RowsBelowMember, self.groups[index].need);
        }
        if passed || !(deeper.is_empty() || member_on_route) {
            {
                let need = self.latest_need(deeper);
                self.c.refuse_at(Refusal::UnderOnPassedNode, need);
            }
            return member_depth;
        }
        let forks = self.fork_subs(index);
        let at_member = if forks.is_empty() {
            at_member
        } else {
            if !at_member.is_empty() {
                {
                    let need = self.latest_need(&at_member);
                    self.c.refuse_at(Refusal::PartingRoutes, need);
                }
            }
            forks
        };
        match at_member.iter().find(|&&other| self.is_through(other)) {
            Some(&inner) => self.reach(inner, &below),
            None => {
                if !below.is_empty() {
                    {
                        let need = self.latest_need(&below);
                        self.c.refuse_at(Refusal::UnderOnPassedNode, need);
                    }
                }
                member_depth
            }
        }
    }

    /// Refuses a walk whose values read the children of every member
    /// (see `nested_above`) in a place that cannot take the walk apart:
    /// forks, a walk inside another walk's member, an Under anchored at its
    /// member, or an Under beside it whose first edge differs. Also refuses
    /// the walks whose members' child stores are taken twice.
    pub(super) fn check_above(&mut self, through: Option<usize>, deeper: &[usize]) {
        for index in 0..self.groups.len() {
            let group = &self.groups[index];
            if group.unders.iter().any(|under| under.children)
                && (!self.fork_subs(index).is_empty()
                    || group.unders.iter().any(|under| under.above.is_some())
                    || (through == Some(index) && !deeper.is_empty()))
            {
                self.c.refuse_at(Refusal::MemberChildrenTwice, group.need);
            }
            let mut firsts = group
                .unders
                .iter()
                .filter_map(|under| under.above.as_ref().map(|above| above.first));
            let Some(first) = firsts.next() else {
                continue;
            };
            let inside = group.trunk.is_some()
                || !self.fork_subs(index).is_empty()
                || deeper.contains(&index)
                || (through == Some(index) && !deeper.is_empty());
            if inside || firsts.any(|other| other != first) {
                self.c.refuse_at(Refusal::UnderAnchoredAbove, group.need);
            }
        }
    }

    /// The latest top-level need that put an Under in one of `groups`.
    pub(super) fn latest_need(&self, groups: &[usize]) -> Option<usize> {
        groups
            .iter()
            .filter_map(|&index| self.groups[index].need)
            .max()
    }

    /// Splits the child stores of a node into one variable for each of the
    /// child kinds in `stores`.
    pub(super) fn split_stores(
        &self,
        kind: usize,
        children: &Ident,
        stores: &[usize],
        name: &dyn Fn(usize) -> Ident,
    ) -> Vec<TokenStream> {
        let model = self.c.model;
        let walk = walk();
        let parts = parts(model);
        let q = &model.composition.target;
        let kind_ty = &model.nodes[kind].view.kind;
        match stores {
            [] => Vec::new(),
            [child] => {
                let child_ty = &model.nodes[*child].view.kind;
                let store = name(*child);
                vec![quote! {
                    let #store = #walk::child_store_mut::<#kind_ty, #child_ty, #parts>(#children);
                }]
            }
            many => {
                let names = many.iter().map(|&child| name(child));
                let types = many.iter().map(|&child| {
                    let ty = &model.nodes[child].view.kind;
                    let storage = edge_storage(model, kind, child);
                    quote!(#DriverCrate::structure::ChildMut<'_, #storage, #ty, #DriverCrate::call::PartsOf<#q>>)
                });
                vec![quote! {
                    let _stores: #DriverCrate::nitori_hetero::List![#(#types),*] =
                        #DriverCrate::nitori_hetero::list::Sculpt::sculpt(#children.into_mut()).selected;
                    let #DriverCrate::nitori_hetero::list_pat![#(#names),*] = _stores;
                }]
            }
        }
    }

    /// The code that walks the group `index` from `store`, with the groups in
    /// `deeper` walked inside the member on the lend point's route. In a
    /// [`Mode::Deposit`] or [`Mode::Fork`] walk, which runs inside the
    /// member closure of another walk, `route` names the member's branch
    /// match or route and the members leave that closure.
    pub(super) fn group_code(
        &self,
        index: usize,
        deeper: &[usize],
        store: &Ident,
        route: &Ident,
        mode: Mode,
    ) -> GroupCode {
        let model = self.c.model;
        let group = &self.groups[index];
        let through = self.is_through(index);
        let walk = walk();
        let parts = parts(model);
        let path = route_type(model, group.anchor, group.member);
        let to_anchor = route_type(model, 0, group.anchor);
        let suffix = format!("{}_{}", group.level, group.first);
        let slots = format_ident!("_slots_{suffix}");
        let chain = format_ident!("_chain_{suffix}");
        let values = format_ident!("_values_{suffix}");
        let deposit_var = format_ident!("_members_{suffix}");
        let anchor_address = format_ident!("_anchor_address_{suffix}");
        let address = group
            .unders
            .iter()
            .any(|under| under.address || !under.early.is_empty());
        let mut before = Vec::new();
        let mut decls = Vec::new();
        let mut prefix = Vec::new();
        if address {
            let address = self
                .c
                .require_live(quote!(#walk::address::<#to_anchor, #parts>(at.route())));
            before.push(quote!(let #anchor_address = #address;));
        }
        let source = group
            .unders
            .iter()
            .any(|under| under.waker)
            .then(|| quote!(let _source = #DriverCrate::driver::waker_source(&_member);));
        let track = if group.unders.iter().any(|under| under.address) {
            prefix.push(
                quote!(let _maddr = #walk::join::<#to_anchor, #parts, _>(&#anchor_address, _addr);),
            );
            quote!(WithAddr)
        } else {
            quote!(NoAddr)
        };
        for under in &group.unders {
            if under.early.is_empty() {
                continue;
            }
            let early = &under.early;
            let (vector, iter) = (
                format_ident!("_early{}", under.name),
                format_ident!("_early_iter{}", under.name),
            );
            let element = format_ident!("_e{}", under.name);
            let descend = self.c.require_live(quote!(
                <#to_anchor as #walk::RouteWalk<#parts>>::descend_ref(_root, &(), at.route())
            ));
            before.push(quote! {
                let #vector = {
                    let _root = root.node_ref();
                    let (_anchor, _, _) = #descend;
                    #walk::early_ref::<#path, #parts, #walk::WithAddr, _>(_anchor, |_member, _key, _addr| {
                        let _maddr = #walk::join::<#to_anchor, #parts, _>(&#anchor_address, _addr);
                        (#(#early,)*)
                    })
                };
            });
            prefix.push(quote!(let #element = #walk::next_early(&mut #iter);));
            decls.push(quote!(let mut #iter = #vector.into_iter();));
        }
        // The rows of the lend point's route that this walk passes, and the
        // groups anchored at its member.
        let member_depth = depth(model, group.member);
        let mut after = Vec::new();
        let mut inside = TokenStream::new();
        if through {
            for level in group.level + 1..member_depth.min(self.chain.len()) {
                let columns = self
                    .columns
                    .iter()
                    .filter(|(column, _)| depth(model, column.kind) == level)
                    .collect::<Vec<_>>();
                if columns.is_empty() {
                    continue;
                }
                let mut path = quote!(#slots);
                for _ in group.level + 1..level {
                    path = quote!(#path.1);
                }
                let data = format_ident!("_d_{level}");
                // Invariant: `reach` and the `off_route` check give the walk
                // the kinds of the lend point's route down to its member, and
                // the plan's first statement found the lend point alive: the
                // loan's own descent stops at the anchor of this walk, above
                // the lend point, so that check is there. The walk then
                // visits the route's node at this level with
                // `BranchMatch::Below` and fills the slot.
                after.push(quote!(
                    let #data = #path.0.take().expect(#SLOT_FILLED);
                ));
                for (&column, borrow) in columns {
                    let var = column_var(column);
                    let field = field(model, column);
                    after.push(match borrow {
                        Borrow::Shared => quote!(let #var = &#data.#field;),
                        Borrow::Exclusive => quote!(let #var = &mut #data.#field;),
                    });
                }
            }
            let at_member = self
                .columns
                .iter()
                .filter(|(column, _)| column.kind == group.member)
                .collect::<Vec<_>>();
            let (direct, below) = self.nested_groups(index, deeper);
            let route_member = format_ident!("_rm_{member_depth}");
            let mut on_branch = Vec::new();
            if self.chain.get(member_depth) == Some(&group.member) && !at_member.is_empty() {
                let refs = at_member.iter().map(|(column, borrow)| {
                    let field = field(model, **column);
                    match borrow {
                        Borrow::Shared => quote!(&_data.#field),
                        Borrow::Exclusive => quote!(&mut _data.#field),
                    }
                });
                let vars = at_member.iter().map(|(column, _)| column_var(**column));
                decls.push(quote!(let mut #chain = None;));
                on_branch.push(quote!(#chain = Some((#(#refs,)*));));
                // Invariant: the member sits on the lend point's route (the
                // condition above), so the walk meets it with
                // `BranchMatch::Below` and fills `chain`.
                after.push(quote!(let (#(#vars,)*) = #chain.expect(#SLOT_FILLED);));
            }
            if !direct.is_empty() {
                // The member on the lend point's route splits its child
                // stores for the groups anchored at it.
                let children = format_ident!("_c_{member_depth}");
                let firsts = direct
                    .iter()
                    .map(|&other| self.groups[other].first)
                    .collect::<Vec<_>>();
                on_branch.push(quote!(let #children = _member.children;));
                on_branch.extend(
                    self.split_stores(group.member, &children, &firsts, &|child| {
                        format_ident!("_s_{member_depth}_{child}")
                    }),
                );
                let mut inner_after = Vec::new();
                for &other in &direct {
                    let first = self.groups[other].first;
                    let below_other = if self.is_through(other) {
                        &below[..]
                    } else {
                        &[]
                    };
                    let code = self.group_code(
                        other,
                        below_other,
                        &format_ident!("_s_{member_depth}_{first}"),
                        &route_member,
                        Mode::Deposit,
                    );
                    before.extend(code.before);
                    decls.extend(code.decls);
                    on_branch.push(code.walk);
                    inner_after.extend(code.after);
                }
                after.extend(inner_after);
            }
            if !on_branch.is_empty() {
                inside = quote! {
                    if let #walk::BranchMatch::Below(#route_member) = _branch {
                        #(#on_branch)*
                    }
                };
            }
        }
        let names = group
            .unders
            .iter()
            .map(|under| &under.name)
            .collect::<Vec<_>>();
        let bodies = group.unders.iter().map(|under| &under.body);

        // The walks that fork below this one's member.
        let forks = self.fork_subs(index);
        let mut fork_walks = Vec::new();
        let mut fork_values = Vec::new();
        if !forks.is_empty() {
            let (_, below) = self.nested_groups(index, deeper);
            let children = format_ident!("_fc_{suffix}");
            let firsts = forks
                .iter()
                .map(|&fork| self.groups[fork].first)
                .collect::<Vec<_>>();
            let store_name = |child: usize| format_ident!("_fs_{suffix}_{child}");
            fork_walks.push(quote!(let #children = _member.children;));
            fork_walks.extend(self.split_stores(group.member, &children, &firsts, &store_name));
            for &fork in &forks {
                let first = self.groups[fork].first;
                let below_fork = if self.is_through(fork) {
                    &below[..]
                } else {
                    &[]
                };
                let code = self.group_code(
                    fork,
                    below_fork,
                    &store_name(first),
                    &format_ident!("_branch"),
                    Mode::Fork,
                );
                before.extend(code.before);
                decls.extend(code.decls);
                fork_walks.push(code.walk);
                after.extend(code.after);
                fork_values.push(code.values);
            }
        }

        // The members of several needs over one route are returned nested
        // as `(first, (second, third))` and split one need at a time.
        let lead = group.unders.iter().rev().fold(None, |rest, under| {
            let value = &under.value;
            match rest {
                None => Some(quote!(#value)),
                Some(rest) => Some(quote!((#value, #rest))),
            }
        });
        let forked = fork_values
            .iter()
            .rev()
            .fold(None, |rest, name| match rest {
                None => Some(quote!(#name)),
                Some(rest) => Some(quote!((#name, #rest))),
            });
        let result = match (&lead, &forked) {
            (Some(lead), Some(forked)) => quote!((#lead, #forked)),
            (Some(single), None) | (None, Some(single)) => single.clone(),
            (None, None) => unreachable!("a group has an Under or a fork"),
        };
        let finish = match mode {
            Mode::Top | Mode::Deposit => self.finish_group(index, &values),
            Mode::Fork => Vec::new(),
        };
        decls.push(quote!(let mut #slots = <#path as #walk::RouteWalk<#parts>>::slots();));
        let start = match mode {
            Mode::Fork => quote!(walk_mut_from),
            Mode::Top | Mode::Deposit => quote!(walk_mut),
        };
        let above = group.unders.iter().find_map(|under| under.above.as_ref());
        let walked = match above {
            None => quote! {
                let #values = #walk::#start::<#path, #parts, #walk::#track, _>(
                    #store, #route, &mut #slots,
                    |_member, _key, _branch, _addr| {
                        #source
                        let _data = _member.data;
                        #(#prefix)*
                        #(#(#bodies)*)*
                        #(#fork_walks)*
                        #inside
                        #result
                    },
                );
            },
            // The values read the children of every member, so the walk
            // takes the members apart and a loop makes the values.
            Some(above) => {
                let parted = format_ident!("_parted_{suffix}");
                let kind = &model.nodes[group.member].view.kind;
                let first = &model.nodes[above.first].view.kind;
                let tail = &above.tail;
                quote! {
                    let #parted = #walk::#start::<#path, #parts, #walk::#track, _>(
                        #store, #route, &mut #slots,
                        |_member, _key, _branch, _addr| {
                            let _source = #DriverCrate::driver::waker_source(&_member);
                            let #DriverCrate::structure::NodeMut { data: _data, children: _children, .. } = _member;
                            let _kid = <#tail as #walk::RouteBelow<#parts>>::share(
                                #walk::child_store_mut::<#kind, #first, #parts>(_children),
                            );
                            (_data, _kid, _key, _branch, _addr, _source)
                        },
                    );
                    let mut _kids = #DriverCrate::driver::ProjectionVec::new();
                    for (_keys, _parted, _) in #parted.iter() {
                        _kids.push((::core::clone::Clone::clone(_keys), _parted.1));
                    }
                    let mut #values = #DriverCrate::driver::ProjectionVec::new();
                    for (_index, (_keys, (_data, _kid, _key, _branch, _addr, _source), _own)) in #parted.into_iter().enumerate() {
                        #(#prefix)*
                        #(#(#bodies)*)*
                        #inside
                        #values.push((_keys, #result, _own));
                    }
                }
            }
        };
        let code = match mode {
            // Inside another walk's closure: the members leave it through
            // a variable declared before that walk.
            Mode::Deposit => {
                decls.push(quote!(let mut #deposit_var = None;));
                // Invariant: this walk runs inside the enclosing member's
                // `BranchMatch::Below` branch, and `reach` only lets a group
                // nest in a member that is on the lend point's route, so the
                // walk of the enclosing group meets that member once and the
                // variable is filled.
                after.insert(
                    0,
                    quote!(let (#(#names,)*) = #deposit_var.expect(#SLOT_FILLED);),
                );
                quote!({
                    #walked
                    #(#finish)*
                    #deposit_var = Some((#(#names,)*));
                })
            }
            Mode::Top => quote! {
                #walked
                #(#finish)*
            },
            // The trunk shapes the members.
            Mode::Fork => walked,
        };
        GroupCode {
            before,
            decls,
            walk: code,
            after,
            values,
        }
    }

    /// Undo the nesting of the member closure's result. Each recursive
    /// call receives members with keys relative to the original anchor,
    /// even when its walk started at an intermediate trunk.
    fn finish_group(&self, index: usize, values: &Ident) -> Vec<TokenStream> {
        let group = &self.groups[index];
        let model = self.c.model;
        let walk = walk();
        let parts = parts(model);
        let path = route_type(model, group.origin, group.member);
        let route_ty = quote!(<#path as #walk::RouteWalk<#parts>>::Route);
        let suffix = format!("{}_{}", group.level, group.first);
        let forks = self.fork_subs(index);
        if forks.is_empty() {
            return self.finish_unders(index, values, &route_ty, &suffix);
        }
        let mut finish = Vec::new();
        // The walk's result is the trunk's members, then each fork's.
        let mut rest = values.clone();
        if !group.unders.is_empty() {
            let (head, next) = (
                format_ident!("_lead_{suffix}"),
                format_ident!("_forks_{suffix}"),
            );
            finish.push(quote!(let (#head, #next) = #walk::split::<#route_ty, _, _>(#rest);));
            finish.extend(self.finish_unders(index, &head, &route_ty, &suffix));
            rest = next;
        }
        for (position, &fork) in forks.iter().enumerate() {
            let fork_group = &self.groups[fork];
            let fork_suffix = format!("{}_{}", fork_group.level, fork_group.first);
            let walked = if position + 1 == forks.len() {
                rest.clone()
            } else {
                let (head, next) = (
                    format_ident!("_fork_{fork_suffix}"),
                    format_ident!("_after_{fork_suffix}"),
                );
                finish.push(quote!(let (#head, #next) = #walk::split::<#route_ty, _, _>(#rest);));
                rest = next;
                head
            };
            let joined = format_ident!("_joined_{fork_suffix}");
            finish.push(quote!(let #joined = #walk::join_keys(#walked);));
            finish.extend(self.finish_group(fork, &joined));
        }
        finish
    }

    /// The statements that shape the members in `source`, a walk of the
    /// group `index` over `route`, for each of the group's needs.
    fn finish_unders(
        &self,
        index: usize,
        source: &Ident,
        route: &TokenStream,
        suffix: &str,
    ) -> Vec<TokenStream> {
        let walk = walk();
        let names = self.groups[index]
            .unders
            .iter()
            .map(|under| &under.name)
            .collect::<Vec<_>>();
        let mut finish = Vec::new();
        let mut rest = source.clone();
        for (position, name) in names.iter().enumerate() {
            if position + 1 == names.len() {
                finish.push(quote!(let #name = #walk::finish::<#route, _>(#rest);));
            } else {
                let (head, next) = (
                    format_ident!("_head_{suffix}"),
                    format_ident!("_rest_{suffix}"),
                );
                finish.push(quote! {
                    let (#head, #next) = #walk::split::<#route, _, _>(#rest);
                    let #name = #walk::finish::<#route, _>(#head);
                });
                rest = next;
            }
        }
        finish
    }
}
