//! Instantiate the type parameters visible in an exported declaration.

use std::collections::{BTreeMap, HashMap, HashSet, hash_map::Entry};

use proc_macro2::{TokenStream, TokenTree};
use quote::{ToTokens, quote, quote_spanned};
use syn::{
    Error, Expr, GenericArgument, GenericParam, Ident, Lifetime, PathArguments, Result, Token,
    Type, parse_quote_spanned,
    punctuated::Punctuated,
    spanned::Spanned,
    visit_mut::{self, VisitMut},
};

#[derive(Clone, Copy, PartialEq)]
enum Binding<'a> {
    Type(&'a Type),
    Const(&'a Expr),
    Lifetime(&'a Lifetime),
}

impl ToTokens for Binding<'_> {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        match self {
            Self::Type(ty) => ty.to_tokens(tokens),
            Self::Const(value) => value.to_tokens(tokens),
            Self::Lifetime(lifetime) => lifetime.to_tokens(tokens),
        }
    }
}

#[derive(Clone, Hash, PartialEq, Eq)]
enum ParameterName {
    TypeOrConst(Ident),
    Lifetime(Ident),
}

impl ParameterName {
    fn of(parameter: &GenericParam) -> Self {
        let name = parameter_name(parameter).clone();
        match parameter {
            GenericParam::Lifetime(_) => Self::Lifetime(name),
            GenericParam::Type(_) | GenericParam::Const(_) => Self::TypeOrConst(name),
        }
    }
}

struct Parameters<'p> {
    names: HashMap<ParameterName, &'p GenericParam>,
}

impl<'p> Parameters<'p> {
    fn new(parameters: &'p Punctuated<GenericParam, Token![,]>) -> Self {
        Self {
            names: parameters
                .iter()
                .map(|p| (ParameterName::of(p), p))
                .collect(),
        }
    }

    fn type_or_const(&self, name: &Ident) -> Option<&'p GenericParam> {
        self.names
            .get(&ParameterName::TypeOrConst(name.clone()))
            .copied()
    }

    fn mentioned_in(&self, tokens: &TokenStream) -> bool {
        let mut names = HashSet::new();
        collect_names(tokens.clone(), &mut names);
        names
            .iter()
            .any(|name| self.type_or_const(name).is_some() || self.lifetime(name).is_some())
    }

    fn lifetime(&self, name: &Ident) -> Option<&'p GenericParam> {
        self.names
            .get(&ParameterName::Lifetime(name.clone()))
            .copied()
    }
}

#[derive(Default)]
pub(super) struct Substitution<'a> {
    bindings: HashMap<ParameterName, Binding<'a>>,
    alternate_types: BTreeMap<String, BTreeMap<String, &'a Type>>,
    concealed: HashSet<Ident>,
}

impl<'a> Substitution<'a> {
    pub fn for_receiver(
        parameters: &Punctuated<GenericParam, Token![,]>,
        declared: &Type,
        actual: &'a Type,
    ) -> Result<Self> {
        let mut substitute = Self::with_self(actual);
        substitute.bind(&Parameters::new(parameters), declared, actual, true)?;
        Ok(substitute)
    }

    pub fn bind_arguments(
        &mut self,
        parameters: &Punctuated<GenericParam, Token![,]>,
        declared: &[Type],
        actual: &'a [Type],
    ) -> Result<()> {
        let parameters = Parameters::new(parameters);
        for (declared, actual) in declared.iter().zip(actual) {
            self.bind(&parameters, declared, actual, false)?;
        }
        Ok(())
    }

    pub fn with_self(receiver: &'a Type) -> Self {
        Self {
            bindings: HashMap::from([(
                ParameterName::TypeOrConst(Ident::new("Self", receiver.span())),
                Binding::Type(receiver),
            )]),
            ..Self::default()
        }
    }

    pub fn argument(&self, parameter: &GenericParam) -> Option<GenericArgument> {
        let bound = self.bindings.get(&ParameterName::of(parameter));
        match (parameter, bound) {
            (GenericParam::Type(_), Some(Binding::Type(ty))) => {
                Some(GenericArgument::Type((*ty).clone()))
            }
            (GenericParam::Const(_), Some(Binding::Const(value))) => {
                Some(GenericArgument::Const((*value).clone()))
            }
            (GenericParam::Const(_), Some(Binding::Type(value))) => {
                Some(syn::parse_quote!({ #value }))
            }
            (GenericParam::Lifetime(_), Some(Binding::Lifetime(lifetime))) => {
                Some(GenericArgument::Lifetime((*lifetime).clone()))
            }
            (GenericParam::Lifetime(_), None) => Some(syn::parse_quote!('_)),
            _ => None,
        }
    }

    pub fn can_be_concealed(&self, parameter: &GenericParam) -> bool {
        self.concealed.contains(parameter_name(parameter))
    }

    fn record(&mut self, parameter: &GenericParam, binding: Binding<'a>) -> Result<()> {
        match self.bindings.entry(ParameterName::of(parameter)) {
            Entry::Vacant(entry) => {
                entry.insert(binding);
            }
            Entry::Occupied(mut entry) if *entry.get() != binding => {
                let first = entry.get().to_token_stream().to_string();
                let second = binding.to_token_stream().to_string();
                if first == second {
                    return Ok(());
                }
                if let (
                    GenericParam::Type(parameter),
                    Binding::Type(previous),
                    Binding::Type(current),
                ) = (parameter, *entry.get(), binding)
                {
                    // Choose a consistent spelling for substitution. Rust
                    // checks all distinct candidates before accepting the plan.
                    if second < first {
                        *entry.get_mut() = binding;
                    }
                    let types = self
                        .alternate_types
                        .entry(parameter.ident.to_string())
                        .or_default();
                    types.insert(first, previous);
                    types.insert(second, current);
                } else {
                    let mut candidates = [first, second];
                    candidates.sort_unstable();
                    let [first, second] = candidates;
                    let first = super::declarations::display_spelling(&first);
                    let second = super::declarations::display_spelling(&second);
                    let name = match parameter {
                        GenericParam::Lifetime(parameter) => parameter.lifetime.to_string(),
                        _ => parameter_name(parameter).to_string(),
                    };
                    return Err(Error::new_spanned(
                        binding,
                        format!(
                            "conflicting bindings for impl parameter `{name}`: `{first}` and `{second}`"
                        ),
                    ));
                }
            }
            Entry::Occupied(_) => {}
        }
        Ok(())
    }

    pub fn check_type_bindings(&self, registration: &Type) -> TokenStream {
        let span = super::needs::diagnostic_span(registration);
        let checks = self.alternate_types.iter().flat_map(|(parameter, types)| {
            let message = format!("the exported impl's parameter `{parameter}` has conflicting types in this registration");
            let mut types = types.values();
            let chosen = types
                .next()
                .expect("each group contains both candidate types");
            types.map(move |other| {
                quote_spanned! {span=>
                    {
                        #[diagnostic::on_unimplemented(
                            message = #message,
                            label = "this registration binds the same parameter to different types",
                            note = "the two types are `{Self}` and `{Other}`",
                            note = "use the same type for each occurrence of the parameter, or export an impl with distinct parameters"
                        )]
                        trait SameBinding<Other: ?Sized> {}
                        #[diagnostic::do_not_recommend]
                        impl<T: ?Sized> SameBinding<T> for T {}
                        // Keep the types invariant while inferring the arguments.
                        const fn check<A: ?Sized, B: ?Sized + SameBinding<A>>(
                            _: ::core::marker::PhantomData<*mut A>,
                            _: ::core::marker::PhantomData<*mut B>,
                        ) {}
                        check(
                            ::core::marker::PhantomData::<*mut #chosen>,
                            ::core::marker::PhantomData::<*mut #other>,
                        );
                    }
                }
            })
        });
        quote!(#(#checks)*)
    }

    fn bind(
        &mut self,
        parameters: &Parameters<'_>,
        declared: &Type,
        actual: &'a Type,
        receiver_head: bool,
    ) -> Result<()> {
        let declared = peel_type(declared);
        match (declared, peel_type(actual)) {
            (Type::Tuple(declared), Type::Tuple(actual))
                if declared.elems.len() == actual.elems.len() =>
            {
                for (declared, actual) in declared.elems.iter().zip(&actual.elems) {
                    self.bind(parameters, declared, actual, false)?;
                }
            }
            (Type::Reference(declared), Type::Reference(actual)) => {
                if let (Some(declared), Some(actual)) = (&declared.lifetime, &actual.lifetime) {
                    self.bind_lifetime(parameters, declared, actual)?;
                }
                self.bind(parameters, &declared.elem, &actual.elem, false)?;
            }
            (Type::Array(declared), Type::Array(actual)) => {
                self.bind(parameters, &declared.elem, &actual.elem, false)?;
                if let Expr::Path(path) = &declared.len
                    && let Some(name) = path.path.get_ident()
                    && let Some(parameter @ GenericParam::Const(_)) = parameters.type_or_const(name)
                {
                    self.record(parameter, Binding::Const(&actual.len))?;
                }
            }
            (Type::Slice(declared), Type::Slice(actual)) => {
                self.bind(parameters, &declared.elem, &actual.elem, false)?;
            }
            (Type::Ptr(declared), Type::Ptr(actual)) => {
                self.bind(parameters, &declared.elem, &actual.elem, false)?;
            }
            (Type::Path(declared), actual_head) if declared.qself.is_none() => {
                if let Some(name) = declared.path.get_ident()
                    && let Some(parameter) = parameters.type_or_const(name)
                {
                    // Grouping is transparent for matching, but substituting the
                    // type inside a reference or pointer needs the original grouping.
                    return self.record(parameter, Binding::Type(actual));
                }
                let Some(segment) = declared.path.segments.last() else {
                    return Ok(());
                };
                let PathArguments::AngleBracketed(declared) = &segment.arguments else {
                    return Ok(());
                };
                let actual_segment = match actual_head {
                    Type::Path(path) if path.qself.is_none() => path.path.segments.last(),
                    _ => None,
                };
                let Some(actual_segment) =
                    actual_segment.filter(|actual| actual.ident == segment.ident)
                else {
                    collect_names(declared.args.to_token_stream(), &mut self.concealed);
                    return Ok(());
                };
                let actual = match &actual_segment.arguments {
                    PathArguments::AngleBracketed(arguments) => Some(&arguments.args),
                    _ => None,
                };
                if !receiver_head {
                    // A spelling such as a node alias can hide this path's arguments.
                    let supplied = actual.map_or(0, Punctuated::len);
                    for argument in declared.args.iter().skip(supplied) {
                        collect_names(argument.to_token_stream(), &mut self.concealed);
                    }
                }
                for (declared, actual) in declared.args.iter().zip(actual.into_iter().flatten()) {
                    self.bind_argument(parameters, declared, actual)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn bind_argument(
        &mut self,
        parameters: &Parameters<'_>,
        declared: &GenericArgument,
        actual: &'a GenericArgument,
    ) -> Result<()> {
        match (declared, actual) {
            (GenericArgument::Type(declared), GenericArgument::Type(actual)) => {
                self.bind(parameters, declared, actual, false)
            }
            (GenericArgument::Type(Type::Path(path)), GenericArgument::Const(value))
                if let Some(name) = path.path.get_ident()
                    && let Some(parameter @ GenericParam::Const(_)) =
                        parameters.type_or_const(name) =>
            {
                self.record(parameter, Binding::Const(value))
            }
            (GenericArgument::Const(Expr::Path(path)), GenericArgument::Const(value))
                if let Some(name) = path.path.get_ident()
                    && let Some(parameter @ GenericParam::Const(_)) =
                        parameters.type_or_const(name) =>
            {
                self.record(parameter, Binding::Const(value))
            }
            (GenericArgument::Lifetime(declared), GenericArgument::Lifetime(actual)) => {
                self.bind_lifetime(parameters, declared, actual)
            }
            _ => Ok(()),
        }
    }

    fn bind_lifetime(
        &mut self,
        parameters: &Parameters<'_>,
        declared: &Lifetime,
        actual: &'a Lifetime,
    ) -> Result<()> {
        if actual.ident != "_"
            && let Some(parameter) = parameters.lifetime(&declared.ident)
        {
            self.record(parameter, Binding::Lifetime(actual))?;
        }
        Ok(())
    }

    pub fn resolve(&mut self, ty: &Type) -> Type {
        let mut ty = ty.clone();
        self.visit_type_mut(&mut ty);
        ty
    }
}

/// Whether `actual` has the shape that `declared` says, by the spelling of the
/// last path segments. A parameter of `parameters` in `declared` matches anything.
/// With `qualified`, a path in `declared` that names no parameter at all must
/// also be qualified the same way, so `Owner` does not match `right::Owner`.
///
/// Binding the parameters does not check the rest of the pattern, so an export
/// for one part can be bound to a registration for another. Only a match lets
/// the composition write the export's needs as a type: when the export does not
/// apply, the registration's own needs differ and the projection says so.
pub(super) fn matches_pattern(
    parameters: &Punctuated<GenericParam, Token![,]>,
    declared: &Type,
    actual: &Type,
    qualified: bool,
) -> bool {
    fn same(parameters: &Parameters<'_>, declared: &Type, actual: &Type, qualified: bool) -> bool {
        match (peel_type(declared), peel_type(actual)) {
            (Type::Tuple(declared), Type::Tuple(actual)) => {
                declared.elems.len() == actual.elems.len()
                    && declared
                        .elems
                        .iter()
                        .zip(&actual.elems)
                        .all(|(declared, actual)| same(parameters, declared, actual, qualified))
            }
            (Type::Reference(declared), Type::Reference(actual)) => {
                declared.mutability.is_some() == actual.mutability.is_some()
                    && same(parameters, &declared.elem, &actual.elem, qualified)
            }
            (Type::Array(declared), Type::Array(actual)) => {
                same(parameters, &declared.elem, &actual.elem, qualified)
            }
            (Type::Slice(declared), Type::Slice(actual)) => {
                same(parameters, &declared.elem, &actual.elem, qualified)
            }
            (Type::Ptr(declared), Type::Ptr(actual)) => {
                same(parameters, &declared.elem, &actual.elem, qualified)
            }
            (Type::Path(declared), actual) if declared.qself.is_none() => {
                // A parameter, or an associated type of one, can be any type.
                if declared.qself.is_none()
                    && let Some(first) = declared.path.segments.first()
                    && (first.ident == "Self" || parameters.type_or_const(&first.ident).is_some())
                    && first.arguments.is_empty()
                {
                    return true;
                }
                let (Some(segment), Type::Path(actual)) = (declared.path.segments.last(), actual)
                else {
                    return false;
                };
                let Some(actual_segment) = actual
                    .path
                    .segments
                    .last()
                    .filter(|_| actual.qself.is_none())
                else {
                    return false;
                };
                if actual_segment.ident != segment.ident
                    || (qualified
                        && declared.path.segments.len() != actual.path.segments.len()
                        && !parameters.mentioned_in(&declared.to_token_stream()))
                {
                    return false;
                }
                match (&segment.arguments, &actual_segment.arguments) {
                    (PathArguments::None, _) => true,
                    (
                        PathArguments::AngleBracketed(declared),
                        PathArguments::AngleBracketed(actual),
                    ) => declared
                        .args
                        .iter()
                        .zip(&actual.args)
                        .all(|pair| match pair {
                            (GenericArgument::Type(declared), GenericArgument::Type(actual)) => {
                                same(parameters, declared, actual, qualified)
                            }
                            _ => true,
                        }),
                    // A spelling such as a node alias can hide the arguments.
                    (PathArguments::AngleBracketed(_), PathArguments::None) => true,
                    _ => false,
                }
            }
            _ => false,
        }
    }
    same(&Parameters::new(parameters), declared, actual, qualified)
}

fn peel_type(mut ty: &Type) -> &Type {
    loop {
        ty = match ty {
            Type::Group(group) => &group.elem,
            Type::Paren(paren) => &paren.elem,
            _ => return ty,
        };
    }
}

impl VisitMut for Substitution<'_> {
    fn visit_lifetime_mut(&mut self, lifetime: &mut syn::Lifetime) {
        if let Some(Binding::Lifetime(replacement)) = self
            .bindings
            .get(&ParameterName::Lifetime(lifetime.ident.clone()))
        {
            *lifetime = (*replacement).clone();
        }
    }

    fn visit_expr_mut(&mut self, expr: &mut Expr) {
        if let Expr::Path(path) = expr
            && let Some(name) = path.path.get_ident()
            && let Some(Binding::Const(replacement)) =
                self.bindings.get(&ParameterName::TypeOrConst(name.clone()))
        {
            *expr = (*replacement).clone();
        } else {
            visit_mut::visit_expr_mut(self, expr);
        }
    }

    fn visit_generic_argument_mut(&mut self, argument: &mut GenericArgument) {
        if let GenericArgument::Type(Type::Path(path)) = argument
            && let Some(name) = path.path.get_ident()
            && let Some(Binding::Const(replacement)) =
                self.bindings.get(&ParameterName::TypeOrConst(name.clone()))
        {
            *argument = GenericArgument::Const((*replacement).clone());
        } else {
            visit_mut::visit_generic_argument_mut(self, argument);
        }
    }

    fn visit_type_mut(&mut self, ty: &mut Type) {
        if let Type::Macro(mac) = ty
            && mac
                .mac
                .path
                .segments
                .last()
                .is_some_and(|name| name.ident == "List")
            && let Ok(items) = mac
                .mac
                .parse_body_with(Punctuated::<Type, Token![,]>::parse_terminated)
        {
            let items = items
                .iter()
                .map(|item| self.resolve(item))
                .collect::<Vec<_>>();
            mac.mac.tokens = quote::quote!(#(#items),*);
            return;
        }
        visit_mut::visit_type_mut(self, ty);
        if let Type::Path(path) = ty
            && path.qself.is_none()
            && path.path.leading_colon.is_none()
            && let Some(first) = path.path.segments.first()
            && first.arguments.is_empty()
            && let Some(&Binding::Type(replacement)) = self
                .bindings
                .get(&ParameterName::TypeOrConst(first.ident.clone()))
        {
            if path.path.segments.len() == 1 {
                *ty = replacement.clone();
            } else {
                let tail: Punctuated<_, Token![::]> =
                    path.path.segments.iter().skip(1).cloned().collect();
                *ty = parse_quote_spanned!(first.span()=> <#replacement>::#tail);
            }
        }
    }
}

pub(super) fn parameter_name(parameter: &GenericParam) -> &Ident {
    match parameter {
        GenericParam::Type(parameter) => &parameter.ident,
        GenericParam::Lifetime(parameter) => &parameter.lifetime.ident,
        GenericParam::Const(parameter) => &parameter.ident,
    }
}

fn collect_names(tokens: TokenStream, names: &mut HashSet<Ident>) {
    for token in tokens {
        match token {
            TokenTree::Ident(ident) => {
                names.insert(ident);
            }
            TokenTree::Group(group) => collect_names(group.stream(), names),
            _ => {}
        }
    }
}

pub(super) fn head_parameters<'a>(
    parameters: &'a Punctuated<GenericParam, Token![,]>,
    receiver: &Type,
    trait_arguments: &[Type],
) -> impl Iterator<Item = &'a GenericParam> {
    let mut names = HashSet::new();
    collect_names(receiver.to_token_stream(), &mut names);
    for argument in trait_arguments {
        collect_names(quote!(#argument), &mut names);
    }
    parameters
        .iter()
        .filter(move |parameter| names.contains(parameter_name(parameter)))
}

pub(super) fn parameters(
    input: syn::parse::ParseStream<'_>,
) -> Result<Punctuated<GenericParam, Token![,]>> {
    let contents;
    syn::bracketed!(contents in input);
    Punctuated::parse_terminated(&contents)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proc_macro2::{Delimiter, Group};
    use syn::{Generics, parse_quote};

    #[test]
    fn binding_preserves_grouping_when_substituted_into_references_and_pointers() {
        let generics: Generics = parse_quote!(<T>);
        let receiver: Type = parse_quote!(Wrapper<T>);
        let group = Group::new(Delimiter::None, quote!(dyn Service + Send));
        for pointee in [quote!((dyn Service + Send)), quote!(#group)] {
            let actual: Type = parse_quote!(Wrapper<#pointee>);
            let mut substitution =
                Substitution::for_receiver(&generics.params, &receiver, &actual).unwrap();
            for (need, expected) in [
                (parse_quote!(&T), parse_quote!(&#pointee)),
                (parse_quote!(*const T), parse_quote!(*const #pointee)),
            ] {
                let resolved = substitution.resolve(&need);
                let reparsed = syn::parse2::<Type>(resolved.into_token_stream()).unwrap();
                assert_eq!(reparsed, expected);
            }
        }
    }

    #[test]
    fn a_renamed_head_does_not_bind_equally_many_arguments_by_position() {
        let generics: Generics = parse_quote!(<T, Peer, Intent>);
        let receiver: Type = parse_quote!(DriverStreamSet<StreamsOf<T>, Peer, Intent>);
        let registered: Type = parse_quote!(DriverStreamSetOf<Choices, Protocol, Extra>);
        let mut substitution =
            Substitution::for_receiver(&generics.params, &receiver, &registered).unwrap();
        let declared_kind = [parse_quote!(Established<T>)];
        let actual_kind = [parse_quote!(Established<Choices>)];
        substitution
            .bind_arguments(&generics.params, &declared_kind, &actual_kind)
            .unwrap();

        let mut parameters = generics.params.iter();
        let choices: GenericArgument = parse_quote!(Choices);
        assert_eq!(
            substitution.argument(parameters.next().unwrap()),
            Some(choices)
        );
        for hidden in parameters {
            assert!(substitution.argument(hidden).is_none());
            assert!(substitution.can_be_concealed(hidden));
        }
    }

    #[test]
    fn repeated_type_spellings_are_independent_of_binding_order() {
        let generics: Generics = parse_quote!(<T>);
        let receiver: Type = parse_quote!(Notify<T>);
        let declared_args = [parse_quote!(T)];
        let actual_spellings: [Type; 2] = [parse_quote!(Ready), parse_quote!(events::Ready)];

        let inspect = |index: usize| {
            let spelling = &actual_spellings[index];
            let actual_receiver: Type = parse_quote!(Notify<#spelling>);
            let other = [actual_spellings[1 - index].clone()];
            let mut substitution =
                Substitution::for_receiver(&generics.params, &receiver, &actual_receiver).unwrap();
            substitution
                .bind_arguments(&generics.params, &declared_args, &other)
                .unwrap();
            (
                substitution.argument(generics.params.first().unwrap()),
                substitution.alternate_types["T"]
                    .keys()
                    .cloned()
                    .collect::<Vec<_>>(),
            )
        };
        let first = inspect(0);
        assert_eq!(first, inspect(1));
        assert_eq!(first.1.len(), 2);
    }

    #[test]
    fn an_elided_lifetime_can_be_inferred_and_conflicts_keep_its_apostrophe() {
        let generics: Generics = parse_quote!(<'a>);
        let declared: Type = parse_quote!(Point<'a>);
        let elided: Type = parse_quote!(Point<'_>);
        let inferred: GenericArgument = parse_quote!('_);
        let mut substitution =
            Substitution::for_receiver(&generics.params, &declared, &elided).unwrap();
        assert_eq!(
            substitution.argument(generics.params.first().unwrap()),
            Some(inferred)
        );
        let declared = [parse_quote!(&'a Meter), parse_quote!(&'a Meter)];
        let actual = [parse_quote!(&'first Meter), parse_quote!(&'second Meter)];
        let error = substitution
            .bind_arguments(&generics.params, &declared, &actual)
            .unwrap_err();
        assert_eq!(
            error.to_string(),
            "conflicting bindings for impl parameter `'a`: `'first` and `'second`"
        );
    }

    fn applies(parameters: &Generics, declared: Type, actual: Type, qualified: bool) -> bool {
        matches_pattern(&parameters.params, &declared, &actual, qualified)
    }

    #[test]
    fn a_pattern_matches_by_last_segment_with_parameters_standing_for_any_type() {
        let generics: Generics = parse_quote!(<O, L>);
        assert!(applies(
            &generics,
            parse_quote!(Owner<O>),
            parse_quote!(Owner<Fields>),
            false
        ));
        assert!(applies(
            &generics,
            parse_quote!(O),
            parse_quote!(Owner<Fields>),
            false
        ));
        assert!(applies(
            &generics,
            parse_quote!(O::Assoc),
            parse_quote!(Owner),
            false
        ));
        assert!(applies(
            &generics,
            parse_quote!(a::Owner),
            parse_quote!(b::Owner),
            false
        ));
        assert!(!applies(
            &generics,
            parse_quote!(Owner<O>),
            parse_quote!(Other<Fields>),
            false
        ));
        assert!(!applies(
            &generics,
            parse_quote!((O, L)),
            parse_quote!((A,)),
            false
        ));
        assert!(!applies(
            &generics,
            parse_quote!(&O),
            parse_quote!(&mut A),
            false
        ));
    }

    #[test]
    fn a_qualified_pattern_needs_the_same_path_unless_a_parameter_is_named() {
        let generics: Generics = parse_quote!(<O>);
        assert!(!applies(
            &generics,
            parse_quote!(Owner),
            parse_quote!(right::Owner),
            true
        ));
        assert!(applies(
            &generics,
            parse_quote!(right::Owner),
            parse_quote!(right::Owner),
            true
        ));
        assert!(!applies(
            &generics,
            parse_quote!(left::Owner),
            parse_quote!(Owner),
            true
        ));
    }
}
