//! Plans with an exclusive borrow: the values of each need.
//!
//! Owned values (keys, wakers, At selections, addresses) are computed first
//! with short shared borrows of the root node. The rows and members to lend
//! are then taken in one descent along the lend point's route, which
//! [`assemble`] generates from what this module collects.

mod assemble;

use crate::composition::driver_crate::DriverCrate;

use std::collections::BTreeMap;

use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote};

use super::{Common, chain_to, depth, field, key_value, parts, route_type, walk};
use crate::composition::{
    advanced::{
        emit::{assemble, locator_label},
        resolve::{Borrow, Column, Selection},
        selector_name,
    },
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
    },
}

/// The Unders walked from one store of an anchor on the lend point's route.
struct Group {
    level: usize,
    first: usize,
    anchor: usize,
    member: usize,
    unders: Vec<UnderLoan>,
}

struct UnderLoan {
    name: Ident,
    value: TokenStream,
    body: Vec<TokenStream>,
    early: Vec<TokenStream>,
    address: bool,
    waker: bool,
}

pub(super) struct Exclusive<'m, 'a> {
    pub(super) c: Common<'m, 'a>,
    /// Kinds from the root to the lend point.
    chain: Vec<usize>,
    /// Statements before the loan takes the root.
    early: Vec<TokenStream>,
    /// Rows lent on the lend point's route.
    columns: BTreeMap<Column, Borrow>,
    groups: Vec<Group>,
    /// Shared rows of At targets beside the lend point's route: selection,
    /// kind, label, the root's child kind above it, node variable.
    at_loans: Vec<(Ident, usize, TokenStream, usize, Ident)>,
    /// Needs of the member closure being generated.
    current: Option<UnderLoan>,
}

fn column_var(column: Column) -> Ident {
    format_ident!("_column_{}_{}", column.kind, column.slot)
}

impl<'m, 'a> Exclusive<'m, 'a> {
    pub(super) fn new(c: Common<'m, 'a>, origin: usize) -> Self {
        let chain = chain_to(c.model, origin);
        Self {
            c,
            chain,
            early: Vec::new(),
            columns: BTreeMap::new(),
            groups: Vec::new(),
            at_loans: Vec::new(),
            current: None,
        }
    }

    /// An owned value computed with a short shared borrow of the node of
    /// `kind` on the lend point's route.
    fn owned_at_lend(
        &mut self,
        kind: usize,
        value: impl FnOnce(&Ident, &Ident) -> TokenStream,
    ) -> TokenStream {
        let name = self.c.fresh("owned");
        let (node, key) = (format_ident!("_node"), format_ident!("_key"));
        let walk = walk();
        let parts = parts(self.c.model);
        let route = route_type(self.c.model, 0, kind);
        let value = value(&node, &key);
        self.early.push(quote! {
            let #name = {
                let _root = root.node_ref();
                let (#node, #key, _) = <#route as #walk::RouteWalk<#parts>>::descend_ref(_root, &(), at.route())?;
                #value
            };
        });
        quote!(#name)
    }

    /// Checks that the node an At selector chose is live, from inside a
    /// shared borrow `_root`.
    fn live_target(&self, selected: &Ident, label: &TokenStream, target: usize) -> TokenStream {
        let (node, key) = (format_ident!("_node"), format_ident!("_key"));
        self.c.locate_as(&node, &key, selected, target, label)
    }

    /// An owned value at an At target, from inside a shared borrow `_root`.
    fn owned_at_target(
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

    fn value(&mut self, selection: &Selection<'_>, place: ExclusivePlace<'_>) -> TokenStream {
        let model = self.c.model;
        if let Some(value) = self.c.context(selection) {
            return value;
        }
        match selection {
            Selection::Component(column, borrow) => match place {
                ExclusivePlace::Lend | ExclusivePlace::AnchorMember => {
                    if self.chain.get(depth(model, column.kind)) != Some(&column.kind) {
                        return self.c.refuse("component off the lend route");
                    }
                    self.columns.insert(*column, *borrow);
                    let var = column_var(*column);
                    quote!(#var)
                }
                ExclusivePlace::Member { member } => {
                    if column.kind != member {
                        return self.c.refuse("Under leaf outside its member kind");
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
                ExclusivePlace::AtInMember { .. } => self.c.refuse("Mut with At ref"),
            },
            Selection::Waker(column) => {
                let slot = column.slot;
                let waker = |node: &Ident, _: &Ident| quote!(#DriverCrate::driver::waker_source(#node).component_at(#slot));
                match place {
                    ExclusivePlace::Lend | ExclusivePlace::AnchorMember => {
                        self.owned_at_lend(column.kind, waker)
                    }
                    ExclusivePlace::At {
                        selected, label, ..
                    } => {
                        let value = self.owned_at_target(selected, label, column.kind, waker);
                        self.early_value(value)
                    }
                    ExclusivePlace::AtInMember { selected, label } => {
                        self.owned_at_target(selected, label, column.kind, waker)
                    }
                    ExclusivePlace::Member { member } => {
                        if column.kind != member {
                            return self.c.refuse("Under leaf outside its member kind");
                        }
                        if let Some(current) = &mut self.current {
                            current.waker = true;
                        }
                        quote!(_source.component_at(#slot))
                    }
                }
            }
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
                    ExclusivePlace::AtInMember { selected, label } => {
                        self.owned_at_target(selected, label, *kind, key)
                    }
                    ExclusivePlace::Member { member } if *kind == member => {
                        key_value(&quote!(_key), ty)
                    }
                    ExclusivePlace::Member { .. } => {
                        self.c.refuse("OwnKey outside its member kind")
                    }
                }
            }
            Selection::Address(kind) => match place {
                ExclusivePlace::Lend => quote!(::core::clone::Clone::clone(at)),
                ExclusivePlace::AnchorMember => {
                    let walk = walk();
                    let parts = parts(model);
                    let route = route_type(model, 0, *kind);
                    let name = self.c.fresh("owned");
                    self.early
                        .push(quote!(let #name = #walk::address::<#route, #parts>(at.route())?;));
                    quote!(#name)
                }
                ExclusivePlace::At { selected, .. } => {
                    self.early_value(quote!(::core::clone::Clone::clone(&#selected)))
                }
                ExclusivePlace::AtInMember { selected, .. } => {
                    quote!(::core::clone::Clone::clone(&#selected))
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
                let value = self.value(need, place);
                assemble(model, ty, need, value)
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
                    ExclusivePlace::Member { .. } => {
                        // Selected in a shared walk before the loan.
                        let selected = format_ident!("_selected");
                        let inner = self.value(
                            need,
                            ExclusivePlace::AtInMember {
                                selected: &selected,
                                label: &label,
                            },
                        );
                        let check =
                            (*target != 0).then(|| self.live_target(&selected, &label, *target));
                        let Some(current) = &mut self.current else {
                            unreachable!("a member place belongs to an Under")
                        };
                        let index = syn::Index::from(current.early.len());
                        current.early.push(quote!({
                            let #selected = #function(&root, _maddr.route());
                            #check
                            #inner
                        }));
                        let early = format_ident!("_e{}", current.name);
                        quote!(#early.#index)
                    }
                    _ => self.c.refuse("nested At"),
                }
            }
            Selection::Under {
                anchor,
                member,
                need,
            } => match place {
                ExclusivePlace::Lend => self.under(*anchor, *member, need),
                ExclusivePlace::At { .. } => self.c.refuse("Mut with Under in At"),
                ExclusivePlace::Member { member: outer } => {
                    self.nested_under(*anchor, *member, need, outer)
                }
                _ => self.c.refuse("nested Under"),
            },
            Selection::Requests(_)
            | Selection::Clock(_)
            | Selection::Wakes(_)
            | Selection::EmptyContribution(_) => unreachable!("contexts are handled above"),
        }
    }

    /// A shared row of an At target, found in a store of the root that no
    /// other borrow of the plan uses.
    fn at_loan(
        &mut self,
        column: Column,
        borrow: Borrow,
        selected: &Ident,
        label: &TokenStream,
        target: usize,
    ) -> TokenStream {
        let model = self.c.model;
        if borrow == Borrow::Exclusive {
            return self.c.refuse("Mut with At ref");
        }
        if column.kind == 0 {
            self.columns.insert(column, borrow);
            let var = column_var(column);
            return quote!(#var);
        }
        let first = chain_to(model, target)[1];
        if self.chain.get(1) == Some(&first) {
            return self.c.refuse("Mut with At ref");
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
                ));
                node
            }
        };
        let field = field(model, column);
        quote!(&#node.data.#field)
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
        if self.chain.get(level) != Some(&anchor) {
            return self.c.refuse("anchor off the lend route");
        }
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
        });
        let value = self.value(need, ExclusivePlace::Member { member });
        let mut loan = std::mem::replace(&mut self.current, outer).expect("set above");
        loan.value = value;
        let first = chain_to(model, member)[level + 1];
        match self
            .groups
            .iter_mut()
            .find(|group| group.level == level && group.first == first)
        {
            Some(group) if group.member == member => group.unders.push(loan),
            Some(_) => {
                self.c.refuse("Mut with nested routes");
            }
            None => self.groups.push(Group {
                level,
                first,
                anchor,
                member,
                unders: vec![loan],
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
            return self.c.refuse("nested Under anchored above its member");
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
        });
        let value = self.value(need, ExclusivePlace::Member { member });
        let loan = std::mem::replace(&mut self.current, enclosing).expect("set above");
        if loan.address || !loan.early.is_empty() {
            return self.c.refuse("nested Under member needs an address");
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
        quote!(#name)
    }
}
