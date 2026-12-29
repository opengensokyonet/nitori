//! Collect access bounds and the parameters used by generated operations.
use super::*;

/// Parameters named by the family bounds belong to the generated traits, the
/// rest to their methods, so callers can still name them with turbofish.
pub(super) fn split_generics(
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

pub(super) fn collect_names(tokens: Tokens, names: &mut Vec<String>) {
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

pub(super) fn mentions(tokens: Tokens, name: &str) -> bool {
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
pub(super) fn take_access_bounds(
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
pub(super) struct AccessBounds {
    /// The access type's name, if it has one.
    pub(super) access: Option<Ident>,
    /// Which trait bounds it.
    pub(super) kind: AccessKind,
    /// The bounds of the family.
    pub(super) bounds: Punctuated<TypeParamBound, Token![+]>,
    /// The family's type parameter, if it is named.
    pub(super) family: Option<Ident>,
    /// The access's trait bounds besides the access trait.
    pub(super) extra: Punctuated<TypeParamBound, Token![+]>,
}

/// Remove type parameter `ident` from `generics`; return its bounds, from its
/// declaration and the where clause.
pub(super) fn take_type_parameter(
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
                // Keep predicate-level binders in the where clause so the
                // binder scopes the entire predicate after family substitution.
                WherePredicate::Type(typed)
                    if typed.lifetimes.is_none() && is_ident(&typed.bounded_ty, ident) =>
                {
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
pub(super) fn access_trait(bound: &TypeParamBound) -> Option<(AccessKind, &syn::PathSegment)> {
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

fn is_ident(ty: &Type, ident: &Ident) -> bool {
    matches!(ty, Type::Path(path) if path.qself.is_none() && path.path.is_ident(ident))
}

/// The family parameter of an operation whose argument types use `Self`
/// for the family; such an operation exists for that family only.
pub(super) fn family_parameter(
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
pub(super) fn arguments<'a>(
    inputs: impl Iterator<Item = &'a FnArg>,
    first: usize,
) -> Result<Vec<Argument>> {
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
pub(super) fn call_lifetimes(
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
pub(super) fn name_impl_traits(arguments: &mut [Argument]) -> Vec<TypeParam> {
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
