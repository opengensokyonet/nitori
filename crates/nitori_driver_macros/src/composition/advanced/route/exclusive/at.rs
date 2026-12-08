//! The At targets of a plan with an exclusive borrow.
//!
//! An At selects a node by an address computed from the lend point (or from
//! an Under member). Its owned values (keys, wakers, addresses) are computed
//! before the loan with shared borrows. Rows it borrows are found in one of
//! three ways:
//!
//! - the root's rows are the lend point's route at level 0;
//! - shared rows of a target beside the lend point's route are found in a
//!   store of the root that no other borrow of the plan uses;
//! - when the At has an exclusive borrow, the loan descends along the
//!   target's route instead of the lend point's (a [`Descent`]), which needs
//!   the plan to borrow nothing else on the lend point's route.
//!
//! Inside an Under member, the At's target must be the member itself or a
//! node below it when its needs write (a runtime check in the walk before
//! the loan), and the loan walk takes the member's row, or descends from the
//! member's children to the target.

use proc_macro2::{Ident, TokenStream};
use quote::{ToTokens, format_ident, quote};

use crate::composition::driver_crate::DriverCrate;

use super::super::{Refusal, chain_to, depth, field, parts, route_type, walk};
use super::{Descent, Exclusive, ExclusivePlace, column_var};
use crate::composition::advanced::resolve::{Borrow, Column, Selection};

impl Exclusive<'_, '_> {
    /// Checks that the node an At selector chose is live, from inside a
    /// shared borrow `_root`.
    pub(super) fn live_target(
        &self,
        selected: &Ident,
        label: &TokenStream,
        target: usize,
    ) -> TokenStream {
        let (node, key) = (format_ident!("_node"), format_ident!("_key"));
        self.c.locate_as(&node, &key, selected, target, label)
    }

    /// An owned value at an At target, from inside a shared borrow `_root`.
    pub(super) fn owned_at_target(
        &mut self,
        selected: &Ident,
        label: &TokenStream,
        kind: usize,
        value: impl FnOnce(&Ident, &Ident) -> TokenStream,
    ) -> TokenStream {
        let (node, key, statement) = self.c.locate(selected, kind, label);
        let value = value(&node, &key);
        quote!({
            #statement
            #value
        })
    }

    /// A row of an At target chosen from the lend point.
    pub(super) fn at_loan(
        &mut self,
        column: Column,
        borrow: Borrow,
        selected: &Ident,
        label: &TokenStream,
        target: usize,
    ) -> TokenStream {
        let model = self.c.model;
        if column.kind == 0 {
            // The root is the same node whatever the selector chose.
            self.columns.insert(column, borrow);
            return column_var(column).into_token_stream();
        }
        if self.descent.is_none() && borrow == Borrow::Exclusive {
            if self.lend_rows || !self.groups.is_empty() || !self.at_loans.is_empty() {
                return self.c.refuse(Refusal::AtMutBesideRows);
            }
            self.chain = chain_to(model, target);
            self.descent = Some(Descent {
                selected: selected.clone(),
            });
        }
        if let Some(descent) = &self.descent {
            if descent.selected != *selected {
                return self.c.refuse(Refusal::AtMutBesideRows);
            }
            self.columns.insert(column, borrow);
            return column_var(column).into_token_stream();
        }
        let first = chain_to(model, target)[1];
        if self.chain.get(1) == Some(&first) {
            return self.c.refuse(Refusal::AtRowOnLendRoute);
        }
        let node = match self
            .at_loans
            .iter()
            .find(|loan| loan.0 == *selected && loan.1 == column.kind)
        {
            Some(loan) => loan.4.clone(),
            None => {
                let node = self.c.fresh("at_node");
                self.at_loans.push((
                    selected.clone(),
                    column.kind,
                    label.clone(),
                    first,
                    node.clone(),
                    self.c.need,
                ));
                node
            }
        };
        let field = field(model, column);
        quote!(&#node.data.#field)
    }

    /// An At in the value of an Under member, selected in the walk before
    /// the loan. Its owned values come out of that walk; rows come from the
    /// loan walk's member and from the root.
    pub(super) fn at_in_member(
        &mut self,
        member: usize,
        target: usize,
        function: Ident,
        label: TokenStream,
        need: &Selection<'_>,
    ) -> TokenStream {
        let model = self.c.model;
        let exclusive = need.is_exclusive();
        let below =
            target != member && chain_to(model, target).get(depth(model, member)) == Some(&member);
        assert!(
            !exclusive || target == member || below,
            "invariant: resolve's `check_scope` keeps the target of an At that borrows \
             exclusively inside every enclosing Under member"
        );
        let selected = format_ident!("_selected");
        let Some(current) = &mut self.current else {
            unreachable!("a member place belongs to an Under")
        };
        let index = current.early.len();
        current.early.push(TokenStream::new());
        let outer = (std::mem::take(&mut current.at_owned), current.at_index);
        current.at_index = index;
        let target_data = (exclusive && below).then(|| {
            let data = self.c.fresh("tdata");
            let copy = self.at_member_owned(quote!(::core::clone::Clone::clone(&#selected)));
            let statements = self.descend_to_target(member, target, &copy, &data);
            let Some(current) = &mut self.current else {
                unreachable!("a member place belongs to an Under")
            };
            current.body.extend(statements);
            if std::mem::replace(&mut current.children, true) {
                self.c.refuse(Refusal::MemberChildrenTwice);
            }
            data
        });
        let inner = self.value(
            need,
            ExclusivePlace::AtInMember {
                selected: &selected,
                label: &label,
                target,
                member,
                exclusive,
                target_data: target_data.as_ref(),
            },
        );
        let check = (target != 0).then(|| self.live_target(&selected, &label, target));
        let guard = exclusive.then(|| {
            let marker = self.c.marker;
            let target_kind = &self.c.model.nodes[target].view.kind;
            let inside = if below {
                let (walk, parts) = (walk(), parts(model));
                let to_member = route_type(model, 0, member);
                quote!(#walk::address::<#to_member, #parts>(#selected.route())
                    == Some(::core::clone::Clone::clone(&_maddr)))
            } else {
                quote!(#selected == _maddr)
            };
            quote! {
                assert!(
                    #inside,
                    "{} in plan `{}` for kind `{}` left an Under member's subtree",
                    #label, ::core::any::type_name::<#marker>(), ::core::any::type_name::<#target_kind>(),
                );
            }
        });
        let Some(current) = &mut self.current else {
            unreachable!("a member place belongs to an Under")
        };
        let owned = std::mem::replace(&mut current.at_owned, outer.0);
        current.at_index = outer.1;
        // Without owned values the block ends in its last statement and is
        // `()`, which its entry in the loan walk never reads.
        let values = (!owned.is_empty()).then(|| quote!((#(#owned,)*)));
        current.early[index] = quote!({
            let #selected = #function(&root, _maddr.route());
            #check
            #guard
            #values
        });
        inner
    }

    /// An owned value of the At being generated in an Under member: the
    /// early walk computes it, and the loan walk reads it from the tuple.
    pub(super) fn at_member_owned(&mut self, value: TokenStream) -> TokenStream {
        let Some(current) = &mut self.current else {
            unreachable!("a member place belongs to an Under")
        };
        let position = syn::Index::from(current.at_owned.len());
        current.at_owned.push(value);
        let early = format_ident!("_e{}", current.name);
        let index = syn::Index::from(current.at_index);
        quote!(#early.#index.#position)
    }

    /// A row read inside an At in an Under member: the root's, or the
    /// member's own when the target is the member.
    pub(super) fn at_member_column(
        &mut self,
        column: Column,
        borrow: Borrow,
        member: usize,
        target: usize,
        exclusive: bool,
        target_data: Option<&Ident>,
    ) -> TokenStream {
        let model = self.c.model;
        if column.kind == 0 && borrow == Borrow::Shared {
            self.columns.insert(column, borrow);
            return column_var(column).into_token_stream();
        }
        if let Some(data) = target_data
            && column.kind == target
        {
            let field = field(model, column);
            return match borrow {
                Borrow::Shared => quote!(&#data.#field),
                Borrow::Exclusive => quote!(&mut #data.#field),
            };
        }
        if exclusive && column.kind == member && (target == member || target_data.is_some()) {
            let field = field(model, column);
            return match borrow {
                Borrow::Shared => quote!(&_data.#field),
                Borrow::Exclusive => quote!(&mut _data.#field),
            };
        }
        self.c.refuse(Refusal::AtOutsideMember)
    }

    /// The statements that take the data of the At target below an Under
    /// member from the member's children into `data`. The check before the
    /// loan walk has seen the node live inside the member's subtree and the
    /// tree does not change before this walk, so the descent cannot miss.
    fn descend_to_target(
        &mut self,
        member: usize,
        target: usize,
        selected: &TokenStream,
        data: &Ident,
    ) -> Vec<TokenStream> {
        let model = self.c.model;
        let (walk, parts) = (walk(), parts(model));
        let to_member = route_type(model, 0, member);
        let kinds = chain_to(model, target);
        let first = depth(model, member);
        let mut rest = self.c.fresh("rest");
        let mut children = self.c.fresh("children");
        let mut statements = vec![quote! {
            let #rest = #walk::follow::<#to_member, #parts>(#selected.route())
                .expect("a selected node inside the member is below it");
            let #children = _member.children;
        }];
        for level in first..kinds.len() - 1 {
            let parent = &model.nodes[kinds[level]].view.kind;
            let child = &model.nodes[kinds[level + 1]].view.kind;
            let (node, next_rest, next_children) = (
                self.c.fresh("tnode"),
                self.c.fresh("rest"),
                self.c.fresh("children"),
            );
            let level_data = if level + 2 == kinds.len() {
                data.clone()
            } else {
                self.c.fresh("above")
            };
            statements.push(quote! {
                let (#node, #next_rest) = #walk::descend_store_mut::<#parent, #child, #parts>(
                    #walk::child_store_mut::<#parent, #child, #parts>(#children), #rest,
                ).expect("a selected node inside the member is live");
                let #DriverCrate::structure::NodeMut { data: #level_data, children: #next_children, .. } = #node;
            });
            (rest, children) = (next_rest, next_children);
        }
        statements
    }
}
