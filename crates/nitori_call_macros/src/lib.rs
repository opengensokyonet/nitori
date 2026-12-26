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
                quote!(#[doc(hidden)] #vis __access: __A,),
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
        quote! {
            #[doc = #doc]
            #[must_use = "operations do nothing until started and polled"]
            #vis struct #name<#parameters #access_parameter>
            where #(#predicates,)*
            {
                #access_field
                #(#vis #names: #types,)*
                #marker
            }
            #[allow(clippy::new_without_default)]
            impl<#parameters> #name<#arguments>
            where #(#predicates,)*
            {
                #[allow(clippy::too_many_arguments)]
                #vis fn new(#(#names: #types),*) -> Self {
                    Self { #access_init #(#names,)* #marker_init }
                }
            }
            impl<#parameters #family_parameter> #runtime::Operation<#family> for #name<#arguments>
            where #(#family_predicates,)*
            {
                type Output = #output;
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
                quote! {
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
    let mut methods = quote! {
        fn #function<'__d, #(#lifetimes,)* #method_parameters>(
            self: ::core::pin::Pin<&'__d mut Self>,
            #(#names: #types),*
        ) -> <Self as #runtime::CallExecutor>::Execution<'__d, #operation_type>
        where #operation_type: '__d, #(#method_predicates,)*
        {
            #runtime::CallExecutor::execute(self, #path::new(#(#names),*))
        }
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
        let sync_name = format_ident!("sync_{}", function);
        let sync_unpin = format_ident!("sync_{}_unpin", function);
        methods.extend(quote! {
            // The output repeats a type of the caller's code, which cannot allow
            // the lint in here.
            #[allow(clippy::type_complexity)]
            fn #sync_name<'__d, #(#lifetimes,)* #method_parameters>(
                self: ::core::pin::Pin<&'__d mut Self>,
                #(#names: #types),*
            ) -> #output
            where #operation_type: '__d, #(#method_predicates,)*
            {
                #runtime::__private::run_sync(Self::#function #forward(self, #(#names),*))
            }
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

fn expand_capability(mut item: ItemTrait, options: Options) -> Result<Tokens> {
    let runtime = runtime();
    if let Some(lifetime) = item.generics.lifetimes().next() {
        return Err(Error::new(
            lifetime.span(),
            "#[capability] does not yet support lifetime parameters of capability traits",
        ));
    }
    let module = match options.module {
        Module::Default => {
            let name = snake_case(&raw_name(&item.ident));
            let ident = parse_ident(
                &name,
                item.ident.span(),
                &format!(
                    "derived module name `{name}` is not a valid identifier; \
                     rename the trait or specify `module = ...`"
                ),
            )?;
            Some(ident)
        }
        Module::Current => None,
        Module::Named(module) => Some(module),
    };
    let ident = &item.ident;
    let (_, type_generics, _) = item.generics.split_for_impl();
    let capability: Path = parse_quote!(#ident #type_generics);
    // Generated items declare the trait's parameters without defaults.
    let mut trait_generics = item.generics.clone();
    for parameter in trait_generics.params.iter_mut() {
        match parameter {
            GenericParam::Type(parameter) => {
                parameter.eq_token = None;
                parameter.default = None;
            }
            GenericParam::Const(parameter) => {
                parameter.eq_token = None;
                parameter.default = None;
            }
            GenericParam::Lifetime(_) => {}
        }
    }
    check_supertrait_paths(&item)?;
    let mut operations = Vec::new();
    for member in &item.items {
        let TraitItem::Fn(method) = member else {
            continue;
        };
        let raw = raw_name(&method.sig.ident);
        let Some(stripped) = raw.strip_prefix("poll_") else {
            continue;
        };
        let name = parse_ident(
            stripped,
            method.sig.ident.span(),
            &format!(
                "derived operation method name `{stripped}` from `{}` is not a valid identifier; \
                 rename the method",
                method.sig.ident
            ),
        )?;
        operations.push(primitive(
            &item,
            &capability,
            &trait_generics,
            &module,
            options.sync,
            method,
            name,
        )?);
    }
    let synchronous = synchronous::methods(&item)?;
    if operations.is_empty() && synchronous.is_empty() {
        return Err(Error::new(
            item.ident.span(),
            "#[capability] found no poll_* methods and no methods taking a view",
        ));
    }
    if let Some(method) = synchronous.iter().find(|method| {
        operations
            .iter()
            .any(|(operation, ..)| operation.name == method.name)
    }) {
        let name = &method.name;
        return Err(Error::new(
            name.span(),
            format!("`{name}` is also the operation of `poll_{name}`; rename one of them"),
        ));
    }

    let mut definitions = Tokens::new();
    let mut access_methods = Tokens::new();
    let mut host_methods = Tokens::new();
    for (operation, definition, method) in &operations {
        definitions.extend(definition.clone());
        access_methods.extend(method.clone());
        host_methods.extend(operation.host_methods());
    }
    for method in &synchronous {
        access_methods.extend(method.access_method(&capability));
    }
    let vis = &item.vis;
    let bounds = quote!(#runtime::ReceiverFamily + #capability);
    let access = Subject::access(AccessKind::Receiver);
    let host = Subject::host();
    let mut generated = match operations.first() {
        Some((first, ..)) => first.in_module(definitions),
        None => Tokens::new(),
    };
    generated.extend(convenience_trait(
        vis,
        &format_ident!("{}Ext", item.ident),
        &generics_over(&trait_generics, &access, Some(&capability)),
        &access,
        bounds.clone(),
        access_methods,
    ));
    if !operations.is_empty() {
        generated.extend(convenience_trait(
            vis,
            &format_ident!("{}HostExt", item.ident),
            &generics_over(&trait_generics, &host, Some(&capability)),
            &host,
            bounds.clone(),
            host_methods,
        ));
    }
    generated.extend(synchronous::view_trait(
        &item,
        &trait_generics,
        &capability,
        &bounds,
        &synchronous,
    ));
    item.attrs
        .retain(|attribute| !attribute.path().is_ident("capability"));
    Ok(quote! {
        #item
        #generated
    })
}

/// A primitive operation: its description, struct and future, and the access
/// method that builds the future.
fn primitive(
    item: &ItemTrait,
    capability: &Path,
    trait_generics: &Generics,
    module: &Option<Ident>,
    sync: bool,
    method: &TraitItemFn,
    name: Ident,
) -> Result<(Operation, Tokens, Tokens)> {
    let runtime = runtime();
    let signature = &method.sig;
    let mut inputs = signature.inputs.iter();
    let (Some(FnArg::Typed(_)), Some(FnArg::Typed(_))) = (inputs.next(), inputs.next()) else {
        return Err(Error::new(
            signature.span(),
            "a poll method takes the view and the context first",
        ));
    };
    // The view and the context come first.
    let mut arguments = arguments(inputs, 2)?;
    let lifetimes = name_lifetimes(&mut arguments, &[], Vec::new());
    let family_parameter = family_parameter(&arguments, &item.generics, None)?;
    let output = poll_output(&signature.output)?;

    // The view lifetime and `Self: 'view` belong to the poll, not the operation.
    let mut method_generics = Generics {
        params: signature
            .generics
            .params
            .iter()
            .filter(|parameter| !matches!(parameter, GenericParam::Lifetime(_)))
            .cloned()
            .collect(),
        ..Generics::default()
    };
    if let Some(clause) = &signature.generics.where_clause {
        let predicates: Punctuated<WherePredicate, Token![,]> = clause
            .predicates
            .iter()
            .filter(|predicate| !bounds_self(predicate))
            .cloned()
            .collect();
        if !predicates.is_empty() {
            method_generics.where_clause = Some(parse_quote!(where #predicates));
        }
    }
    let operation = Operation {
        vis: item.vis.clone(),
        struct_name: operation_struct_name(&name)?,
        name,
        module: module.clone(),
        lifetimes,
        trait_generics: trait_generics.clone(),
        method_generics,
        family_bounds: Punctuated::new(),
        capability: Some(capability.clone()),
        arguments,
        family_parameter,
        family_name: None,
        output,
        yield_type: None,
        sync,
        access_bounds: Punctuated::new(),
    };

    let struct_name = &operation.struct_name;
    let poll = &signature.ident;
    let forward = turbofish(&signature.generics);
    let parameters = operation.parameters();
    let arguments = operation.arguments();
    let names = operation.names();
    let inside = operation
        .capability_at(Place::Inside)
        .expect("primitive operations have a capability");
    let access_family: Type = parse_quote!(<__A as #runtime::ReceiverAccess>::Family);
    let struct_predicates = operation.struct_predicates();
    let predicates = operation.family_predicates(&access_family, Place::Inside);
    let access_predicate = operation.access_family_predicate(&quote!(__A));
    let output = operation.substitute(operation.output.clone(), &access_family, Place::Inside);
    let (_, marker_init) = operation.marker().unzip();
    let bindings = operation.arguments.iter().map(|argument| {
        let name = &argument.name;
        match &argument.ty {
            Type::Reference(reference) if reference.mutability.is_some() => {
                quote!(let #name = &mut *__this.#name;)
            }
            Type::Reference(_) => quote!(let #name = __this.#name;),
            ty => quote_spanned!(ty.span() =>
                #[allow(clippy::clone_on_copy)]
                let #name = ::core::clone::Clone::clone(&__this.#name);
            ),
        }
    });
    let mut definition = operation.struct_definition(true);
    definition.extend(quote! {
        impl<'__s, #parameters __A> #runtime::Start<'__s, __A> for #struct_name<#arguments>
        where
            __A: #runtime::ReceiverAccess,
            #access_predicate
            <__A as #runtime::ReceiverAccess>::Family: #inside,
            #(#predicates,)*
        {
            type Fut = #struct_name<#arguments __A>;
            fn start(
                self,
                __io: __A,
                _: #runtime::Emitter<'__s, !>,
            ) -> Self::Fut {
                #struct_name { __access: __io, #(#names: self.#names,)* #marker_init }
            }
        }
        // Fields are never pinned; the future only reborrows them.
        impl<#parameters __A> ::core::marker::Unpin for #struct_name<#arguments __A>
        where #(#struct_predicates,)*
        {}
        impl<#parameters __A> ::core::future::Future for #struct_name<#arguments __A>
        where
            __A: #runtime::ReceiverAccess,
            #access_predicate
            <__A as #runtime::ReceiverAccess>::Family: #inside,
            #(#predicates,)*
        {
            type Output = #output;
            fn poll(
                self: ::core::pin::Pin<&mut Self>,
                __cx: &mut ::core::task::Context<'_>,
            ) -> ::core::task::Poll<Self::Output> {
                let __this = ::core::pin::Pin::get_mut(self);
                #(#bindings)*
                #runtime::ReceiverAccess::poll_access(&mut __this.__access, __cx, move |__access, __cx| {
                    <<__A as #runtime::ReceiverAccess>::Family as #inside>::#poll #forward(
                        __access.into_pin(), __cx, #(#names),*
                    )
                })
            }
        }
    });

    let self_family: Type = parse_quote!(<Self as #runtime::ReceiverAccess>::Family);
    let types = operation.types(&self_family, Place::Outside);
    let lifetimes = &operation.lifetimes;
    let method_parameters = &operation.method_generics.params;
    let method_predicates =
        operation.predicates(&operation.method_generics, &self_family, Place::Outside);
    let path = operation.struct_path();
    let name = &operation.name;
    let method_arguments = operation.arguments_for(Some(&self_family));
    let method = quote! {
        fn #name<#(#lifetimes,)* '__a, #method_parameters>(
            &'__a mut self,
            #(#names: #types),*
        ) -> #path<#method_arguments &'__a mut Self>
        where Self: ::core::marker::Sized, #(#method_predicates,)*
        {
            #path { __access: self, #(#names,)* #marker_init }
        }
    };
    Ok((operation, definition, method))
}

fn expand_call(mut item: ItemFn, options: Options) -> Result<Tokens> {
    let mut generics = item.sig.generics.clone();
    let mut inputs = item.sig.inputs.iter();
    let Some(FnArg::Typed(input)) = inputs.next() else {
        call_body(&mut item.block, &options)?;
        require_async(&item.sig)?;
        return Err(Error::new(
            item.sig.span(),
            "the first parameter must be a mutable receiver access",
        ));
    };
    // Later access errors take precedence over body errors. Defer a malformed
    // first access until after checking the body, asyncness and other arguments.
    let taken = match take_access_bounds(&input.ty, &mut generics, &[]) {
        Ok(first) => {
            let mut accesses = several::take_accesses(&item, &mut generics, first)?;
            if accesses.len() > 1 {
                return several::expand(item, options, accesses, generics);
            }
            // The first access seeded the list.
            Ok(accesses.remove(0))
        }
        Err(error) => Err(error),
    };
    let emitter = call_body(&mut item.block, &options)?;
    require_async(&item.sig)?;
    let arguments = arguments(inputs, 1)?;
    let access = taken?;
    reject_hosted_lent(&options, access.kind, input.ty.span())?;
    let access_kind = access.kind;
    let runtime = runtime();
    let Call {
        operation,
        turbofish,
    } = call_signature(&item, &options, access, generics, arguments)?;
    let definition = call_definition(&operation, access_kind, turbofish);
    let access_methods = call_access_methods(&operation);
    let camel = &operation.struct_name;
    let bounds = operation.family_bound_tokens(Place::Outside);
    let access = Subject::access(access_kind);
    let access_trait = convenience_trait(
        &operation.vis,
        &format_ident!("{}Ext", camel),
        &operation.convenience_generics(&access),
        &access,
        bounds.clone(),
        access_methods,
    );
    // A lent operation needs a view on every poll, which no executor promises.
    let host_trait = (access_kind == AccessKind::Receiver).then(|| {
        let host = Subject::host();
        convenience_trait(
            &operation.vis,
            &format_ident!("{}HostExt", camel),
            &operation.convenience_generics(&host),
            &host,
            bounds,
            operation.host_methods(),
        )
    });
    // The function itself takes the emitter last.
    if let Some(yields) = &options.yields {
        item.sig
            .inputs
            .push(parse_quote!(#emitter: &mut #runtime::Emitter<'_, #yields>));
    }
    Ok(quote! {
        #item
        #definition
        #access_trait
        #host_trait
    })
}

/// Rewrite declared yields with the hygienic emitter parameter.
fn call_body(block: &mut Block, options: &Options) -> Result<Ident> {
    let emitter = Ident::new("__emitter", Span::mixed_site());
    match &options.yields {
        Some(_) => RewriteYield { emitter: &emitter }.visit_block_mut(block),
        None => reject_undeclared_yield(block)?,
    }
    Ok(emitter)
}

struct Call {
    operation: Operation,
    turbofish: Option<Tokens>,
}

fn call_signature(
    item: &ItemFn,
    options: &Options,
    taken: AccessBounds,
    mut generics: Generics,
    mut arguments: Vec<Argument>,
) -> Result<Call> {
    let signature = &item.sig;
    let mut yield_type = options.yields.clone();
    let AccessBounds {
        access: access_name,
        kind: _,
        bounds: family_bounds,
        family: family_name,
        extra: access_bounds,
    } = taken;
    // The other bounds are stated for each access the operation runs on, by
    // their own words.
    for name in family_name.iter().chain(&access_name) {
        if let Some(bound) = access_bounds
            .iter()
            .find(|bound| mentions(quote!(#bound), &name.to_string()))
        {
            return Err(Error::new(
                bound.span(),
                format!("the other bounds of the access may not mention `{name}`"),
            ));
        }
    }
    // Explicit arguments for calling the function from the operation's future.
    let turbofish: Vec<Tokens> = signature
        .generics
        .params
        .iter()
        .filter_map(|parameter| match parameter {
            GenericParam::Type(parameter) if Some(&parameter.ident) == access_name.as_ref() => {
                Some(quote!(__A))
            }
            GenericParam::Type(parameter) => {
                let ident = &parameter.ident;
                Some(quote!(#ident))
            }
            GenericParam::Const(parameter) => {
                let ident = &parameter.ident;
                Some(quote!(#ident))
            }
            GenericParam::Lifetime(_) => None,
        })
        .collect();

    let mut output: Type = match &signature.output {
        ReturnType::Default => parse_quote!(()),
        ReturnType::Type(_, ty) => (**ty).clone(),
    };
    if let Some(family) = &family_name {
        let mut replace = NamedFamilyAsSelf { family };
        replace.visit_type_mut(&mut output);
        if let Some(item) = &mut yield_type {
            replace.visit_type_mut(item);
        }
        if let Some(clause) = &mut generics.where_clause {
            for predicate in clause.predicates.iter_mut() {
                replace.visit_where_predicate_mut(predicate);
            }
        }
        for argument in &mut arguments {
            replace.visit_type_mut(&mut argument.ty);
        }
        // Conveniences name the family as a projection, on which `F::Name`
        // does not resolve.
        let rest = &generics.where_clause;
        let shorthand = arguments
            .iter()
            .find_map(|argument| self_shorthand(&argument.ty))
            .or_else(|| rest.as_ref().and_then(self_shorthand_in));
        if let Some(span) = shorthand {
            return Err(Error::new(
                span,
                format!(
                    "in arguments and where clauses, name an associated type of the family \
                     with its trait, as in `<{family} as Trait>::Name`"
                ),
            ));
        }
    }
    if let Some(access_name) = &access_name {
        let self_ident = Ident::new("Self", Span::call_site());
        replace_access_family_in_signature(
            access_name,
            &self_ident,
            &mut output,
            &mut yield_type,
            &mut generics.where_clause,
        )?;
        let mut replace = ReplaceAccessFamily {
            access: access_name,
            target: &self_ident,
        };
        for argument in &mut arguments {
            replace.visit_type_mut(&mut argument.ty);
            let ty = &argument.ty;
            if mentions(quote!(#ty), &access_name.to_string()) {
                return Err(Error::new(
                    ty.span(),
                    format!(
                        "operation arguments may mention the access only as `{access_name}::Family`"
                    ),
                ));
            }
        }
    }

    // Lifetimes belong to the struct; argument-position `impl Trait` becomes
    // a parameter of the struct and of the access method.
    let lifetimes = call_lifetimes(&mut arguments, &mut generics, &output, yield_type.as_ref());
    let anonymous = name_impl_traits(&mut arguments);
    let family_parameter = family_parameter(&arguments, &signature.generics, family_name.as_ref())?;
    let (trait_generics, mut method_generics) = split_generics(generics, &family_bounds);
    method_generics
        .params
        .extend(anonymous.into_iter().map(GenericParam::Type));

    let module = match &options.module {
        Module::Default | Module::Current => None,
        Module::Named(module) => Some(module.clone()),
    };
    let operation = Operation {
        vis: item.vis.clone(),
        name: signature.ident.clone(),
        struct_name: operation_struct_name(&signature.ident)?,
        module,
        lifetimes,
        trait_generics,
        method_generics,
        family_bounds,
        capability: None,
        arguments,
        family_parameter,
        family_name,
        output,
        yield_type,
        sync: options.sync,
        access_bounds,
    };

    let turbofish = (!turbofish.is_empty()).then(|| quote!(::<#(#turbofish),*>));
    Ok(Call {
        operation,
        turbofish,
    })
}

fn call_definition(
    operation: &Operation,
    access_kind: AccessKind,
    turbofish: Option<Tokens>,
) -> Tokens {
    let runtime = runtime();
    let function = &operation.name;
    let function_path = match &operation.module {
        Some(_) => quote!(super::#function),
        None => quote!(#function),
    };
    let struct_name = &operation.struct_name;
    let parameters = operation.parameters();
    let arguments = operation.arguments();
    let names = operation.names();
    let access_family: Type = parse_quote!(<__A as #runtime::ReceiverAccess>::Family);
    let access_bound = access_kind.bound();
    let bounds = operation.family_bound_tokens(Place::Inside);
    // A named family is a parameter of the impl, constrained by the access,
    // so that `F::Name` resolves as in the function.
    let (start_family, family_impl_parameter, family_equality): (Type, Tokens, Tokens) =
        match (&operation.family_name, &operation.family_parameter) {
            (Some(family), None) => (
                parse_quote!(#family),
                quote!(#family: #bounds),
                quote!(__A: #runtime::ReceiverAccess<Family = #family>,),
            ),
            (Some(family), Some(_)) => (parse_quote!(#family), Tokens::new(), Tokens::new()),
            (None, _) => (access_family.clone(), Tokens::new(), Tokens::new()),
        };
    let predicates = operation.family_predicates(&start_family, Place::Inside);
    let access_predicate = operation.access_family_predicate(&quote!(__A));
    let extra_bounds: Vec<&TypeParamBound> = operation.access_bounds.iter().collect();
    let mut definition = operation.struct_definition(false);
    let (emitter_type, emitter_argument) = match &operation.yield_type {
        Some(item) => (
            operation.substitute(item.clone(), &start_family, Place::Inside),
            quote!(&mut __emitter),
        ),
        None => (parse_quote!(!), Tokens::new()),
    };
    definition.extend(quote! {
        impl<'__s, #parameters __A, #family_impl_parameter> #runtime::Start<'__s, __A> for #struct_name<#arguments>
        where
            __A: #access_bound #(+ #extra_bounds)*,
            #access_predicate
            #family_equality
            <__A as #runtime::ReceiverAccess>::Family: #bounds,
            #(#predicates,)*
        {
            type Fut = impl ::core::future::Future<
                Output = <Self as #runtime::Operation<#start_family>>::Output,
            >;
            #[allow(unused_mut, unused_variables)]
            fn start(
                self,
                __io: __A,
                __emitter: #runtime::Emitter<'__s, #emitter_type>,
            ) -> Self::Fut {
                async move {
                    let mut __io = __io;
                    let mut __emitter = __emitter;
                    #function_path #turbofish(&mut __io, #(self.#names,)* #emitter_argument).await
                }
            }
        }
    });
    operation.in_module(definition)
}

fn call_access_methods(operation: &Operation) -> Tokens {
    let runtime = runtime();
    let function = &operation.name;
    let names = operation.names();
    let extra_bounds: Vec<_> = operation.access_bounds.iter().collect();
    let self_family: Type = parse_quote!(<Self as #runtime::ReceiverAccess>::Family);
    let types = operation.types(&self_family, Place::Outside);
    let lifetimes = &operation.lifetimes;
    let method_parameters = &operation.method_generics.params;
    let method_predicates =
        operation.predicates(&operation.method_generics, &self_family, Place::Outside);
    let path = operation.struct_path();
    let arguments = operation.arguments_for(Some(&self_family));
    // The operation runs on `&mut Self`, which must satisfy the other bounds.
    let extra_predicate =
        (!extra_bounds.is_empty()).then(|| quote!(&'__a mut Self: #(#extra_bounds)+*,));
    match &operation.yield_type {
        // An emitting child has a cell of its own for its items.
        Some(_) => quote! {
            fn #function<#(#lifetimes,)* '__a, #method_parameters>(
                &'__a mut self,
                #(#names: #types),*
            ) -> #runtime::Child<&'__a mut Self, #path<#arguments>>
            where Self: ::core::marker::Sized, #extra_predicate #(#method_predicates,)*
            {
                #runtime::Child::new(#path::new(#(#names),*), self)
            }
        },
        None => quote! {
            fn #function<#(#lifetimes,)* '__a, #method_parameters>(
                &'__a mut self,
                #(#names: #types),*
            ) -> <#path<#arguments> as #runtime::Start<'static, &'__a mut Self>>::Fut
            where Self: ::core::marker::Sized, #extra_predicate #(#method_predicates,)*
            {
                #runtime::Start::start(#path::new(#(#names),*), self, #runtime::__private::detached())
            }
        },
    }
}

/// `sync` generates host methods, which a lent operation does not have.
fn reject_hosted_lent(options: &Options, kind: AccessKind, span: Span) -> Result<()> {
    if options.sync && kind == AccessKind::Lent {
        return Err(Error::new(
            span,
            "`sync` runs an operation on an executor; one written for `LentAccess` runs only \
             in a `LentCall`",
        ));
    }
    Ok(())
}

/// Parameters named by the family bounds belong to the generated traits, the
/// rest to their methods, so callers can still name them with turbofish.
fn split_generics(
    generics: Generics,
    family_bounds: &Punctuated<TypeParamBound, Token![+]>,
) -> (Generics, Generics) {
    let mut named = Vec::new();
    collect_names(quote!(#family_bounds), &mut named);
    let name_of = |parameter: &GenericParam| match parameter {
        GenericParam::Type(parameter) => parameter.ident.to_string(),
        GenericParam::Const(parameter) => parameter.ident.to_string(),
        GenericParam::Lifetime(parameter) => parameter.lifetime.to_string(),
    };
    let (trait_parameters, method_parameters): (Vec<_>, Vec<_>) = generics
        .params
        .into_iter()
        .partition(|parameter| named.contains(&name_of(parameter)));
    let method_names: Vec<String> = method_parameters.iter().map(name_of).collect();
    let (mut trait_predicates, mut method_predicates) = (Punctuated::new(), Punctuated::new());
    for predicate in generics
        .where_clause
        .into_iter()
        .flat_map(|clause| clause.predicates)
    {
        let mut mentioned = Vec::new();
        collect_names(quote!(#predicate), &mut mentioned);
        let lifetime_only = matches!(predicate, WherePredicate::Lifetime(_));
        if lifetime_only || mentioned.iter().any(|name| method_names.contains(name)) {
            method_predicates.push(predicate);
        } else {
            trait_predicates.push(predicate);
        }
    }
    let build = |parameters: Vec<GenericParam>,
                 predicates: Punctuated<WherePredicate, Token![,]>| Generics {
        params: parameters.into_iter().collect(),
        where_clause: (!predicates.is_empty()).then(|| parse_quote!(where #predicates)),
        ..Generics::default()
    };
    (
        build(trait_parameters, trait_predicates),
        build(method_parameters, method_predicates),
    )
}

fn collect_names(tokens: Tokens, names: &mut Vec<String>) {
    let mut previous_apostrophe = false;
    for tree in tokens {
        match tree {
            proc_macro2::TokenTree::Group(group) => collect_names(group.stream(), names),
            proc_macro2::TokenTree::Ident(ident) => {
                names.push(if previous_apostrophe {
                    format!("'{ident}")
                } else {
                    ident.to_string()
                });
            }
            proc_macro2::TokenTree::Punct(punct) => {
                previous_apostrophe = punct.as_char() == '\'';
                continue;
            }
            proc_macro2::TokenTree::Literal(_) => {}
        }
        previous_apostrophe = false;
    }
}

/// Rejects `yield` in the body of an operation that declares no item type.
fn reject_undeclared_yield(block: &Block) -> Result<()> {
    let mut find = FindYield(None);
    find.visit_block(block);
    match find.0 {
        Some(span) => Err(Error::new(
            span,
            "declare the item type of `yield` with `#[call(yields = Type)]`",
        )),
        None => Ok(()),
    }
}

/// Rejects `#[call]` on a function that is not `async`.
fn require_async(signature: &Signature) -> Result<()> {
    match signature.asyncness {
        Some(_) => Ok(()),
        None => Err(Error::new(
            signature.span(),
            "#[call] applies to async functions",
        )),
    }
}

/// Rejects an output, item type or where clause that names `access` other
/// than as `access::Family`, once that form has been replaced.
fn reject_access_mentions(
    access: &Ident,
    output: &Type,
    item: Option<&Type>,
    rest: &Option<WhereClause>,
) -> Result<()> {
    for (tokens, what) in [
        (quote!(#output), "the output"),
        (quote!(#item), "the item type"),
        (quote!(#rest), "the where clause"),
    ] {
        if mentions(tokens, &access.to_string()) {
            return Err(Error::new(
                access.span(),
                format!("{what} may mention the access only as `{access}::Family`"),
            ));
        }
    }
    Ok(())
}

fn mentions(tokens: Tokens, name: &str) -> bool {
    let name = strip_raw(name);
    let mut names = Vec::new();
    collect_names(tokens, &mut names);
    names.iter().any(|candidate| strip_raw(candidate) == name)
}

/// Remove the access type from `generics`; return its name, if it has one,
/// the family's bounds, and the family's type parameter, if it is named.
///
/// Accepted forms: `&mut impl ReceiverAccess<Family: Bounds>`, or `&mut A`
/// where `A` is bounded by `ReceiverAccess<Family: Bounds>`; in either,
/// `Family = F` with `F: Bounds` a type parameter of the function, which is
/// removed from `generics` as well unless an access of `earlier` shares it
/// and keeps its bounds. `LentAccess` may stand for `ReceiverAccess`.
fn take_access_bounds(
    ty: &Type,
    generics: &mut Generics,
    earlier: &[AccessBounds],
) -> Result<AccessBounds> {
    let (access, kind, bound, extra) = take_access(ty, generics)?;
    match bound {
        FamilyBound::Bounds(bounds) => Ok(AccessBounds {
            access,
            kind,
            bounds,
            family: None,
            extra,
        }),
        FamilyBound::Named(family)
            if earlier
                .iter()
                .any(|access| access.family.as_ref() == Some(&family)) =>
        {
            Ok(AccessBounds {
                access,
                kind,
                bounds: Punctuated::new(),
                family: Some(family),
                extra,
            })
        }
        FamilyBound::Named(family) => {
            let bounds = take_type_parameter(generics, &family).ok_or_else(|| {
                Error::new(
                    family.span(),
                    "the family must be a type parameter of this function, bounded by the \
                     capabilities the operation uses",
                )
            })?;
            Ok(AccessBounds {
                access,
                kind,
                bounds,
                family: Some(family),
                extra,
            })
        }
    }
}

/// What the access of an operation says.
struct AccessBounds {
    /// The access type's name, if it has one.
    access: Option<Ident>,
    /// Which trait bounds it.
    kind: AccessKind,
    /// The bounds of the family.
    bounds: Punctuated<TypeParamBound, Token![+]>,
    /// The family's type parameter, if it is named.
    family: Option<Ident>,
    /// The access's trait bounds besides the access trait.
    extra: Punctuated<TypeParamBound, Token![+]>,
}

/// Remove type parameter `ident` from `generics`; return its bounds, from its
/// declaration and the where clause.
fn take_type_parameter(
    generics: &mut Generics,
    ident: &Ident,
) -> Option<Punctuated<TypeParamBound, Token![+]>> {
    let position = generics
        .params
        .iter()
        .position(|parameter| matches!(parameter, GenericParam::Type(t) if t.ident == *ident))?;
    let parameters: Vec<GenericParam> = generics.params.iter().cloned().collect();
    let GenericParam::Type(parameter) = &parameters[position] else {
        unreachable!()
    };
    let mut bounds: Punctuated<TypeParamBound, Token![+]> = parameter.bounds.clone();
    generics.params = parameters
        .into_iter()
        .enumerate()
        .filter(|(index, _)| *index != position)
        .map(|(_, parameter)| parameter)
        .collect();
    if let Some(clause) = &mut generics.where_clause {
        let mut kept = Punctuated::new();
        for predicate in clause.predicates.iter() {
            match predicate {
                WherePredicate::Type(typed) if is_ident(&typed.bounded_ty, ident) => {
                    bounds.extend(typed.bounds.iter().cloned());
                }
                other => kept.push(other.clone()),
            }
        }
        clause.predicates = kept;
        if clause.predicates.is_empty() {
            generics.where_clause = None;
        }
    }
    Some(bounds)
}

/// Remove the access type from `generics`; return its name, if it has one,
/// which trait bounds it, how it bounds its family, and its other trait
/// bounds.
fn take_access(ty: &Type, generics: &mut Generics) -> Result<TakenAccess> {
    let Type::Reference(reference) = ty else {
        return Err(Error::new(
            ty.span(),
            "the access must be a mutable reference",
        ));
    };
    if reference.mutability.is_none() {
        return Err(Error::new(
            ty.span(),
            "the access must be a mutable reference",
        ));
    }
    // `&mut (impl A + B)` is written with parentheses.
    let mut elem = &*reference.elem;
    while let Type::Paren(syn::TypeParen { elem: inner, .. }) = elem {
        elem = inner;
    }
    match elem {
        Type::ImplTrait(bounds) => {
            let (kind, bound) = family_bounds(&bounds.bounds, ty)?;
            Ok((None, kind, bound, other_bounds(&bounds.bounds)))
        }
        Type::Path(path) if path.qself.is_none() && path.path.get_ident().is_some() => {
            let ident = path.path.get_ident().unwrap().clone();
            let bounds = take_type_parameter(generics, &ident).ok_or_else(|| {
                Error::new(
                    ty.span(),
                    "the access type must be a parameter of this function",
                )
            })?;
            let (kind, bound) = family_bounds(&bounds, ty)?;
            Ok((Some(ident), kind, bound, other_bounds(&bounds)))
        }
        _ => Err(Error::new(
            ty.span(),
            "the access must be `&mut impl ReceiverAccess<..>`, `&mut impl LentAccess<..>` or \
             `&mut A`",
        )),
    }
}

/// The name, kind, family bound and other bounds of an access.
type TakenAccess = (
    Option<Ident>,
    AccessKind,
    FamilyBound,
    Punctuated<TypeParamBound, Token![+]>,
);

/// How an access bounds its family.
enum FamilyBound {
    /// `ReceiverAccess<Family: Bounds>`.
    Bounds(Punctuated<TypeParamBound, Token![+]>),
    /// `ReceiverAccess<Family = F>`, naming the family.
    Named(Ident),
}

/// The access trait `bound` names, by the last segment of its path, and that
/// segment.
fn access_trait(bound: &TypeParamBound) -> Option<(AccessKind, &syn::PathSegment)> {
    let TypeParamBound::Trait(trait_bound) = bound else {
        return None;
    };
    let last = trait_bound.path.segments.last()?;
    if last.ident == "LentAccess" {
        Some((AccessKind::Lent, last))
    } else if last.ident == "ReceiverAccess" {
        Some((AccessKind::Receiver, last))
    } else {
        None
    }
}

/// The trait bounds among `bounds` besides the access traits and `?Sized`.
fn other_bounds(
    bounds: &Punctuated<TypeParamBound, Token![+]>,
) -> Punctuated<TypeParamBound, Token![+]> {
    bounds
        .iter()
        .filter(|bound| {
            matches!(bound, TypeParamBound::Trait(trait_bound)
                if matches!(trait_bound.modifier, syn::TraitBoundModifier::None))
                && access_trait(bound).is_none()
        })
        .cloned()
        .collect()
}

/// The access traits among `bounds`: which kind of access they make, and how
/// they bound the family.
fn family_bounds(
    bounds: &Punctuated<TypeParamBound, Token![+]>,
    span: &Type,
) -> Result<(AccessKind, FamilyBound)> {
    let mut kind = None;
    let mut family = None;
    for bound in bounds {
        let Some((this, last)) = access_trait(bound) else {
            continue;
        };
        kind = Some(kind.map_or(this, |kind| match kind {
            AccessKind::Lent => AccessKind::Lent,
            AccessKind::Receiver => this,
        }));
        if family.is_none() {
            family = declared_family(last)?;
        }
    }
    let kind = kind.ok_or_else(|| {
        Error::new(
            span.span(),
            "the access must be bounded by `ReceiverAccess<Family: ..>` or \
             `LentAccess<Family: ..>`",
        )
    })?;
    Ok((
        kind,
        family.unwrap_or(FamilyBound::Bounds(Punctuated::new())),
    ))
}

/// What `ReceiverAccess<..>` or `LentAccess<..>` says about the family.
fn declared_family(access: &syn::PathSegment) -> Result<Option<FamilyBound>> {
    let PathArguments::AngleBracketed(arguments) = &access.arguments else {
        return Ok(None);
    };
    for argument in &arguments.args {
        if let GenericArgument::Constraint(constraint) = argument
            && constraint.ident == "Family"
        {
            return Ok(Some(FamilyBound::Bounds(constraint.bounds.clone())));
        }
        if let GenericArgument::AssocType(assoc) = argument
            && assoc.ident == "Family"
        {
            if let Type::Path(path) = &assoc.ty
                && path.qself.is_none()
                && let Some(family) = path.path.get_ident()
            {
                return Ok(Some(FamilyBound::Named(family.clone())));
            }
            return Err(Error::new(
                assoc.span(),
                "operations are defined for every family with the capabilities they \
                 use: bound the family by a trait, as in `ReceiverAccess<Family: Read>`, \
                 or name it with a type parameter, as in `ReceiverAccess<Family = F>` \
                 with `F: Read`",
            ));
        }
    }
    Ok(None)
}

/// Turns each `yield e` of the function body into an emission. `yield` in
/// closures (including coroutines), async blocks, nested items and macro
/// arguments keeps its own meaning.
struct RewriteYield<'a> {
    emitter: &'a Ident,
}
impl VisitMut for RewriteYield<'_> {
    fn visit_expr_mut(&mut self, expr: &mut Expr) {
        match expr {
            Expr::Closure(_) | Expr::Async(_) | Expr::Macro(_) => {}
            Expr::Yield(expression) => {
                let span = expression.yield_token.span;
                let value: Expr = match expression.expr.take() {
                    Some(value) => {
                        let mut value = *value;
                        self.visit_expr_mut(&mut value);
                        value
                    }
                    None => parse_quote!(()),
                };
                let emitter = self.emitter;
                *expr = parse_quote_spanned!(span=> #emitter.emit(#value).await);
            }
            _ => visit_mut::visit_expr_mut(self, expr),
        }
    }
    fn visit_item_mut(&mut self, _: &mut syn::Item) {}
}

/// Finds a `yield` that `RewriteYield` would rewrite.
struct FindYield(Option<Span>);
impl<'ast> Visit<'ast> for FindYield {
    fn visit_expr(&mut self, expr: &'ast Expr) {
        match expr {
            Expr::Closure(_) | Expr::Async(_) | Expr::Macro(_) => {}
            Expr::Yield(expression) => {
                self.0.get_or_insert(expression.yield_token.span);
            }
            _ => visit::visit_expr(self, expr),
        }
    }
    fn visit_item(&mut self, _: &'ast syn::Item) {}
}

fn is_ident(ty: &Type, ident: &Ident) -> bool {
    matches!(ty, Type::Path(path) if path.qself.is_none() && path.path.is_ident(ident))
}

/// The family parameter of an operation whose argument types use `Self`
/// for the family; such an operation exists for that family only.
fn family_parameter(
    arguments: &[Argument],
    generics: &Generics,
    named: Option<&Ident>,
) -> Result<Option<Ident>> {
    let dependent = arguments.iter().any(|argument| {
        let ty = &argument.ty;
        mentions(quote!(#ty), "Self")
    });
    if !dependent {
        return Ok(None);
    }
    if let Some(named) = named {
        return Ok(Some(named.clone()));
    }
    let family = format_ident!("Family");
    if let Some(taken) = generics
        .type_params()
        .find(|parameter| parameter.ident == family)
    {
        return Err(Error::new(
            taken.ident.span(),
            "`Family` names the family of this operation, whose arguments depend on it; \
             rename this parameter",
        ));
    }
    Ok(Some(family))
}

/// The arguments of an operation, from the parameters after the first
/// `first` ones. The function destructures an argument written as a pattern
/// itself; its field and method parameter are named `argument_N` after its
/// position in the parameter list.
fn arguments<'a>(inputs: impl Iterator<Item = &'a FnArg>, first: usize) -> Result<Vec<Argument>> {
    let typed = inputs
        .map(|input| match input {
            FnArg::Typed(typed) => Ok(typed),
            FnArg::Receiver(_) => Err(Error::new(
                input.span(),
                "operations take no self parameter",
            )),
        })
        .collect::<Result<Vec<_>>>()?;
    let written: Vec<&Ident> = typed
        .iter()
        .filter_map(|typed| match &*typed.pat {
            Pat::Ident(pattern) => Some(&pattern.ident),
            _ => None,
        })
        .collect();
    (first..)
        .zip(typed)
        .map(|(position, typed)| {
            let name = match &*typed.pat {
                Pat::Ident(pattern) => pattern.ident.clone(),
                pattern => {
                    let name = format_ident!("argument_{position}", span = pattern.span());
                    if let Some(taken) = written.iter().find(|written| ***written == name) {
                        return Err(Error::new(
                            taken.span(),
                            format!(
                                "`{name}` names the destructured argument at position \
                                 {position}; rename this parameter"
                            ),
                        ));
                    }
                    name
                }
            };
            Ok(Argument {
                name,
                ty: (*typed.ty).clone(),
            })
        })
        .collect()
}

/// Move the lifetimes needed by a call from the function to the operation.
fn call_lifetimes(
    arguments: &mut [Argument],
    generics: &mut Generics,
    output: &Type,
    yield_type: Option<&Type>,
) -> Vec<LifetimeParam> {
    let declared: Vec<LifetimeParam> = generics.lifetimes().cloned().collect();
    generics.params = core::mem::take(&mut generics.params)
        .into_iter()
        .filter(|parameter| !matches!(parameter, GenericParam::Lifetime(_)))
        .collect();

    // Preserve the existing treatment of parameters and output. In the
    // where clause and yield type, a macro may discard any of its tokens.
    #[derive(Default)]
    struct Uses<'ast> {
        names: Vec<String>,
        bound: Vec<&'ast Lifetime>,
    }
    impl<'ast> Uses<'ast> {
        fn with_bindings(
            &mut self,
            bindings: &'ast Option<syn::BoundLifetimes>,
            visit: impl FnOnce(&mut Self),
        ) {
            let depth = self.bound.len();
            if let Some(bindings) = bindings {
                for param in &bindings.lifetimes {
                    if let GenericParam::Lifetime(param) = param {
                        self.bound.push(&param.lifetime);
                    }
                }
            }
            visit(self);
            self.bound.truncate(depth);
        }
    }
    impl<'ast> Visit<'ast> for Uses<'ast> {
        fn visit_item(&mut self, _: &'ast syn::Item) {}

        // syn represents label names and jump targets as lifetimes.
        fn visit_label(&mut self, _: &'ast syn::Label) {}
        fn visit_expr_break(&mut self, node: &'ast syn::ExprBreak) {
            for attr in &node.attrs {
                self.visit_attribute(attr);
            }
            if let Some(expr) = &node.expr {
                self.visit_expr(expr);
            }
        }
        fn visit_expr_continue(&mut self, node: &'ast syn::ExprContinue) {
            for attr in &node.attrs {
                self.visit_attribute(attr);
            }
        }

        fn visit_expr_closure(&mut self, node: &'ast syn::ExprClosure) {
            self.with_bindings(&node.lifetimes, |v| visit::visit_expr_closure(v, node));
        }
        fn visit_predicate_type(&mut self, node: &'ast syn::PredicateType) {
            self.with_bindings(&node.lifetimes, |v| visit::visit_predicate_type(v, node));
        }
        fn visit_trait_bound(&mut self, node: &'ast syn::TraitBound) {
            self.with_bindings(&node.lifetimes, |v| visit::visit_trait_bound(v, node));
        }
        fn visit_type_bare_fn(&mut self, node: &'ast TypeBareFn) {
            self.with_bindings(&node.lifetimes, |v| visit::visit_type_bare_fn(v, node));
        }
        fn visit_lifetime(&mut self, lifetime: &'ast Lifetime) {
            if !self.bound.contains(&lifetime) {
                self.names.push(lifetime.to_string());
            }
        }
    }
    let mut used = Uses::default();
    collect_names(quote!(#generics #output), &mut used.names);
    if let Some(clause) = &generics.where_clause {
        used.visit_where_clause(clause);
    }
    if let Some(item) = yield_type {
        used.visit_type(item);
    }
    name_lifetimes(arguments, &declared, used.names)
}

/// Name elided argument lifetimes and keep declared lifetimes used
/// directly or through the bounds of another kept lifetime.
fn name_lifetimes(
    arguments: &mut [Argument],
    declared: &[LifetimeParam],
    mut used: Vec<String>,
) -> Vec<LifetimeParam> {
    let mut namer = LifetimeNamer { fresh: Vec::new() };
    for argument in arguments.iter_mut() {
        namer.visit_type_mut(&mut argument.ty);
    }
    for argument in arguments.iter() {
        let ty = &argument.ty;
        collect_names(quote!(#ty), &mut used);
    }
    let mut kept: Vec<&LifetimeParam> = Vec::new();
    loop {
        let before = kept.len();
        for parameter in declared {
            if !kept.iter().any(|kept| kept.lifetime == parameter.lifetime)
                && used.contains(&parameter.lifetime.to_string())
            {
                let bounds = &parameter.bounds;
                collect_names(quote!(#bounds), &mut used);
                kept.push(parameter);
            }
        }
        if kept.len() == before {
            break;
        }
    }
    declared
        .iter()
        .filter(|parameter| kept.iter().any(|kept| kept.lifetime == parameter.lifetime))
        .cloned()
        .chain(namer.fresh.into_iter().map(LifetimeParam::new))
        .collect()
}

struct LifetimeNamer {
    fresh: Vec<Lifetime>,
}
impl LifetimeNamer {
    fn fresh(&mut self) -> Lifetime {
        let lifetime = Lifetime::new(&format!("'__l{}", self.fresh.len()), Span::call_site());
        self.fresh.push(lifetime.clone());
        lifetime
    }
}
impl VisitMut for LifetimeNamer {
    fn visit_type_reference_mut(&mut self, reference: &mut TypeReference) {
        match &mut reference.lifetime {
            None => reference.lifetime = Some(self.fresh()),
            Some(lifetime) => self.visit_lifetime_mut(lifetime),
        }
        self.visit_type_mut(&mut reference.elem);
    }
    fn visit_lifetime_mut(&mut self, lifetime: &mut Lifetime) {
        if lifetime.ident == "_" {
            *lifetime = self.fresh();
        }
    }
    // Elided lifetimes in a function pointer type and in the `Fn(..)` sugar
    // are bound there, for every lifetime; naming them would narrow the type
    // to one lifetime.
    fn visit_type_bare_fn_mut(&mut self, _: &mut TypeBareFn) {}
    fn visit_parenthesized_generic_arguments_mut(&mut self, _: &mut ParenthesizedGenericArguments) {
    }
}

/// Replace argument-position `impl Trait` with fresh type parameters.
fn name_impl_traits(arguments: &mut [Argument]) -> Vec<TypeParam> {
    let mut namer = ImplTraitNamer {
        parameters: Vec::new(),
    };
    for argument in arguments.iter_mut() {
        namer.visit_type_mut(&mut argument.ty);
    }
    namer.parameters
}

struct ImplTraitNamer {
    parameters: Vec<TypeParam>,
}
impl VisitMut for ImplTraitNamer {
    fn visit_type_mut(&mut self, ty: &mut Type) {
        if let Type::ImplTrait(bounds) = ty {
            let ident = format_ident!("__T{}", self.parameters.len());
            let bounds = &bounds.bounds;
            self.parameters.push(parse_quote!(#ident: #bounds));
            *ty = parse_quote!(#ident);
            return;
        }
        visit_mut::visit_type_mut(self, ty);
    }
}

fn poll_output(output: &ReturnType) -> Result<Type> {
    if let ReturnType::Type(_, ty) = output
        && let Type::Path(path) = &**ty
        && let Some(last) = path.path.segments.last()
        && last.ident == "Poll"
        && let PathArguments::AngleBracketed(arguments) = &last.arguments
        && let Some(GenericArgument::Type(inner)) = arguments.args.first()
    {
        return Ok(inner.clone());
    }
    Err(Error::new(output.span(), "a poll method returns `Poll<T>`"))
}

fn bounds_self(predicate: &WherePredicate) -> bool {
    matches!(predicate, WherePredicate::Type(typed) if matches!(&typed.bounded_ty, Type::Path(path) if path.path.is_ident("Self")))
}

/// Replaces `A::Family` and `<A as ReceiverAccess>::Family` with `target`,
/// keeping any associated type that follows.
pub(crate) struct ReplaceAccessFamily<'a> {
    pub(crate) access: &'a Ident,
    pub(crate) target: &'a Ident,
}
impl VisitMut for ReplaceAccessFamily<'_> {
    fn visit_type_mut(&mut self, ty: &mut Type) {
        if let Type::Path(path) = ty {
            let segments = &path.path.segments;
            let suffix_start = if path.qself.is_none()
                && segments.len() >= 2
                && segments[0].ident == *self.access
                && segments[0].arguments.is_empty()
                && segments[1].ident == "Family"
            {
                Some(2)
            } else if let Some(qself) = &path.qself
                && is_ident(&qself.ty, self.access)
                && segments
                    .get(qself.position)
                    .is_some_and(|segment| segment.ident == "Family")
            {
                Some(qself.position + 1)
            } else {
                None
            };
            if let Some(start) = suffix_start {
                let target = self.target;
                let rest = segments.iter().skip(start);
                *ty = parse_quote!(#target #(::#rest)*);
                if let Type::Path(path) = ty {
                    for segment in &mut path.path.segments {
                        self.visit_path_arguments_mut(&mut segment.arguments);
                    }
                }
                return;
            }
        }
        visit_mut::visit_type_mut(self, ty);
    }
}

pub(crate) fn replace_access_family_in_signature(
    access: &Ident,
    target: &Ident,
    output: &mut Type,
    yield_type: &mut Option<Type>,
    where_clause: &mut Option<WhereClause>,
) -> Result<()> {
    let mut replace = ReplaceAccessFamily { access, target };
    replace.visit_type_mut(output);
    if let Some(item) = yield_type {
        replace.visit_type_mut(item);
    }
    if let Some(clause) = where_clause {
        for predicate in clause.predicates.iter_mut() {
            replace.visit_where_predicate_mut(predicate);
        }
    }
    reject_access_mentions(access, output, yield_type.as_ref(), where_clause)
}

/// Replaces the named family `F`, and `F::Name`, with `Self`.
struct NamedFamilyAsSelf<'a> {
    family: &'a Ident,
}
impl VisitMut for NamedFamilyAsSelf<'_> {
    fn visit_type_mut(&mut self, ty: &mut Type) {
        if let Type::Path(path) = ty
            && path.qself.is_none()
            && let Some(first) = path.path.segments.first_mut()
            && first.ident == *self.family
            && first.arguments.is_empty()
        {
            first.ident = Ident::new("Self", first.ident.span());
            for segment in &mut path.path.segments {
                self.visit_path_arguments_mut(&mut segment.arguments);
            }
            return;
        }
        visit_mut::visit_type_mut(self, ty);
    }
}

/// Finds a `Self::Name` path, which names an associated type of the family
/// without its trait.
struct SelfShorthand(Option<Span>);
impl<'ast> Visit<'ast> for SelfShorthand {
    fn visit_type_path(&mut self, path: &'ast syn::TypePath) {
        let segments = &path.path.segments;
        if self.0.is_none()
            && path.qself.is_none()
            && segments.len() >= 2
            && segments[0].ident == "Self"
        {
            self.0 = Some(path.span());
        }
        visit::visit_type_path(self, path);
    }
}

fn self_shorthand(ty: &Type) -> Option<Span> {
    let mut find = SelfShorthand(None);
    find.visit_type(ty);
    find.0
}

fn self_shorthand_in(clause: &syn::WhereClause) -> Option<Span> {
    let mut find = SelfShorthand(None);
    find.visit_where_clause(clause);
    find.0
}

/// Rejects `Self::Name` in poll methods when `Name` is not declared by the
/// capability trait itself: generated items name the trait explicitly, so a
/// supertrait's associated type must be written `<Self as Supertrait>::Name`.
fn check_supertrait_paths(item: &ItemTrait) -> Result<()> {
    struct Find<'a> {
        own: Vec<&'a Ident>,
        found: Option<(Span, Ident)>,
    }
    impl<'ast> Visit<'ast> for Find<'_> {
        fn visit_type_path(&mut self, path: &'ast syn::TypePath) {
            let segments = &path.path.segments;
            if path.qself.is_none()
                && self.found.is_none()
                && segments.len() >= 2
                && segments[0].ident == "Self"
                && segments[1].ident != "ReceiverView"
                && !self.own.contains(&&segments[1].ident)
            {
                self.found = Some((path.span(), segments[1].ident.clone()));
            }
            visit::visit_type_path(self, path);
        }
    }
    let own = item
        .items
        .iter()
        .filter_map(|member| match member {
            TraitItem::Type(ty) => Some(&ty.ident),
            _ => None,
        })
        .collect();
    let mut find = Find { own, found: None };
    for member in &item.items {
        if let TraitItem::Fn(method) = member {
            find.visit_signature(&method.sig);
        }
    }
    let Some((span, name)) = find.found else {
        return Ok(());
    };
    let supertraits: Vec<String> = item
        .supertraits
        .iter()
        .filter_map(|bound| match bound {
            TypeParamBound::Trait(bound) => bound.path.segments.last(),
            _ => None,
        })
        .map(|segment| segment.ident.to_string())
        .filter(|name| name != "ReceiverFamily")
        .collect();
    let example = supertraits.first().map_or("Supertrait", String::as_str);
    Err(Error::new(
        span,
        format!(
            "`{name}` is not declared by `{}`; name the supertrait that declares it, as in \
             `<Self as {example}>::{name}`",
            item.ident
        ),
    ))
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
