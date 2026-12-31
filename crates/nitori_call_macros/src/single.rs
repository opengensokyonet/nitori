//! Expand a call with one access and rewrite yields for both forms of call.
use super::*;

pub(super) fn expand_call(mut item: ItemFn, options: Options) -> Result<Tokens> {
    if !matches!(item.vis, Visibility::Inherited) {
        let name = &item.sig.ident;
        document_if_missing(
            &mut item.attrs,
            format!("Run `{name}` with the supplied receiver access."),
        );
    }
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
        format!("Run `{}` on a receiver access.", operation.name),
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
            format!("Run `{}` on a call executor.", operation.name),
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
pub(super) fn call_body(block: &mut Block, options: &Options) -> Result<Ident> {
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
            #[doc = "The future that runs the operation."]
            type Fut = impl ::core::future::Future<
                Output = <Self as #runtime::Operation<#start_family>>::Output,
            >;
            #[doc = "Bind the operation to the supplied access."]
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
    let doc = if operation.yield_type.is_some() {
        format!("Start `{function}` as an emitting child on this access.")
    } else {
        format!("Start `{function}` on this access.")
    };
    match &operation.yield_type {
        // An emitting child has a cell of its own for its items.
        Some(_) => quote! {
            #[doc = #doc]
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
            #[doc = #doc]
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
pub(super) fn reject_hosted_lent(options: &Options, kind: AccessKind, span: Span) -> Result<()> {
    if options.sync && kind == AccessKind::Lent {
        return Err(Error::new(
            span,
            "`sync` runs an operation on an executor; one written for `LentAccess` runs only \
             in a `LentCall`",
        ));
    }
    Ok(())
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
pub(super) fn require_async(signature: &Signature) -> Result<()> {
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
pub(super) fn reject_access_mentions(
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
                let attrs = &expression.attrs;
                *expr = parse_quote_spanned!(span=> #(#attrs)* #emitter.emit(#value).await);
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

pub(super) fn self_shorthand(ty: &Type) -> Option<Span> {
    let mut find = SelfShorthand(None);
    find.visit_type(ty);
    find.0
}

fn self_shorthand_in(clause: &syn::WhereClause) -> Option<Span> {
    let mut find = SelfShorthand(None);
    find.visit_where_clause(clause);
    find.0
}
