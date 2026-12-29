//! `#[derive(Numbered)]`: the type-level number of a component, or of any
//! type a generic component is generic over, for `nitori_driver`.
//!
//! The number of a type is a 64-bit hash of the crate's name, its name and
//! the place it is defined (file, line and column), with the place of every
//! macro expansion it came from: FNV-1a, then
//! the final mix of splitmix64, so names close to each other differ in
//! their high bits. It is written as a list of bits, the highest first,
//! that `nitori_driver` compares by trait resolution. A generic type mixes
//! in the numbers of its type parameters, each rotated by its position, so
//! that `Pair<A, B>` and `Pair<B, A>` differ, and so do `Wrap<Wrap<X>>` and
//! `X`; every type parameter must be `Numbered` itself. Lifetimes are
//! left out; a const parameter is refused.
//!
//! A type derived in the body of a `macro_rules!` macro has its name where
//! the macro is defined; the places of the expansions it came from tell
//! the types of two expansions apart.
//!
//! Two types of one crate given the same number are refused where the
//! second is derived. Across crates nothing is checked: two numbers are
//! the same by chance about once in 2⁶⁴.
#![feature(proc_macro_def_site, proc_macro_span)]
use std::{
    collections::HashMap,
    fmt::Write as _,
    sync::{Mutex, OnceLock},
};

use proc_macro::TokenStream;
use quote::quote;
use syn::{DeriveInput, GenericParam, parse_macro_input, parse_quote};

mod composition;
mod loans;

#[cfg(test)]
#[path = "../../nitori_hetero/src/list/macros.rs"]
mod hetero_list_macros;
#[cfg(test)]
#[path = "composition/list_value_tests.rs"]
mod list;

/// Exports the declared needs of a call, component, reaction, handler,
/// constructor, capability or contribution.
/// This preserves the impl and exposes its `Needs` or `BuildNeeds` to a
/// composition. The callback is available at the receiver's module path.
/// Pass `export` to make that callback accessible to downstream crates.
/// A module can only declare one callback per trait and receiver type name,
/// including when several impls would specialize the same generic type.
/// Other impls for that receiver and role can share the export when their
/// needs are the same as the instantiated export's needs.
/// When an impl parameter occurs more than once in the export's head, every
/// occurrence must bind to the same type, even if the registered impl's needs
/// would otherwise match.
/// The macro checks that equality when it can bind the impl's parameters
/// from its receiver and trait arguments. Rust infers parameters constrained
/// solely by the impl's bounds. If aliases in the registration hide a head
/// parameter, the macro uses the declaration without the equality check.
/// Unbound lifetimes are inferred in the check. Write the receiver's generic
/// arguments explicitly, even if they have defaults. Type or const parameters
/// that cannot be matched structurally are rejected. This includes parameters
/// available only inside a function pointer, trait object, associated type
/// projection, or const expression. Repeat each explicit lifetime or const
/// argument with the same spelling.
/// Use the receiver's definition path or its original name in its module
/// or a scope that imports the module's contents. Renamed imports are unsupported.
#[proc_macro_attribute]
pub fn export_needs(attr: TokenStream, item: TokenStream) -> TokenStream {
    let item = parse_macro_input!(item as syn::ItemImpl);
    composition::export_needs(attr.into(), item)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// Re-exports the hidden declaration callbacks alongside a `use` or `type`
/// alias item so downstream modules or crates can refer to the target by its
/// re-exported or aliased name in [`composition!`] and [`part!`].
///
/// List one or more declaration roles (`Build`, `Component`, `CallKind`,
/// `Reaction`, `HandleRequest`, `Capability`, `Contribute`, `part`). An
/// optional `from = <module_path>` overrides the module path from which the
/// hidden callbacks are imported instead of deriving it from the item's path.
///
/// The original item is preserved with its visibility, documentation, and
/// attributes, followed by one `#[doc(hidden)]` re-export per role with the
/// same visibility.
#[proc_macro_attribute]
pub fn reexport_declarations(attr: TokenStream, item: TokenStream) -> TokenStream {
    composition::reexport_declarations(attr.into(), item.into())
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// Declares a part, its construction arguments and the shares it contributes.
///
/// Use an impl header, including any generic parameters and `where` clause.
/// Inside the impl, declare `type Args` and list the part's `components` by
/// node kind. The optional `calls` and `reactions` rows also use node kinds.
/// A reaction entry has the form `Point => Reaction`. A receiver type head
/// has one exported impl per role. To use the same reaction for several points,
/// put the point in a type parameter and list each specialization separately,
/// such as `Started => Notify<Started>, Ended => Notify<Ended>`. Use separate
/// receiver types for reactions with different behavior.
///
/// Spell each node kind as the composition's `views` do. A macro that writes
/// a part for compositions of other crates takes the kinds as arguments: such
/// a composition cannot spell a kind the way the macro's `$crate` does.
///
/// In a part generic over the composition's choices `C`, write
/// `Changed => Observe<C> if C::Watch` to register the reaction only when
/// `C::Watch` is `nitori_driver::id::True`. Write `if !C::Watch` for
/// `nitori_driver::id::False`. Declare the associated type with the bound
/// `type Watch: nitori_driver::react::ReactionChoice;` on the choices trait.
/// Use the same spelling for opposite guards on a chain of reactions.
/// Each alternative must have valid needs for the shared component layout.
/// A disabled entry takes no loan and cannot fire or defer another point.
///
/// For a kind with grouped construction, write its row in `constructors`.
/// List `One<Component>` and `Group<Builder> => [OutputA, OutputB]` in
/// construction order. The output list gives the spellings to match and
/// must agree with the builder's `Build::Output`. Export the builder's
/// needs with `#[export_needs]` just as for a single component.
/// Use the same spelling when multiple parts register the same component
/// type on one node kind. For different spellings of the same type head,
/// Rust checks whether the registrations name the same type. Renaming a
/// type head can hide that relationship from the macro and lead to
/// conflicting generated `ViewField` implementations or incorrect
/// matching of needs to registrations.
/// Use consistent spellings for registrations involving opaque types, since
/// checking different spellings generates trait implementations for them.
///
/// Use `pub impl` to make the declaration callback in the part's module
/// accessible to downstream crates. Refer to the part by its definition
/// path or by its original name in its module or a scope that imports the
/// module's contents. Renamed imports are unsupported.
#[proc_macro]
pub fn part(input: TokenStream) -> TokenStream {
    composition::part(input.into())
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// Declares a composition and generates its views and loan plans.
///
/// List the concrete parts and the view of each node kind. In `views`, use
/// tree preorder: list the root first, then each child's entire subtree in
/// `NodeKind::Children` order, applying the same rule at every node.
/// A `handlers` row names the request handlers to bind. For a typed scoped loan,
/// write
/// `scoped { read [Read] on [Kind] needs [List![Ref<A>, Mut<B>]]; }`
/// after the view and handler declarations. The loan uses the same view
/// shape as a call. A declaration without a method name supplies a typed
/// borrowing plan for use by other operations.
///
/// End the declaration with an optional `budget [Type]` and an optional
/// `service [Type]`, in that order. The service implements `CallService`
/// for this composition and answers synchronous work during ordinary polls.
/// Omit it for calls that never request such work.
///
/// A loan that needs overlapping fields in successive steps can use
/// `SequentialNeeds<List![First, Second]>`. Each step is a full set of
/// needs. The caller advances through the branches in order and can fire
/// a reaction point by naming `Fire<Point>` as a branch's input.
/// A `Cap<C>` or `PartNeeds<F, Q, O>` whose declared needs hold the tree
/// between short borrows must occupy its branch on its own. The composition
/// projects those needs at the current lend point, then calls
/// `Capability::assemble` for `Cap<C>` or returns the contribution's view.
///
/// A tree loan can use `Under<A, T>` to borrow the members below the unique
/// ancestor (or the current node) carrying `A`. For each `Under`, exactly one
/// node kind must carry all the member needs. Separate `Under` loans can visit
/// the same members when their component borrows do not conflict. The path's
/// storage determines whether the loan is single, optional or keyed. Keyed
/// loans collect member views into heap storage on each loan.
///
/// Use `EachChild<A, B, T>` as the input of a plan that lends each direct
/// child of the anchor `A` in turn. The child kind is selected by the component
/// `B`. The scope's `for_each_mut` lends `T` from each child and releases it
/// before the following child, so the steps can borrow the same ancestor.
///
/// To change the lending point with `At<B, T>`, declare one selector for `B`
/// between the handlers and scoped loans, for example
/// `locators { [Hub] on [Root] => |_root, _from| KeyAddress::here(); }`.
/// Each selector reads the root and the current key route and returns a
/// typed key address. `AtTarget::Count` is sealed and currently supports only
/// `ExactlyOne`: the selector must return a live node of the declared kind
/// carrying `B`, and violating this contract panics when lending. Nodes that
/// may be absent cannot be targeted with `At`; model them as `AtMostOne`
/// children in the tree and reach them via `Under` (whose view shape is
/// `Optional`).
/// Every `At<Hub, _>` in the composition uses that selector.
///
/// `Defer<P>` records the deferred point `P` at the lend point, or at the
/// node an `At` selects. It borrows nothing, so it can stand beside other
/// needs in one list. The composition checks the reactions it runs as it
/// checks those of a `Fire<P>` at the same node: a reaction that fires or
/// defers, directly or through other points, the point it reacts to is a
/// cycle, reported at the need.
///
/// `Mut`, `Ref`, `WakerOf` and the anchors of `Under` and `EachChild`
/// first match the registered spelling after type substitution. With no
/// exact match on the visible chain, a unique registration with the same
/// last path segment can supply the loan. This fallback ignores the path
/// prefix and the generic arguments when selecting a candidate.
/// The generated loan then checks type equality against the corresponding
/// type in the declared needs, so different types give a Rust type error
/// at the need. With several same-name registrations, the diagnostic lists
/// the spellings to use. An overlap diagnostic identifies a registration
/// selected by name.
/// Selecting the member kind of an `Under`, the child kind of an
/// `EachChild`, or the selector of an `At` requires the declared spelling.
///
///
/// Access components in the generated views by type.
/// Use `view.into_fields::<List![A, B]>()` to take several as disjoint mutable
/// references in the order listed. Each type can appear only once.
///
/// The composition looks up one needs declaration per role and receiver
/// type head. Two exported impls such as `impl Reaction<Started> for Notify`
/// and `impl Reaction<Ended> for Notify` collide even though Rust permits the
/// two trait impls. Export a single generic impl for `Notify<P>` and register
/// each concrete point with [`part!`], or use separate receiver types.
///
/// Write callback-bearing types at their definition paths or by their
/// original names where both their types and callbacks are in scope, such
/// as the defining module or after a glob import. Renamed imports are
/// unsupported. A facade that re-exports a type can re-export its module's
/// declarations together so the same path works for the type and callback.
#[proc_macro]
pub fn composition(input: TokenStream) -> TokenStream {
    composition::collect_parts(input.into())
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

#[doc(hidden)]
#[proc_macro]
pub fn __composition_with_driver(input: TokenStream) -> TokenStream {
    composition::collect_parts_with_driver(input.into())
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

#[doc(hidden)]
#[proc_macro]
pub fn __composition_parts(input: TokenStream) -> TokenStream {
    composition::collect_needs(input.into())
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

#[doc(hidden)]
#[proc_macro]
pub fn __composition_finish(input: TokenStream) -> TokenStream {
    composition::finish(input.into())
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

#[doc(hidden)]
#[proc_macro]
pub fn compile_loans(input: TokenStream) -> TokenStream {
    loans::expand(input.into())
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// The type-level number of a type: `nitori_driver::id::Numbered`; and,
/// the type being a component, what `At` makes of the node that has it:
/// `nitori_driver::need::AtTarget`, the one node.
#[proc_macro_derive(Numbered)]
pub fn derive_numbered(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    match numbered(input) {
        Ok(out) => out.into(),
        Err(e) => e.to_compile_error().into(),
    }
}

fn numbered(input: DeriveInput) -> syn::Result<proc_macro2::TokenStream> {
    let name = &input.ident;
    let crate_name = std::env::var("CARGO_CRATE_NAME").unwrap_or_default();
    let place = place(&crate_name, name);
    let own = mix(fnv1a(&place));
    check_unique(own, &place, name)?;

    let mut generics = input.generics.clone();
    let mut params = Vec::new();
    for p in &input.generics.params {
        match p {
            GenericParam::Type(t) => params.push(t.ident.clone()),
            GenericParam::Lifetime(_) => {}
            GenericParam::Const(c) => {
                return Err(syn::Error::new_spanned(
                    c,
                    "a const parameter has no number: `Numbered` takes types and lifetimes only",
                ));
            }
        }
    }
    let bits = bits(own);
    let number = if params.is_empty() {
        bits
    } else {
        let numbers = quote! {
            ::nitori_driver::nitori_hetero::List![
                #(<#params as ::nitori_driver::id::Numbered>::Number),*
            ]
        };
        let where_clause = generics.make_where_clause();
        for t in &params {
            where_clause
                .predicates
                .push(parse_quote!(#t: ::nitori_driver::id::Numbered));
        }
        where_clause
            .predicates
            .push(parse_quote!(#numbers: ::nitori_driver::id::MixParams));
        where_clause.predicates.push(parse_quote!(
            #bits: ::nitori_driver::id::Xor<<#numbers as ::nitori_driver::id::MixParams>::Out>
        ));
        quote!(::nitori_driver::id::Mixed<#bits, #numbers>)
    };
    let (impl_generics, ty_generics, where_clause) = generics.split_for_impl();
    let (at_impl_generics, at_ty_generics, at_where_clause) = input.generics.split_for_impl();
    Ok(quote! {
        impl #impl_generics ::nitori_driver::id::Numbered for #name #ty_generics #where_clause {
            type Number = #number;
        }
        impl #at_impl_generics ::nitori_driver::need::AtTarget
            for #name #at_ty_generics #at_where_clause
        {
            type Count = ::nitori_driver::need::ExactlyOne;
        }
    })
}

/// What the number of the type named `name` hashes: the crate's name, the
/// type's name and the place of its name, then the place of each macro
/// expansion it came from, the innermost first.
fn place(crate_name: &str, name: &syn::Ident) -> String {
    let mut place = format!("{crate_name}::{name}");
    let mut span = Some(name.span().unwrap());
    while let Some(s) = span {
        // Writing to a `String` does not fail.
        let _ = write!(place, "@{}:{}:{}", s.file(), s.line(), s.column());
        span = s.parent();
    }
    place
}

/// FNV-1a, 64 bits.
fn fnv1a(s: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// The final mix of splitmix64.
fn mix(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// The number as a list of bits, the highest first.
fn bits(h: u64) -> proc_macro2::TokenStream {
    bits_with_width(h, u64::BITS, &quote!(::nitori_driver))
}

fn bits_with_width(h: u64, width: u32, driver: &impl quote::ToTokens) -> proc_macro2::TokenStream {
    let mut out = quote!(#driver::id::BNil);
    for i in 0..width {
        let bit = if (h >> i) & 1 == 1 {
            quote!(#driver::id::B1)
        } else {
            quote!(#driver::id::B0)
        };
        out = quote!(#driver::id::BCons<#bit, #out>);
    }
    out
}

/// Refuse a number given to another type of this crate. The table lives
/// as long as the compiler process, which compiles one crate.
fn check_unique(n: u64, place: &str, name: &syn::Ident) -> syn::Result<()> {
    static SEEN: OnceLock<Mutex<HashMap<u64, String>>> = OnceLock::new();
    let mut seen = SEEN
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    match seen.get(&n) {
        Some(other) if other != place => Err(syn::Error::new_spanned(
            name,
            format!(
                "`{name}` has the number of another type of this crate ({other}); rename one of them"
            ),
        )),
        Some(_) => Err(syn::Error::new_spanned(
            name,
            "repeated Numbered derive at the same expansion location; use distinct names or separate macro invocations",
        )),
        None => {
            seen.insert(n, place.to_owned());
            Ok(())
        }
    }
}
