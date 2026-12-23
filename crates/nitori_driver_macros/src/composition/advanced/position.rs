//! Name the position of each loan that keeps the tree between short borrows.
//!
//! Such loans nest, and each one spells the positions of all the loans inside
//! it. Spelled in full, a composition would repeat the inner positions at every
//! level, in its own code and in the types of everything that uses the loans. A
//! named position is as short for an outer loan as for an inner one.

use std::collections::HashMap;

use proc_macro2::{Ident, Span, TokenStream};
use quote::{format_ident, quote};

use super::{Answers, Model};
use crate::composition::driver_crate::DriverCrate;

#[derive(Default)]
pub(in crate::composition) struct Positions {
    names: HashMap<String, Ident>,
    pub(in crate::composition) definitions: TokenStream,
}

/// The type whose `Pos` impl has the associated types `items`. Equal items
/// share one type.
pub(super) fn named(model: &Model<'_>, answers: &Answers, items: &TokenStream) -> TokenStream {
    let q = &model.composition.target;
    let mut positions = answers.positions.borrow_mut();
    let key = items.to_string();
    if let Some(name) = positions.names.get(&key) {
        return quote!(#name<#q>);
    }
    let target = &model.composition.name;
    let id = positions.names.len();
    let name = format_ident!(
        "__nitori_{target}_position_{id}",
        span = Span::from(proc_macro::Span::def_site())
    );
    let visibility = &model.nodes[0].view.visibility;
    let decl_trail = model.composition.impl_decl_trail();
    let clause = model.composition.where_clause();
    // The composition may be private although its views are public. Naming it in
    // the type keeps the impl as private as the kinds its items name.
    positions.definitions.extend(quote! {
        #[doc(hidden)]
        #[allow(dead_code, non_camel_case_types)]
        #visibility struct #name<Q>(::core::marker::PhantomData<fn() -> Q>);

        impl<#decl_trail> #DriverCrate::need::Pos for #name<#q> #clause {
            #items
        }
    });
    positions.names.insert(key, name.clone());
    quote!(#name<#q>)
}
