//! Expand capability traits and their primitive operations.
use super::*;

pub(super) fn expand_capability(mut item: ItemTrait, options: Options) -> Result<Tokens> {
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
    if !matches!(item.vis, Visibility::Inherited) {
        document_if_missing(
            &mut item.attrs,
            format!("The `{ident}` capability of a receiver family."),
        );
        for member in &mut item.items {
            match member {
                TraitItem::Fn(method) => {
                    let name = &method.sig.ident;
                    document_if_missing(
                        &mut method.attrs,
                        format!("Perform `{ident}::{name}` on the receiver family."),
                    );
                }
                TraitItem::Type(ty) => document_if_missing(
                    &mut ty.attrs,
                    format!("The `{}` type used by `{ident}`.", ty.ident),
                ),
                TraitItem::Const(value) => document_if_missing(
                    &mut value.attrs,
                    format!("The `{}` constant of `{ident}`.", value.ident),
                ),
                _ => {}
            }
        }
    }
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
        format!("Use `{ident}` through a receiver access."),
        &format_ident!("{}Ext", item.ident),
        &generics_over(&trait_generics, &access, Some(&capability)),
        &access,
        bounds.clone(),
        access_methods,
    ));
    if !operations.is_empty() {
        generated.extend(convenience_trait(
            vis,
            format!("Run `{ident}` operations on a call executor."),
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
    let (Some(FnArg::Typed(view)), Some(FnArg::Typed(_))) = (inputs.next(), inputs.next()) else {
        return Err(Error::new(
            signature.span(),
            "a poll method takes the view and the context first",
        ));
    };
    // The view and the context come first.
    let mut arguments = arguments(inputs, 2)?;
    let family_parameter = family_parameter(&arguments, &item.generics, None)?;
    let output = poll_output(&signature.output)?;

    // The view lifetime and `Self: 'view` belong to the poll, not the operation.
    let mut method_generics = synchronous::ViewLifetimes::of(&view.ty)
        .unwrap_or_default()
        .without_view(&signature.generics);
    let lifetimes = call_lifetimes(&mut arguments, &mut method_generics, &output, None);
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
            #[doc = "The operation bound to its receiver access."]
            type Fut = #struct_name<#arguments __A>;
            #[doc = "Bind the operation to the supplied access."]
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
            #[doc = "The value produced when the poll method is ready."]
            type Output = #output;
            #[doc = "Poll the capability through the bound access."]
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
    let doc = format!(
        "Return a future that drives `{}::{poll}` on this access.",
        item.ident
    );
    let method = quote! {
        #[doc = #doc]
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
