//! The code of a plan with an exclusive borrow: the descent along the lend
//! point's route and the walk of each group of Unders.

use crate::composition::driver_crate::DriverCrate;

use std::collections::BTreeMap;

use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};

use super::super::{depth, field, parts, route_type, walk};
use super::{Exclusive, ExclusivePlace, Group, column_var};
use crate::composition::{
    advanced::{
        emit::{edge_storage, emit_contexts, needed_contexts},
        resolve::{Borrow, Column, Plan},
    },
    list_value,
};

impl Exclusive<'_, '_> {
    pub(in crate::composition::advanced::route) fn projection(
        &mut self,
        plan: &Plan<'_>,
    ) -> TokenStream {
        let model = self.c.model;
        let values = plan
            .needs
            .iter()
            .map(|need| self.value(need, ExclusivePlace::Lend))
            .collect::<Vec<_>>();
        let values = list_value(values);
        let contexts = emit_contexts(model, &needed_contexts(&plan.needs));

        // Where each level of the lend point's route gets its row.
        let data_depth = self
            .columns
            .keys()
            .map(|column| depth(model, column.kind))
            .max();
        let through = self
            .groups
            .iter()
            .enumerate()
            .filter(|(_, group)| self.chain.get(group.level + 1) == Some(&group.first))
            .min_by_key(|(_, group)| group.level)
            .map(|(index, _)| index);
        let last = match through {
            Some(index) => {
                let group = &self.groups[index];
                let member_depth = depth(model, group.member);
                if self.groups.iter().any(|other| other.level > group.level) {
                    self.c.refuse("Mut with an Under inside another's walk");
                }
                if data_depth.is_some_and(|data| data > member_depth) {
                    self.c.refuse("Mut with rows below a walked member");
                }
                group.level
            }
            None => data_depth
                .into_iter()
                .chain(self.groups.iter().map(|group| group.level))
                .max()
                .unwrap_or(0),
        };
        if self.at_loans.iter().any(|loan| {
            self.groups
                .iter()
                .any(|group| group.level == 0 && group.first == loan.3)
        }) {
            self.c.refuse("Mut with At ref");
        }
        if !self.c.reasons.is_empty() {
            return TokenStream::new();
        }

        let walk = walk();
        let parts = parts(model);
        let q = &model.composition.target;
        let mut code = Vec::new();
        let mut group_early = Vec::new();
        code.push(quote! {
            let _n_0 = root.into_parts();
            let _r_0 = at.route();
        });
        let bind = |columns: &BTreeMap<Column, Borrow>, level: usize, data: &Ident| {
            columns
                .iter()
                .filter(|(column, _)| depth(model, column.kind) == level)
                .map(|(&column, borrow)| {
                    let var = column_var(column);
                    let field = field(model, column);
                    match borrow {
                        Borrow::Shared => quote!(let #var = &#data.#field;),
                        Borrow::Exclusive => quote!(let #var = &mut #data.#field;),
                    }
                })
                .collect::<Vec<_>>()
        };
        for level in 0..=last {
            let kind = self.chain[level];
            let kind_ty = &model.nodes[kind].view.kind;
            let node = format_ident!("_n_{level}");
            let data = format_ident!("_d_{level}");
            let children = format_ident!("_c_{level}");
            let route = format_ident!("_r_{level}");
            let groups = self
                .groups
                .iter()
                .filter(|group| group.level == level)
                .collect::<Vec<_>>();
            let descend = level < last;
            let mut stores = groups.iter().map(|group| group.first).collect::<Vec<_>>();
            if descend {
                stores.push(self.chain[level + 1]);
            }
            let mut beside = Vec::new();
            if level == 0 {
                for loan in &self.at_loans {
                    if !beside.contains(&loan.3) {
                        beside.push(loan.3);
                    }
                }
                stores.extend(&beside);
            }
            let has_data = self
                .columns
                .keys()
                .any(|column| depth(model, column.kind) == level);
            match (has_data, stores.is_empty()) {
                (true, false) => code.push(quote! {
                    let #DriverCrate::structure::NodeMut { data: #data, children: #children, .. } = #node;
                }),
                (true, true) => code.push(quote!(let #data = #node.data;)),
                (false, false) => code.push(quote!(let #children = #node.children;)),
                (false, true) => code.push(quote!(let _ = #node;)),
            }
            code.extend(bind(&self.columns, level, &data));
            let store_name = |child: usize| format_ident!("_s_{level}_{child}");
            match stores.as_slice() {
                [] => {}
                [child] => {
                    let child_ty = &model.nodes[*child].view.kind;
                    let store = store_name(*child);
                    code.push(quote! {
                        let #store = #walk::child_store_mut::<#kind_ty, #child_ty, #parts>(#children);
                    });
                }
                many => {
                    let names = many.iter().map(|&child| store_name(child));
                    let types = many.iter().map(|&child| {
                        let ty = &model.nodes[child].view.kind;
                        let storage = edge_storage(model, kind, child);
                        quote!(#DriverCrate::structure::ChildMut<'_, #storage, #ty, #DriverCrate::call::PartsOf<#q>>)
                    });
                    code.push(quote! {
                        let _stores: #DriverCrate::nitori_hetero::List![#(#types),*] =
                            #DriverCrate::nitori_hetero::list::Sculpt::sculpt(#children.into_mut()).selected;
                        let #DriverCrate::nitori_hetero::list_pat![#(#names),*] = _stores;
                    });
                }
            }
            for &child in &beside {
                let store = store_name(child);
                let shared = format_ident!("_shared_{child}");
                let route = route_type(model, 0, child);
                code.push(quote! {
                    let #shared = <#route as #walk::RouteBelow<#parts>>::share(#store);
                });
            }
            for (selected, loan_kind, label, child, node) in
                self.at_loans.iter().filter(|_| level == 0)
            {
                let shared = format_ident!("_shared_{child}");
                let route = route_type(model, 0, *loan_kind);
                let marker = self.c.marker;
                code.push(quote! {
                    let (#node, _) = #walk::locate_in_store::<#route, #parts, #marker, _>(#shared, &#selected, #label);
                });
            }
            for group in groups {
                let through = self.chain.get(level + 1) == Some(&group.first);
                let (early, walk) =
                    self.group_walk(group, through, &store_name(group.first), &route);
                group_early.extend(early);
                code.push(walk);
            }
            if descend {
                let child = self.chain[level + 1];
                let child_ty = &model.nodes[child].view.kind;
                let store = store_name(child);
                let next = format_ident!("_n_{}", level + 1);
                let next_route = format_ident!("_r_{}", level + 1);
                code.push(quote! {
                    let (#next, #next_route) = #walk::descend_store_mut::<#kind_ty, #child_ty, #parts>(#store, #route)?;
                });
            }
        }
        let early = &self.early;
        quote! {
            #DriverCrate::structure::resolve_node(&root, at.route())?;
            #(#early)*
            #(#group_early)*
            #(#code)*
            #contexts
            Some(#DriverCrate::need::LoanValues::into_view(#values))
        }
    }

    fn group_walk(
        &self,
        group: &Group,
        through: bool,
        store: &Ident,
        route: &Ident,
    ) -> (Vec<TokenStream>, TokenStream) {
        let model = self.c.model;
        let walk = walk();
        let parts = parts(model);
        let path = route_type(model, group.anchor, group.member);
        let to_anchor = route_type(model, 0, group.anchor);
        let suffix = format!("{}_{}", group.level, group.first);
        let slots = format_ident!("_slots_{suffix}");
        let chain = format_ident!("_chain_{suffix}");
        let values = format_ident!("_values_{suffix}");
        let anchor_address = format_ident!("_anchor_address_{suffix}");
        let address = group
            .unders
            .iter()
            .any(|under| under.address || !under.early.is_empty());
        let mut before = Vec::new();
        let mut iters = Vec::new();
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
            iters.push(quote!(let mut #iter = #vector.into_iter();));
        }
        // The rows of the lend point's route that this walk passes.
        let member_depth = depth(model, group.member);
        let mut after = Vec::new();
        let mut deposit = TokenStream::new();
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
            if self.chain.get(member_depth) == Some(&group.member) && !at_member.is_empty() {
                let refs = at_member.iter().map(|(column, borrow)| {
                    let field = field(model, **column);
                    match borrow {
                        Borrow::Shared => quote!(&_data.#field),
                        Borrow::Exclusive => quote!(&mut _data.#field),
                    }
                });
                let vars = at_member.iter().map(|(column, _)| column_var(**column));
                iters.push(quote!(let mut #chain = None;));
                deposit = quote! {
                    if let #walk::BranchMatch::Below(_) = _branch {
                        #chain = Some((#(#refs,)*));
                    }
                };
                after.push(quote!(let (#(#vars,)*) = #chain?;));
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
        let (result, finish) = match member_values.as_slice() {
            [value] => (
                quote!(#value),
                quote!(let #(#names)* = #walk::finish::<<#path as #walk::RouteWalk<#parts>>::Route, _>(#values);),
            ),
            _ => (
                quote!((#(#member_values),*)),
                quote!(let (#(#names),*) = #walk::finish2::<<#path as #walk::RouteWalk<#parts>>::Route, _, _>(#values);),
            ),
        };
        let code = quote! {
            #(#iters)*
            let mut #slots = <#path as #walk::RouteWalk<#parts>>::slots();
            let #values = #walk::walk_mut::<#path, #parts, #walk::#track, _>(
                #store, #route, &mut #slots,
                |_member, _key, _branch, _addr| {
                    #(#prefix)*
                    #(#(#bodies)*)*
                    #deposit
                    #result
                },
            );
            #finish
            #(#after)*
        };
        (before, code)
    }
}
