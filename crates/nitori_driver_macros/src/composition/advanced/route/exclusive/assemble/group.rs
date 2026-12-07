//! The walk of one group of Unders, and the walks of the groups anchored at
//! a member of its walk.

use crate::composition::driver_crate::DriverCrate;

use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};

use super::super::super::{chain_to, depth, field, parts, route_type, walk};
use super::super::{Exclusive, column_var};
use crate::composition::advanced::{emit::edge_storage, resolve::Borrow};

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
            self.c.refuse("Mut with rows below a walked member");
        }
        if passed || !(deeper.is_empty() || member_on_route) {
            self.c.refuse("Mut with an Under on a node a walk passes");
            return member_depth;
        }
        match at_member.iter().find(|&&other| self.is_through(other)) {
            Some(&inner) => self.reach(inner, &below),
            None => {
                if !below.is_empty() {
                    self.c.refuse("Mut with an Under on a node a walk passes");
                }
                member_depth
            }
        }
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
    /// `deeper` walked inside the member on the lend point's route. A
    /// `nested` walk runs inside the member closure of another walk, so
    /// its members go to a variable that outlives that closure.
    pub(super) fn group_code(
        &self,
        index: usize,
        deeper: &[usize],
        store: &Ident,
        route: &Ident,
        nested: bool,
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
            before.push(
                quote!(let #anchor_address = #walk::address::<#to_anchor, #parts>(at.route())?;),
            );
        }
        if group.unders.iter().any(|under| under.waker) {
            prefix.push(quote!(let _source = #DriverCrate::driver::waker_source(&_member);));
        }
        let track = if group.unders.iter().any(|under| under.address) {
            prefix.push(
                quote!(let _maddr = #walk::join::<#to_anchor, #parts, _>(&#anchor_address, _addr);),
            );
            quote!(WithAddr)
        } else {
            quote!(NoAddr)
        };
        prefix.push(quote!(let _data = _member.data;));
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
            before.push(quote! {
                let #vector = {
                    let _root = root.node_ref();
                    let (_anchor, _, _) = <#to_anchor as #walk::RouteWalk<#parts>>::descend_ref(_root, &(), at.route())?;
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
                after.push(quote!(let #data = #path.0.take()?;));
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
                after.push(quote!(let (#(#vars,)*) = #chain?;));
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
                        true,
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
        let member_values = group
            .unders
            .iter()
            .map(|under| &under.value)
            .collect::<Vec<_>>();
        // The members of several needs over one route are returned nested
        // as `(first, (second, third))` and split one need at a time.
        let route_ty = quote!(<#path as #walk::RouteWalk<#parts>>::Route);
        let result = member_values
            .iter()
            .rev()
            .fold(None, |rest, value| match rest {
                None => Some(quote!(#value)),
                Some(rest) => Some(quote!((#value, #rest))),
            })
            .expect("a group has an Under");
        let mut finish = Vec::new();
        let mut rest = values.clone();
        for (position, name) in names.iter().enumerate() {
            if position + 1 == names.len() {
                finish.push(quote!(let #name = #walk::finish::<#route_ty, _>(#rest);));
            } else {
                let (head, next) = (
                    format_ident!("_head_{suffix}"),
                    format_ident!("_rest_{suffix}"),
                );
                finish.push(quote! {
                    let (#head, #next) = #walk::split::<#route_ty, _, _>(#rest);
                    let #name = #walk::finish::<#route_ty, _>(#head);
                });
                rest = next;
            }
        }
        decls.push(quote!(let mut #slots = <#path as #walk::RouteWalk<#parts>>::slots();));
        let members = quote! {
            let #values = #walk::walk_mut::<#path, #parts, #walk::#track, _>(
                #store, #route, &mut #slots,
                |_member, _key, _branch, _addr| {
                    #(#prefix)*
                    #(#(#bodies)*)*
                    #inside
                    #result
                },
            );
            #(#finish)*
        };
        let code = if nested {
            // Inside another walk's closure: the members leave it through
            // a variable declared before that walk.
            decls.push(quote!(let mut #deposit_var = None;));
            after.insert(0, quote!(let (#(#names,)*) = #deposit_var?;));
            quote!({
                #members
                #deposit_var = Some((#(#names,)*));
            })
        } else {
            members
        };
        GroupCode {
            before,
            decls,
            walk: code,
            after,
        }
    }
}
