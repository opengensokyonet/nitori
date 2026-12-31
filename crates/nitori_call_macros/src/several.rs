//! `#[call]` for functions whose leading parameters are several accesses.
use crate::{
    AccessBounds, AccessKind, Module, Options, access_trait, arguments, call_body, call_lifetimes,
    collect_names, name_impl_traits, operation_struct_name, reject_hosted_lent,
    replace_access_family_in_signature, require_async, runtime, split_generics, take_access_bounds,
    take_type_parameter,
};
use proc_macro2::TokenStream as Tokens;
use quote::{format_ident, quote};
use syn::{
    Error, FnArg, GenericParam, Generics, Ident, ItemFn, LifetimeParam, Result, ReturnType, Type,
    TypeGroup, TypeParamBound, TypeParen, TypeReference, WherePredicate, parse_quote,
    punctuated::Punctuated, spanned::Spanned,
};

/// Consume any further leading accesses. Once an ordinary argument occurs,
/// even a malformed access must be diagnosed as out of order.
pub(super) fn take_accesses(
    item: &ItemFn,
    generics: &mut Generics,
    first: AccessBounds,
) -> Result<Vec<AccessBounds>> {
    let mut accesses = vec![first];
    let mut ended = false;
    for input in item.sig.inputs.iter().skip(1) {
        let FnArg::Typed(typed) = input else { break };
        if !bounded_as_access(&typed.ty, generics) {
            ended = true;
            continue;
        }
        if ended {
            return Err(Error::new(
                typed.ty.span(),
                "accesses must come before the other parameters",
            ));
        }
        let access = take_access_bounds(&typed.ty, generics, &accesses)?;
        accesses.push(access);
    }
    Ok(accesses)
}

/// Whether `ty` says it is an access, valid or not: an `impl Trait` or a type
/// parameter of `generics` bounded by an access trait, behind any references.
fn bounded_as_access(ty: &Type, generics: &Generics) -> bool {
    match ty {
        Type::Reference(TypeReference { elem, .. })
        | Type::Paren(TypeParen { elem, .. })
        | Type::Group(TypeGroup { elem, .. }) => bounded_as_access(elem, generics),
        Type::ImplTrait(bounds) => bounds
            .bounds
            .iter()
            .any(|bound| access_trait(bound).is_some()),
        Type::Path(path) if path.qself.is_none() => path.path.get_ident().is_some_and(|ident| {
            take_type_parameter(&mut generics.clone(), ident)
                .is_some_and(|bounds| bounds.iter().any(|bound| access_trait(bound).is_some()))
        }),
        _ => false,
    }
}

/// One access parameter.
struct Access {
    /// Its type parameter, if it has one.
    name: Option<Ident>,
    /// Which trait bounds it.
    kind: AccessKind,
    bounds: Punctuated<TypeParamBound, syn::Token![+]>,
    /// The family's parameter in generated impls.
    family: Ident,
    /// The access's parameter in generated impls.
    parameter: Ident,
    /// The local holding it in the operation's future.
    local: Ident,
}

pub(crate) fn expand(
    mut item: ItemFn,
    options: Options,
    taken: Vec<AccessBounds>,
    mut generics: Generics,
) -> Result<Tokens> {
    let runtime = runtime();
    let emitter = call_body(&mut item.block, &options)?;
    if !matches!(options.module, Module::Default | Module::Current) {
        return Err(Error::new(
            item.sig.span(),
            "an operation over several accesses is generated in the current module",
        ));
    }
    let signature = item.sig.clone();
    require_async(&signature)?;

    let count = taken.len();
    let mut accesses = Vec::new();
    for (index, (input, taken)) in signature.inputs.iter().zip(taken).enumerate() {
        let AccessBounds {
            access,
            kind,
            bounds,
            family,
            extra,
        } = taken;
        reject_hosted_lent(&options, kind, input.span())?;
        if let Some(bound) = extra.first() {
            return Err(syn::Error::new(
                bound.span(),
                "an operation on several accesses bounds each only by its family",
            ));
        }
        accesses.push(Access {
            name: access,
            kind,
            bounds,
            // A named family keeps its name, so that `F::Name` resolves.
            family: family.unwrap_or_else(|| format_ident!("__F{index}")),
            parameter: format_ident!("__A{index}"),
            local: format_ident!("__io{index}"),
        });
    }
    let mut arguments = arguments(signature.inputs.iter().skip(count), count)?;
    let mut output: Type = match &signature.output {
        ReturnType::Default => parse_quote!(()),
        ReturnType::Type(_, ty) => (**ty).clone(),
    };
    let mut yield_type = options.yields.clone();
    // Name each access's family by its parameter.
    for access in &accesses {
        let Some(name) = &access.name else { continue };
        replace_access_family_in_signature(
            name,
            &access.family,
            &mut output,
            &mut yield_type,
            &mut generics.where_clause,
        )?;
    }
    for argument in &arguments {
        let ty = &argument.ty;
        let mut names = Vec::new();
        collect_names(quote!(#ty), &mut names);
        let mentions_access = accesses.iter().any(|access| {
            access
                .name
                .iter()
                .chain([&access.family])
                .any(|name| names.contains(&name.to_string()))
        });
        let names_access_trait = names
            .iter()
            .any(|name| name == "ReceiverAccess" || name == "LentAccess");
        if mentions_access {
            return Err(Error::new(
                ty.span(),
                "with several accesses, the other arguments may not depend on them",
            ));
        }
        if names_access_trait {
            return Err(Error::new(
                ty.span(),
                "with several accesses, an access is a leading `&mut` parameter; \
                 the other arguments may not name an access trait",
            ));
        }
    }

    // Lifetimes belong to the struct; argument-position `impl Trait` becomes
    // a parameter of the struct and of the host method.
    let lifetimes = call_lifetimes(&mut arguments, &mut generics, &output, yield_type.as_ref());
    let anonymous = name_impl_traits(&mut arguments);
    let mut all_bounds = Punctuated::<TypeParamBound, syn::Token![+]>::new();
    for access in &accesses {
        all_bounds.extend(access.bounds.iter().cloned());
    }
    // Explicit arguments for calling the function from the operation's future.
    let turbofish: Vec<Tokens> = signature
        .generics
        .params
        .iter()
        .filter_map(|parameter| match parameter {
            GenericParam::Type(parameter) => Some(
                match accesses
                    .iter()
                    .find(|access| access.name.as_ref() == Some(&parameter.ident))
                {
                    Some(access) => {
                        let parameter = &access.parameter;
                        quote!(#parameter)
                    }
                    None => {
                        let ident = &parameter.ident;
                        quote!(#ident)
                    }
                },
            ),
            GenericParam::Const(parameter) => {
                let ident = &parameter.ident;
                Some(quote!(#ident))
            }
            GenericParam::Lifetime(_) => None,
        })
        .collect();
    let turbofish = (!turbofish.is_empty()).then(|| quote!(::<#(#turbofish),*>));
    let (trait_generics, mut method_generics) = split_generics(generics.clone(), &all_bounds);
    method_generics
        .params
        .extend(anonymous.iter().cloned().map(GenericParam::Type));

    let vis = &item.vis;
    let function = &signature.ident;
    let name = operation_struct_name(function)?;
    let names: Vec<&Ident> = arguments.iter().map(|argument| &argument.name).collect();
    let types: Vec<&Type> = arguments.iter().map(|argument| &argument.ty).collect();
    let lifetime_names: Vec<_> = lifetimes
        .iter()
        .map(|parameter| &parameter.lifetime)
        .collect();
    let values: Vec<GenericParam> = generics
        .params
        .iter()
        .cloned()
        .chain(anonymous.iter().cloned().map(GenericParam::Type))
        .collect();
    let value_names: Vec<Ident> = values
        .iter()
        .filter_map(|parameter| match parameter {
            GenericParam::Type(parameter) => Some(parameter.ident.clone()),
            GenericParam::Const(parameter) => Some(parameter.ident.clone()),
            GenericParam::Lifetime(_) => None,
        })
        .collect();
    let marker_types: Vec<&Ident> = values
        .iter()
        .filter_map(|parameter| match parameter {
            GenericParam::Type(parameter) => Some(&parameter.ident),
            _ => None,
        })
        .collect();
    let parameters = quote!(#(#lifetimes,)* #(#values,)*);
    let struct_arguments = quote!(#(#lifetime_names,)* #(#value_names,)*);
    let all_predicates: Vec<WherePredicate> = generics
        .where_clause
        .iter()
        .flat_map(|clause| clause.predicates.iter().cloned())
        .collect();
    let family_names: Vec<String> = accesses
        .iter()
        .map(|access| access.family.to_string())
        .collect();
    let struct_predicates: Vec<&WherePredicate> = all_predicates
        .iter()
        .filter(|predicate| {
            let mut mentioned = Vec::new();
            collect_names(quote!(#predicate), &mut mentioned);
            !mentioned.iter().any(|name| family_names.contains(name))
        })
        .collect();
    let (marker, marker_init) = if lifetime_names.is_empty() && marker_types.is_empty() {
        (Tokens::new(), Tokens::new())
    } else {
        (
            quote! {
                #[doc(hidden)]
                #[doc = "Tracks type and lifetime parameters without storing their values."]
                #vis __marker: ::core::marker::PhantomData<fn() -> (#(&#lifetime_names (),)* #(*const #marker_types,)*)>,
            },
            quote!(__marker: ::core::marker::PhantomData,),
        )
    };
    let families: Vec<&Ident> = accesses.iter().map(|access| &access.family).collect();
    let access_parameters: Vec<&Ident> = accesses.iter().map(|access| &access.parameter).collect();
    let access_bounds: Vec<Tokens> = accesses.iter().map(|access| access.kind.bound()).collect();
    let locals: Vec<&Ident> = accesses.iter().map(|access| &access.local).collect();
    // Accesses sharing a family name it once; the first holds its bounds.
    let mut distinct: Vec<&Access> = Vec::new();
    for access in &accesses {
        if !distinct.iter().any(|seen| seen.family == access.family) {
            distinct.push(access);
        }
    }
    let family_parameters: Vec<&Ident> = distinct.iter().map(|access| &access.family).collect();
    let family_bounds: Vec<Tokens> = distinct
        .iter()
        .map(|access| {
            let family = &access.family;
            let bounds = access.bounds.iter();
            quote!(#family: #runtime::ReceiverFamily #(+ #bounds)*)
        })
        .collect();
    let receivers = quote!((#(#families,)*));
    let yield_tokens = match &yield_type {
        Some(item) => quote!(#item),
        None => quote!(!),
    };
    let emitter_argument = yield_type.as_ref().map(|_| quote!(&mut __emitter));
    let doc = format!("The `{function}` operation.");
    let field_docs = names
        .iter()
        .map(|name| format!("The `{name}` argument of `{function}`."));

    let definition = quote! {
        #[doc = #doc]
        #[must_use = "operations do nothing until started and polled"]
        #vis struct #name<#parameters>
        where #(#struct_predicates,)*
        {
            #(#[doc = #field_docs] #vis #names: #types,)*
            #marker
        }
        #[allow(clippy::new_without_default)]
        impl<#parameters> #name<#struct_arguments>
        where #(#struct_predicates,)*
        {
            #[doc = "Build the operation without starting it."]
            #[allow(clippy::too_many_arguments)]
            #vis fn new(#(#names: #types),*) -> Self {
                Self { #(#names,)* #marker_init }
            }
        }
        impl<#parameters #(#family_bounds,)*> #runtime::Operation<#receivers> for #name<#struct_arguments>
        where #(#all_predicates,)*
        {
            #[doc = "The final result of the operation."]
            type Output = #output;
            #[doc = "The item type, or `!` if none are emitted."]
            type Yield = #yield_tokens;
        }
        impl<'__s, #parameters #(#family_bounds,)* #(#access_parameters,)*>
            #runtime::Start<'__s, (#(#access_parameters,)*)> for #name<#struct_arguments>
        where
            #(#access_parameters: #access_bounds<Family = #families>,)*
            #(#all_predicates,)*
        {
            #[doc = "The future that runs the operation."]
            type Fut = impl ::core::future::Future<
                Output = <Self as #runtime::Operation<#receivers>>::Output,
            >;
            #[doc = "Bind the operation to the supplied accesses."]
            #[allow(unused_mut, unused_variables)]
            fn start(
                self,
                (#(#locals,)*): (#(#access_parameters,)*),
                __emitter: #runtime::Emitter<'__s, #yield_tokens>,
            ) -> Self::Fut {
                async move {
                    #(let mut #locals = #locals;)*
                    let mut __emitter = __emitter;
                    #function #turbofish(#(&mut #locals,)* #(self.#names,)* #emitter_argument).await
                }
            }
        }
    };

    // A lent access needs a view on every poll, which no executor promises.
    let lent = accesses
        .iter()
        .any(|access| access.kind == AccessKind::Lent);
    let host = (!lent).then(|| {
        host_trait(HostTrait {
            vis,
            operation: &name,
            function,
            lifetimes: &lifetimes,
            trait_generics: &trait_generics,
            method_generics: &method_generics,
            family_bounds: &family_bounds,
            family_parameters: &family_parameters,
            families: &families,
            struct_arguments: &struct_arguments,
            names: &names,
            types: &types,
            output: &output,
            sync: options.sync,
        })
    });

    if let Some(yields) = &options.yields {
        item.sig
            .inputs
            .push(parse_quote!(#emitter: &mut #runtime::Emitter<'_, #yields>));
    }
    Ok(quote! {
        #item
        #definition
        #host
    })
}

struct HostTrait<'a> {
    vis: &'a syn::Visibility,
    operation: &'a Ident,
    function: &'a Ident,
    lifetimes: &'a [LifetimeParam],
    trait_generics: &'a Generics,
    method_generics: &'a Generics,
    family_bounds: &'a [Tokens],
    /// Each family once.
    family_parameters: &'a [&'a Ident],
    /// The family of each access.
    families: &'a [&'a Ident],
    struct_arguments: &'a Tokens,
    names: &'a [&'a Ident],
    types: &'a [&'a Type],
    output: &'a Type,
    sync: bool,
}

/// Methods on executors over the operation's families, which bind them and
/// run the operation as a call.
fn host_trait(host: HostTrait<'_>) -> Tokens {
    let runtime = runtime();
    let HostTrait {
        vis,
        operation,
        function,
        lifetimes,
        trait_generics,
        method_generics,
        family_bounds,
        family_parameters,
        families,
        struct_arguments,
        names,
        types,
        output,
        sync,
    } = host;
    let trait_name = format_ident!("{}HostExt", operation);
    let trait_parameters: Vec<&GenericParam> = trait_generics.params.iter().collect();
    let trait_names: Vec<Tokens> = trait_parameters
        .iter()
        .map(|parameter| match parameter {
            GenericParam::Type(parameter) => {
                let ident = &parameter.ident;
                quote!(#ident)
            }
            GenericParam::Const(parameter) => {
                let ident = &parameter.ident;
                quote!(#ident)
            }
            GenericParam::Lifetime(parameter) => {
                let lifetime = &parameter.lifetime;
                quote!(#lifetime)
            }
        })
        .collect();
    let trait_predicates: Vec<&WherePredicate> = trait_generics
        .where_clause
        .iter()
        .flat_map(|clause| clause.predicates.iter())
        .collect();
    let method_predicates: Vec<&WherePredicate> = method_generics
        .where_clause
        .iter()
        .flat_map(|clause| clause.predicates.iter())
        .collect();
    let receivers = quote!((#(#families,)*));
    let methods = crate::host_methods(crate::HostMethods {
        function,
        lifetimes,
        method_generics,
        method_predicates: &method_predicates,
        operation_type: quote!(#operation<#struct_arguments>),
        path: quote!(#operation),
        names,
        types,
        output,
        sync,
    });
    let doc = format!("Run [`{operation}`] on an executor over its receivers.");
    quote! {
        #[doc = #doc]
        #vis trait #trait_name<#(#trait_parameters,)* #(#family_parameters,)*>:
            #runtime::CallExecutor<Receivers = #receivers>
        where #(#family_bounds,)* #(#trait_predicates,)*
        {
            #methods
        }
        impl<#(#trait_parameters,)* #(#family_parameters,)* __Executor> #trait_name<#(#trait_names,)* #(#family_parameters,)*> for __Executor
        where
            __Executor: #runtime::CallExecutor<Receivers = #receivers> + ?Sized,
            #(#family_bounds,)* #(#trait_predicates,)*
        {}
    }
}
