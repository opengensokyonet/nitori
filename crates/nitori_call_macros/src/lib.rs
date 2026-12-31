//! Code generation for operations of `nitori_call`.
//!
//! `#[capability]` turns each poll method of a capability trait into an
//! operation struct that is also its future; `#[call]` turns an async function
//! into an operation struct whose future runs the function, rewriting only the
//! `yield` expressions of its body. Both then generate the same conveniences:
//! methods on receiver accesses inside operations, and methods on hosts that
//! bind and run a call. `#[capability]` also generates methods for a trait's
//! synchronous methods, on lent accesses and on views.
use proc_macro::TokenStream;
use proc_macro2::{Span, TokenStream as Tokens};
use quote::{format_ident, quote, quote_spanned};
use syn::{
    Block, Error, Expr, FnArg, GenericArgument, GenericParam, Generics, Ident, ItemFn, ItemTrait,
    Lifetime, LifetimeParam, ParenthesizedGenericArguments, Pat, Path, PathArguments, Result,
    ReturnType, Signature, Token, TraitItem, TraitItemFn, Type, TypeBareFn, TypeParam,
    TypeParamBound, TypeReference, Visibility, WhereClause, WherePredicate, parse_macro_input,
    parse_quote, parse_quote_spanned,
    punctuated::Punctuated,
    spanned::Spanned,
    visit::{self, Visit},
    visit_mut::{self, VisitMut},
};

mod capability;
mod generics;
mod single;
use capability::expand_capability;
use generics::*;
use single::{
    call_body, expand_call, reject_access_mentions, reject_hosted_lent, require_async,
    self_shorthand,
};

mod map_io;
mod several;
mod synchronous;
#[cfg(test)]
mod tests;

fn runtime() -> Tokens {
    quote!(::nitori_call)
}

/// Generate operations and conveniences for every `poll_*` method of a
/// capability trait, and methods for its synchronous methods.
#[proc_macro_attribute]
pub fn capability(attribute: TokenStream, item: TokenStream) -> TokenStream {
    let item = parse_macro_input!(item as ItemTrait);
    let result = Options::parse(attribute).and_then(|options| expand_capability(item, options));
    result.unwrap_or_else(Error::into_compile_error).into()
}

/// Generate an operation and conveniences for an async function whose first
/// parameter is a mutable receiver access, or whose leading parameters are
/// several of them.
#[proc_macro_attribute]
pub fn call(attribute: TokenStream, item: TokenStream) -> TokenStream {
    let item = parse_macro_input!(item as ItemFn);
    let result = Options::parse(attribute).and_then(|options| expand_call(item, options));
    result.unwrap_or_else(Error::into_compile_error).into()
}

/// Derive `nitori_codec::staged::MapIo` for a struct or enum that holds IO.
///
/// Use `#[map_io(S)]` when `S` is the IO type parameter, or
/// `#[map_io(within = P)]` to delegate to the field of type `P: MapIo`.
/// Every variant must have exactly one field containing the selected parameter.
#[proc_macro_derive(MapIo, attributes(map_io))]
pub fn derive_map_io(item: TokenStream) -> TokenStream {
    let input = parse_macro_input!(item as syn::DeriveInput);
    map_io::expand(input)
        .unwrap_or_else(Error::into_compile_error)
        .into()
}

/// Preserve caller prose. Attributes such as `doc(alias = ...)` add no prose.
fn document_if_missing(attrs: &mut Vec<syn::Attribute>, doc: String) {
    if !attrs
        .iter()
        .any(|attr| attr.path().is_ident("doc") && matches!(attr.meta, syn::Meta::NameValue(_)))
    {
        attrs.push(parse_quote!(#[doc = #doc]));
    }
}

/// Where generated operation structs live.
enum Module {
    /// The macro's default.
    Default,
    /// `module = self`: the current module.
    Current,
    /// `module = name`: a new module.
    Named(Ident),
}

struct Options {
    module: Module,
    sync: bool,
    /// `yields = Type`: the item type of the function's `yield` expressions.
    yields: Option<Type>,
}
impl Options {
    fn parse(attribute: TokenStream) -> Result<Self> {
        Self::parse2(attribute.into())
    }

    fn parse2(attribute: Tokens) -> Result<Self> {
        let mut options = Options {
            module: Module::Default,
            sync: false,
            yields: None,
        };
        let parser = syn::meta::parser(|meta| {
            if meta.path.is_ident("module") {
                let value = meta.value()?;
                options.module = if value.peek(Token![self]) {
                    value.parse::<Token![self]>()?;
                    Module::Current
                } else {
                    Module::Named(value.parse()?)
                };
                Ok(())
            } else if meta.path.is_ident("sync") {
                options.sync = true;
                Ok(())
            } else if meta.path.is_ident("yields") {
                options.yields = Some(meta.value()?.parse()?);
                Ok(())
            } else {
                Err(meta
                    .error("expected `module = name`, `module = self`, `sync` or `yields = Type`"))
            }
        });
        syn::parse::Parser::parse2(parser, attribute)?;
        Ok(options)
    }
}

/// One argument after the access, or after the view and context of a poll method.
struct Argument {
    name: Ident,
    ty: Type,
}

/// Which trait bounds an access.
#[derive(Clone, Copy, PartialEq, Eq)]
enum AccessKind {
    /// `ReceiverAccess`: the operation may have to wait for a view.
    Receiver,
    /// `LentAccess`: the operation runs only in a `LentCall`.
    Lent,
}
impl AccessKind {
    fn bound(self) -> Tokens {
        let runtime = runtime();
        match self {
            AccessKind::Receiver => quote!(#runtime::ReceiverAccess),
            AccessKind::Lent => quote!(#runtime::LentAccess),
        }
    }
}

/// What a convenience trait extends: implementors of `bound`, whose family is
/// `<Self as family_trait>::family`.
struct Subject {
    bound: Tokens,
    family_trait: Tokens,
    family: Ident,
}
impl Subject {
    fn access(kind: AccessKind) -> Self {
        let runtime = runtime();
        Self {
            bound: kind.bound(),
            family_trait: quote!(#runtime::ReceiverAccess),
            family: format_ident!("Family"),
        }
    }
    fn host() -> Self {
        let runtime = runtime();
        Self {
            bound: quote!(#runtime::CallExecutor),
            family_trait: quote!(#runtime::CallExecutor),
            family: format_ident!("Receivers"),
        }
    }
}

/// What the generators need to know about one operation. Argument types,
/// predicates and the output use `Self` to mean the family.
struct Operation {
    vis: Visibility,
    name: Ident,
    struct_name: Ident,
    /// The module holding the struct, if not the current one.
    module: Option<Ident>,
    /// Lifetimes of the struct, with their bounds.
    lifetimes: Vec<LifetimeParam>,
    /// Type and const parameters of the generated traits.
    trait_generics: Generics,
    /// Type and const parameters of the generated methods.
    method_generics: Generics,
    /// Bounds the family must satisfy.
    family_bounds: Punctuated<TypeParamBound, Token![+]>,
    /// For capability operations, the trait as named from the current module.
    capability: Option<Path>,
    arguments: Vec<Argument>,
    /// The family as a parameter of the struct, when an argument's type
    /// depends on it.
    family_parameter: Option<Ident>,
    /// The type parameter naming the family, for an access written
    /// `ReceiverAccess<Family = F>`.
    family_name: Option<Ident>,
    output: Type,
    /// The item type of an emitter parameter, for operations that emit.
    yield_type: Option<Type>,
    sync: bool,
    /// Bounds the access must satisfy besides its family's, such as a
    /// trait of a crate built on accesses.
    access_bounds: Punctuated<TypeParamBound, Token![+]>,
}

/// Where generated code is placed: the macro's module, or the struct's module.
#[derive(Clone, Copy)]
enum Place {
    Outside,
    Inside,
}

impl Operation {
    fn names(&self) -> Vec<&Ident> {
        self.arguments
            .iter()
            .map(|argument| &argument.name)
            .collect()
    }
    /// Argument types with the family of the current context.
    fn types(&self, family: &Type, place: Place) -> Vec<Type> {
        self.arguments
            .iter()
            .map(|argument| self.substitute(argument.ty.clone(), family, place))
            .collect()
    }
    /// The family as named inside impls over the struct, if it is a parameter.
    fn family_parameter_type(&self) -> Option<Type> {
        let family = self.family_parameter.as_ref()?;
        Some(parse_quote!(#family))
    }
    fn capability_at(&self, place: Place) -> Option<Path> {
        let capability = self.capability.as_ref()?;
        Some(match (place, &self.module) {
            (Place::Inside, Some(_)) => parse_quote!(super::#capability),
            _ => capability.clone(),
        })
    }
    fn substitute<T: Substitutable>(&self, mut value: T, family: &Type, place: Place) -> T {
        let capability = self.capability_at(place);
        value.substitute(&mut SelfAsFamily {
            family,
            capability: capability.as_ref(),
        });
        value
    }
    /// The struct as named from outside its module.
    fn struct_path(&self) -> Tokens {
        let name = &self.struct_name;
        match &self.module {
            Some(module) => quote!(#module::#name),
            None => quote!(#name),
        }
    }
    /// Visibility of items inside the struct's module.
    fn inner_vis(&self) -> Visibility {
        match &self.module {
            Some(_) => parse_quote!(pub),
            None => self.vis.clone(),
        }
    }
    /// Type and const parameters of the traits, then of the methods.
    fn value_parameters(&self) -> Vec<&GenericParam> {
        self.trait_generics
            .params
            .iter()
            .chain(self.method_generics.params.iter())
            .collect()
    }
    fn value_arguments(&self) -> Vec<&Ident> {
        self.value_parameters()
            .into_iter()
            .map(|parameter| match parameter {
                GenericParam::Type(parameter) => &parameter.ident,
                GenericParam::Const(parameter) => &parameter.ident,
                GenericParam::Lifetime(_) => unreachable!(),
            })
            .collect()
    }
    fn lifetime_names(&self) -> Vec<&Lifetime> {
        self.lifetimes
            .iter()
            .map(|parameter| &parameter.lifetime)
            .collect()
    }
    /// Generic parameters of the struct and of impls over it, without the access.
    fn parameters(&self) -> Tokens {
        let lifetimes = &self.lifetimes;
        let values = self.value_parameters();
        let family = self.family_parameter.as_ref().map(|family| {
            let bounds = self.family_bound_tokens(Place::Inside);
            quote!(#family: #bounds,)
        });
        quote!(#(#lifetimes,)* #(#values,)* #family)
    }
    /// Generic arguments of the struct inside impls over it, without the access.
    fn arguments(&self) -> Tokens {
        let family = self.family_parameter_type();
        self.arguments_for(family.as_ref())
    }
    /// Generic arguments of the struct where its family is `family`.
    fn arguments_for(&self, family: Option<&Type>) -> Tokens {
        let lifetimes = self.lifetime_names();
        let values = self.value_arguments();
        let family = self.family_parameter.as_ref().map(|_| {
            let family = family.expect("the family of a struct with a family parameter");
            quote!(#family,)
        });
        quote!(#(#lifetimes,)* #(#values,)* #family)
    }
    /// The predicate tying an access to the struct's family parameter.
    fn access_family_predicate(&self, access: &Tokens) -> Option<Tokens> {
        let runtime = runtime();
        let family = self.family_parameter.as_ref()?;
        Some(quote!(#access: #runtime::ReceiverAccess<Family = #family>,))
    }
    fn all_predicates(&self) -> Vec<WherePredicate> {
        [&self.trait_generics, &self.method_generics]
            .into_iter()
            .flat_map(|generics| generics.where_clause.iter())
            .flat_map(|clause| clause.predicates.iter().cloned())
            .collect()
    }
    fn predicates(&self, generics: &Generics, family: &Type, place: Place) -> Vec<WherePredicate> {
        generics
            .where_clause
            .iter()
            .flat_map(|clause| clause.predicates.iter().cloned())
            .map(|predicate| self.substitute(predicate, family, place))
            .collect()
    }
    /// Predicates that do not mention the family, which the struct can carry.
    fn struct_predicates(&self) -> Vec<WherePredicate> {
        self.all_predicates()
            .into_iter()
            .filter(|predicate| !mentions(quote!(#predicate), "Self"))
            .collect()
    }
    /// Predicates of impls over family `family`.
    fn family_predicates(&self, family: &Type, place: Place) -> Vec<WherePredicate> {
        self.all_predicates()
            .into_iter()
            .map(|predicate| self.substitute(predicate, family, place))
            .collect()
    }
    fn family_bound_tokens(&self, place: Place) -> Tokens {
        let runtime = runtime();
        let bounds = match self.capability_at(place) {
            Some(capability) => vec![quote!(#capability)],
            None => self
                .family_bounds
                .iter()
                .map(|bound| quote!(#bound))
                .collect(),
        };
        quote!(#runtime::ReceiverFamily #(+ #bounds)*)
    }
    /// A hidden field keeping every lifetime and type parameter used.
    fn marker(&self) -> Option<(Tokens, Tokens)> {
        let lifetimes = self.lifetime_names();
        let types: Vec<&Ident> = self
            .value_parameters()
            .into_iter()
            .filter_map(|parameter| match parameter {
                GenericParam::Type(parameter) => Some(&parameter.ident),
                _ => None,
            })
            .chain(&self.family_parameter)
            .collect();
        if lifetimes.is_empty() && types.is_empty() {
            return None;
        }
        let vis = self.inner_vis();
        Some((
            quote! {
                #[doc(hidden)]
                #[doc = "Tracks type and lifetime parameters without storing their values."]
                #vis __marker: ::core::marker::PhantomData<fn() -> (#(&#lifetimes (),)* #(*const #types,)*)>,
            },
            quote!(__marker: ::core::marker::PhantomData,),
        ))
    }

    /// The struct, its constructor and its `Operation` implementation.
    /// `access` adds a defaulted access parameter for primitive operations.
    fn struct_definition(&self, access: bool) -> Tokens {
        let runtime = runtime();
        let vis = self.inner_vis();
        let name = &self.struct_name;
        let parameters = self.parameters();
        let arguments = self.arguments();
        let names = self.names();
        let field_family = self.family_parameter_type().unwrap_or(parse_quote!(Self));
        let types = self.types(&field_family, Place::Inside);
        let predicates = self.struct_predicates();
        let (marker, marker_init) = self.marker().unzip();
        let (access_parameter, access_field, access_init) = if access {
            (
                quote!(__A = ()),
                quote! {
                    #[doc(hidden)]
                    #[doc = "The bound receiver access, or `()` before the operation starts."]
                    #vis __access: __A,
                },
                quote!(__access: (),),
            )
        } else {
            Default::default()
        };
        let (family, family_parameter): (Type, Tokens) = match self.family_parameter_type() {
            Some(family) => (family, Tokens::new()),
            None => {
                let bounds = self.family_bound_tokens(Place::Inside);
                let family = self
                    .family_name
                    .clone()
                    .unwrap_or_else(|| format_ident!("__F"));
                (parse_quote!(#family), quote!(#family: #bounds))
            }
        };
        let family_predicates = self.family_predicates(&family, Place::Inside);
        let output = self.substitute(self.output.clone(), &family, Place::Inside);
        let yield_type = match &self.yield_type {
            Some(item) => self.substitute(item.clone(), &family, Place::Inside),
            None => parse_quote!(!),
        };
        let operation = self.name.to_string();
        let doc = format!("The `{operation}` operation.");
        let field_docs = names
            .iter()
            .map(|name| format!("The `{name}` argument of `{operation}`."));
        quote! {
            #[doc = #doc]
            #[must_use = "operations do nothing until started and polled"]
            #vis struct #name<#parameters #access_parameter>
            where #(#predicates,)*
            {
                #access_field
                #(#[doc = #field_docs] #vis #names: #types,)*
                #marker
            }
            #[allow(clippy::new_without_default)]
            impl<#parameters> #name<#arguments>
            where #(#predicates,)*
            {
                #[doc = "Build the operation without starting it."]
                #[allow(clippy::too_many_arguments)]
                #vis fn new(#(#names: #types),*) -> Self {
                    Self { #access_init #(#names,)* #marker_init }
                }
            }
            impl<#parameters #family_parameter> #runtime::Operation<#family> for #name<#arguments>
            where #(#family_predicates,)*
            {
                #[doc = "The final result of the operation."]
                type Output = #output;
                #[doc = "The item type, or `!` if none are emitted."]
                type Yield = #yield_type;
            }
        }
    }

    /// Parameters of a convenience trait over `subject`, whose predicates
    /// name the subject's family where the operation says `Self`.
    fn convenience_generics(&self, subject: &Subject) -> Generics {
        generics_over(
            &self.trait_generics,
            subject,
            self.capability_at(Place::Outside).as_ref(),
        )
    }

    /// Wrap definitions in the struct's module, if it has one.
    fn in_module(&self, definitions: Tokens) -> Tokens {
        match &self.module {
            Some(module) => {
                let vis = &self.vis;
                let doc = match &self.capability {
                    Some(path) => format!(
                        "Operations for the `{}` capability.",
                        path.segments[0].ident
                    ),
                    None => format!("The operation for `{}`.", self.name),
                };
                quote! {
                    #[doc = #doc]
                    #vis mod #module {
                        #[allow(unused_imports)]
                        use super::*;
                        #definitions
                    }
                }
            }
            None => definitions,
        }
    }

    /// Methods that bind a host, run the operation as a call and return its result.
    fn host_methods(&self) -> Tokens {
        let runtime = runtime();
        let family: Type = parse_quote!(<Self as #runtime::CallExecutor>::Receivers);
        let path = self.struct_path();
        let names = self.names();
        let types = self.types(&family, Place::Outside);
        let arguments = self.arguments_for(Some(&family));
        // `F::Name` of a named family is resolved by its bounds, which the
        // family of an executor does not carry; name the output through the
        // operation instead.
        let output: Type = if self.family_name.is_some() && self_shorthand(&self.output).is_some() {
            parse_quote!(<#path<#arguments> as #runtime::Operation<#family>>::Output)
        } else {
            self.substitute(self.output.clone(), &family, Place::Outside)
        };
        let mut predicates = self.predicates(&self.method_generics, &family, Place::Outside);
        // The other bounds of the access hold for the executor's slots only
        // as the family allows: the method asks for them.
        if !self.access_bounds.is_empty() {
            let bounds = self.access_bounds.iter();
            predicates.push(parse_quote!(
                for<'__s> <#family as #runtime::Receivers>::Slots<'__s>: #(#bounds)+*
            ));
        }
        host_methods(HostMethods {
            function: &self.name,
            lifetimes: &self.lifetimes,
            method_generics: &self.method_generics,
            method_predicates: &predicates,
            operation_type: quote!(#path<#arguments>),
            path,
            names: &names,
            types: &types,
            output: &output,
            sync: self.sync,
        })
    }
}

/// Host methods share a signature and forwarding rules across receiver counts.
struct HostMethods<'a, T, P> {
    function: &'a Ident,
    lifetimes: &'a [LifetimeParam],
    method_generics: &'a Generics,
    method_predicates: &'a [P],
    operation_type: Tokens,
    path: Tokens,
    names: &'a [&'a Ident],
    types: &'a [T],
    output: &'a Type,
    sync: bool,
}

fn host_methods(methods: HostMethods<'_, impl quote::ToTokens, impl quote::ToTokens>) -> Tokens {
    let HostMethods {
        function,
        lifetimes,
        method_generics,
        method_predicates,
        operation_type,
        path,
        names,
        types,
        output,
        sync,
    } = methods;
    let runtime = runtime();
    let unpin = format_ident!("{}_unpin", function);
    let method_parameters = &method_generics.params;
    let forward = turbofish(method_generics);
    let pinned_doc = format!("Start `{function}` on this pinned executor.");
    let unpin_doc = format!("Start `{function}` on this `Unpin` executor.");
    let mut methods = quote! {
        #[doc = #pinned_doc]
        fn #function<'__d, #(#lifetimes,)* #method_parameters>(
            self: ::core::pin::Pin<&'__d mut Self>,
            #(#names: #types),*
        ) -> <Self as #runtime::CallExecutor>::Execution<'__d, #operation_type>
        where #operation_type: '__d, #(#method_predicates,)*
        {
            #runtime::CallExecutor::execute(self, #path::new(#(#names),*))
        }
        #[doc = #unpin_doc]
        fn #unpin<'__d, #(#lifetimes,)* #method_parameters>(
            &'__d mut self,
            #(#names: #types),*
        ) -> <Self as #runtime::CallExecutor>::Execution<'__d, #operation_type>
        where Self: ::core::marker::Unpin, #operation_type: '__d, #(#method_predicates,)*
        {
            Self::#function #forward(::core::pin::Pin::new(self), #(#names),*)
        }
    };
    if sync {
        let sync_doc = format!("Run `{function}` synchronously on this pinned executor.");
        let sync_unpin_doc = format!("Run `{function}` synchronously on this `Unpin` executor.");
        let contract = quote! {
            ///
            /// # Panics
            ///
            /// Panics on `Pending`. The executor and every capability, including
            /// nested adapters, must stay ready. The operation itself must never
            /// wait. Any prefix already consumed or written is not rolled back.
        };
        let sync_name = format_ident!("sync_{}", function);
        let sync_unpin = format_ident!("sync_{}_unpin", function);
        methods.extend(quote! {
            // The output repeats a type of the caller's code, which cannot allow
            // the lint in here.
            #[doc = #sync_doc]
            #contract
            #[allow(clippy::type_complexity)]
            fn #sync_name<'__d, #(#lifetimes,)* #method_parameters>(
                self: ::core::pin::Pin<&'__d mut Self>,
                #(#names: #types),*
            ) -> #output
            where #operation_type: '__d, #(#method_predicates,)*
            {
                #runtime::__private::run_sync(Self::#function #forward(self, #(#names),*))
            }
            #[doc = #sync_unpin_doc]
            #contract
            #[allow(clippy::type_complexity)]
            fn #sync_unpin<'__d, #(#lifetimes,)* #method_parameters>(
                &'__d mut self,
                #(#names: #types),*
            ) -> #output
            where Self: ::core::marker::Unpin, #operation_type: '__d, #(#method_predicates,)*
            {
                #runtime::__private::run_sync(Self::#function #forward(::core::pin::Pin::new(self), #(#names),*))
            }
        });
    }
    methods
}

/// Forward type and const parameters even when the arguments do not determine them.
fn turbofish(generics: &Generics) -> Option<Tokens> {
    let names: Vec<&Ident> = generics
        .params
        .iter()
        .filter_map(|parameter| match parameter {
            GenericParam::Type(parameter) => Some(&parameter.ident),
            GenericParam::Const(parameter) => Some(&parameter.ident),
            GenericParam::Lifetime(_) => None,
        })
        .collect();
    (!names.is_empty()).then(|| quote!(::<#(#names),*>))
}

/// `generics`, whose predicates name the family of `subject` where they say
/// `Self`.
fn generics_over(generics: &Generics, subject: &Subject, capability: Option<&Path>) -> Generics {
    let Subject {
        family_trait,
        family,
        ..
    } = subject;
    let family: Type = parse_quote!(<Self as #family_trait>::#family);
    let mut generics = generics.clone();
    if let Some(clause) = &mut generics.where_clause {
        for predicate in clause.predicates.iter_mut() {
            predicate.substitute(&mut SelfAsFamily {
                family: &family,
                capability,
            });
        }
    }
    generics
}

/// A trait with conveniences, and its blanket implementation.
fn convenience_trait(
    vis: &Visibility,
    doc: String,
    name: &Ident,
    generics: &Generics,
    subject: &Subject,
    family_bounds: Tokens,
    methods: Tokens,
) -> Tokens {
    let Subject {
        bound,
        family_trait,
        family,
    } = subject;
    let (_, type_generics, _) = generics.split_for_impl();
    let parameters: Vec<&GenericParam> = generics.params.iter().collect();
    let predicates: Vec<&WherePredicate> = generics
        .where_clause
        .iter()
        .flat_map(|clause| clause.predicates.iter())
        .collect();
    quote! {
        #[doc = #doc]
        #vis trait #name<#(#parameters),*>: #bound
        where <Self as #family_trait>::#family: #family_bounds, #(#predicates,)*
        {
            #methods
        }
        impl<#(#parameters,)* __Receiver: #bound + ?Sized> #name #type_generics for __Receiver
        where <__Receiver as #family_trait>::#family: #family_bounds, #(#predicates,)*
        {}
    }
}

fn strip_raw(name: &str) -> &str {
    name.strip_prefix("r#").unwrap_or(name)
}

pub(crate) fn raw_name(ident: &Ident) -> String {
    strip_raw(&ident.to_string()).to_owned()
}

fn parse_ident(name: &str, span: Span, message: &str) -> Result<Ident> {
    let mut ident = syn::parse_str::<Ident>(name).map_err(|_| Error::new(span, message))?;
    ident.set_span(span);
    Ok(ident)
}

pub(crate) fn operation_struct_name(ident: &Ident) -> Result<Ident> {
    let camel = camel_case(&raw_name(ident));
    parse_ident(
        &camel,
        ident.span(),
        &format!(
            "derived operation struct name `{camel}` from `{ident}` is not a valid identifier; \
             rename it"
        ),
    )
}

fn camel_case(name: &str) -> String {
    strip_raw(name)
        .split('_')
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut characters = part.chars();
            let first = characters.next().unwrap().to_ascii_uppercase();
            std::iter::once(first).chain(characters).collect::<String>()
        })
        .collect()
}

fn snake_case(name: &str) -> String {
    let mut snake = String::new();
    for (index, character) in strip_raw(name).chars().enumerate() {
        if character.is_ascii_uppercase() {
            if index > 0 {
                snake.push('_');
            }
            snake.push(character.to_ascii_lowercase());
        } else {
            snake.push(character);
        }
    }
    snake
}

/// Replaces `Self` and `Self::Name` with the family of the current context.
struct SelfAsFamily<'a> {
    family: &'a Type,
    capability: Option<&'a Path>,
}
impl VisitMut for SelfAsFamily<'_> {
    fn visit_type_mut(&mut self, ty: &mut Type) {
        if let Type::Path(path) = ty
            && path.qself.is_none()
            && path
                .path
                .segments
                .first()
                .is_some_and(|segment| segment.ident == "Self")
        {
            // Rewrite nested projections before substituting the outer
            // path, so we never visit the family we just inserted.
            for segment in &mut path.path.segments {
                self.visit_path_arguments_mut(&mut segment.arguments);
            }
            let family = self.family;
            let rest: Vec<_> = path.path.segments.iter().skip(1).cloned().collect();
            *ty = match (rest.is_empty(), self.capability) {
                (true, _) => family.clone(),
                (false, Some(capability)) => parse_quote!(<#family as #capability>::#(#rest)::*),
                (false, None) => parse_quote!(#family::#(#rest)::*),
            };
            return;
        }
        visit_mut::visit_type_mut(self, ty);
    }
}

trait Substitutable {
    fn substitute(&mut self, visitor: &mut SelfAsFamily<'_>);
}
impl Substitutable for Type {
    fn substitute(&mut self, visitor: &mut SelfAsFamily<'_>) {
        visitor.visit_type_mut(self);
    }
}
impl Substitutable for WherePredicate {
    fn substitute(&mut self, visitor: &mut SelfAsFamily<'_>) {
        visitor.visit_where_predicate_mut(self);
    }
}
