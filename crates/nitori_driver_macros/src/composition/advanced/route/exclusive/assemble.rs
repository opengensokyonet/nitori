//! The code of a plan with an exclusive borrow: the descent along the lend
//! point's route and the walk of each group of Unders.

use crate::composition::driver_crate::DriverCrate;

use std::collections::BTreeMap;

use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};

use super::super::{depth, field, parts, route_type, walk};
use super::{Exclusive, ExclusivePlace, column_var};
use crate::composition::{
    advanced::{
        emit::{emit_contexts, needed_contexts},
        resolve::{Borrow, Column, Plan},
    },
    list_value,
};

mod group;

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
        // The groups below the first walk that goes through the lend point's
        // route are walked inside its member.
        let deeper = through
            .map(|index| {
                (0..self.groups.len())
                    .filter(|&other| self.groups[other].level > self.groups[index].level)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let last = match through {
            Some(index) => {
                let reach = self.reach(index, &deeper);
                if data_depth.is_some_and(|data| data > reach) {
                    self.c.refuse("Mut with rows below a walked member");
                }
                self.groups[index].level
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
        let mut code = Vec::new();
        let mut group_early = Vec::new();
        // The loan descends along the lend point's route, or along the route
        // of the At target that has an exclusive borrow.
        let start = match &self.descent {
            Some(descent) => {
                let selected = &descent.selected;
                quote!(#selected.route())
            }
            None => quote!(at.route()),
        };
        code.push(quote! {
            let _n_0 = root.into_parts();
            let _r_0 = #start;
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
            code.extend(self.split_stores(kind, &children, &stores, &store_name));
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
            for index in (0..self.groups.len()).filter(|&i| self.groups[i].level == level) {
                let nested = if self.is_through(index) && Some(index) == through {
                    &deeper[..]
                } else {
                    &[]
                };
                let walked = self.group_code(
                    index,
                    nested,
                    &store_name(self.groups[index].first),
                    &route,
                    false,
                );
                group_early.extend(walked.before);
                code.extend(walked.decls);
                code.push(walked.walk);
                code.extend(walked.after);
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
            #contexts
            #(#code)*
            Some(#DriverCrate::need::LoanValues::into_view(#values))
        }
    }
}
