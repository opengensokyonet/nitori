//! Instantiate the type parameters visible in an exported declaration.

use std::collections::{HashMap, HashSet};

use proc_macro2::{TokenStream, TokenTree};
use quote::{ToTokens, quote};
use syn::{
    Expr, GenericArgument, GenericParam, Ident, PathArguments, Result, Token, Type,
    parse_quote_spanned,
    punctuated::Punctuated,
    spanned::Spanned,
    visit_mut::{self, VisitMut},
};

#[derive(Default)]
pub(super) struct Substitution<'a> {
    types: HashMap<Ident, &'a Type>,
    values: HashMap<Ident, GenericArgument>,
    concealed: HashSet<Ident>,
}

impl<'a> Substitution<'a> {
    pub fn for_receiver(
        parameters: &Punctuated<GenericParam, Token![,]>,
        declared: &Type,
        actual: &'a Type,
    ) -> Self {
        let mut substitute = Self::with_self(actual);
        substitute.bind(&Self::parameter_names(parameters), declared, actual, true);
        substitute
    }

    pub fn bind_arguments(
        &mut self,
        parameters: &Punctuated<GenericParam, Token![,]>,
        declared: &[Type],
        actual: &'a [Type],
    ) {
        let parameters = Self::parameter_names(parameters);
        for (declared, actual) in declared.iter().zip(actual) {
            self.bind(&parameters, declared, actual, false);
        }
    }

    fn parameter_names(parameters: &Punctuated<GenericParam, Token![,]>) -> HashSet<&Ident> {
        parameters.iter().map(parameter_name).collect()
    }

    pub fn with_self(receiver: &'a Type) -> Self {
        Self {
            types: HashMap::from([(Ident::new("Self", receiver.span()), receiver)]),
            ..Self::default()
        }
    }

    pub fn argument(&self, parameter: &GenericParam) -> Option<GenericArgument> {
        let name = parameter_name(parameter);
        match parameter {
            GenericParam::Type(_) => self
                .types
                .get(name)
                .map(|ty| GenericArgument::Type((*ty).clone())),
            GenericParam::Lifetime(_) => self.values.get(name).cloned(),
            GenericParam::Const(_) => self.values.get(name).cloned().or_else(|| {
                let value = self.types.get(name)?;
                Some(syn::parse_quote!({ #value }))
            }),
        }
    }

    pub fn can_be_concealed(&self, parameter: &GenericParam) -> bool {
        self.concealed.contains(parameter_name(parameter))
    }

    fn bind(
        &mut self,
        parameters: &HashSet<&Ident>,
        declared: &Type,
        actual: &'a Type,
        receiver_head: bool,
    ) {
        if let (Type::Tuple(declared), Type::Tuple(actual)) = (declared, actual) {
            if declared.elems.len() == actual.elems.len() {
                for (declared, actual) in declared.elems.iter().zip(&actual.elems) {
                    self.bind(parameters, declared, actual, false);
                }
            }
            return;
        }
        let Type::Path(declared) = declared else {
            return;
        };
        if declared.qself.is_some() {
            return;
        }
        if let Some(name) = declared.path.get_ident()
            && parameters.contains(name)
        {
            self.types.insert(name.clone(), actual);
            return;
        }
        let Some(segment) = declared.path.segments.last() else {
            return;
        };
        let PathArguments::AngleBracketed(declared_args) = &segment.arguments else {
            return;
        };
        let actual_segment = match actual {
            Type::Path(path) if path.qself.is_none() => path.path.segments.last(),
            _ => None,
        };
        let same_head = actual_segment.is_some_and(|actual| actual.ident == segment.ident);
        let actual_args = actual_segment
            .and_then(|actual| match &actual.arguments {
                PathArguments::AngleBracketed(arguments) => Some(&arguments.args),
                _ => None,
            })
            .into_iter()
            .flatten();
        if !receiver_head || !same_head {
            // A type alias can supply arguments absent from the registration
            // tokens. The receiver's own omitted arguments require an explicit
            // spelling when it has the same head as the export.
            for argument in declared_args.args.iter().skip(actual_args.clone().count()) {
                collect_names(argument.to_token_stream(), &mut self.concealed);
            }
        }
        for (declared, actual) in declared_args.args.iter().zip(actual_args) {
            match (declared, actual) {
                (GenericArgument::Type(declared), GenericArgument::Type(actual)) => {
                    self.bind(parameters, declared, actual, false);
                }
                (GenericArgument::Type(Type::Path(path)), GenericArgument::Const(value))
                    if let Some(name) = path.path.get_ident()
                        && parameters.contains(name) =>
                {
                    self.values
                        .insert(name.clone(), GenericArgument::Const(value.clone()));
                }
                (GenericArgument::Const(Expr::Path(path)), GenericArgument::Const(value))
                    if let Some(name) = path.path.get_ident()
                        && parameters.contains(name) =>
                {
                    self.values
                        .insert(name.clone(), GenericArgument::Const(value.clone()));
                }
                (GenericArgument::Lifetime(declared), GenericArgument::Lifetime(actual))
                    if parameters.contains(&declared.ident) =>
                {
                    self.values.insert(
                        declared.ident.clone(),
                        GenericArgument::Lifetime(actual.clone()),
                    );
                }
                _ => {}
            }
        }
    }

    pub fn resolve(&mut self, ty: &Type) -> Type {
        let mut ty = ty.clone();
        self.visit_type_mut(&mut ty);
        ty
    }
}

impl VisitMut for Substitution<'_> {
    fn visit_lifetime_mut(&mut self, lifetime: &mut syn::Lifetime) {
        if let Some(GenericArgument::Lifetime(replacement)) = self.values.get(&lifetime.ident) {
            *lifetime = replacement.clone();
        }
    }

    fn visit_expr_mut(&mut self, expr: &mut Expr) {
        if let Expr::Path(path) = expr
            && let Some(name) = path.path.get_ident()
            && let Some(GenericArgument::Const(replacement)) = self.values.get(name)
        {
            *expr = replacement.clone();
        } else {
            visit_mut::visit_expr_mut(self, expr);
        }
    }

    fn visit_generic_argument_mut(&mut self, argument: &mut GenericArgument) {
        if let GenericArgument::Type(Type::Path(path)) = argument
            && let Some(name) = path.path.get_ident()
            && let Some(replacement @ GenericArgument::Const(_)) = self.values.get(name)
        {
            *argument = replacement.clone();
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
            && let Some(&replacement) = self.types.get(&first.ident)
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

pub(super) fn parameters_outside_head<'a>(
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
        .filter(move |parameter| !names.contains(parameter_name(parameter)))
}

pub(super) fn parameters(
    input: syn::parse::ParseStream<'_>,
) -> Result<Punctuated<GenericParam, Token![,]>> {
    let contents;
    syn::bracketed!(contents in input);
    Punctuated::parse_terminated(&contents)
}
