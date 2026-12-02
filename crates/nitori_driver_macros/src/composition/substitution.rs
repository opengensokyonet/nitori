//! Instantiate the type parameters visible in an exported declaration.

use std::collections::{HashMap, HashSet};

use syn::{
    GenericArgument, GenericParam, Ident, PathArguments, Result, Token, Type, parse_quote_spanned,
    punctuated::Punctuated,
    spanned::Spanned,
    visit_mut::{self, VisitMut},
};

#[derive(Default)]
pub(super) struct Substitution<'a> {
    types: HashMap<Ident, &'a Type>,
}

impl<'a> Substitution<'a> {
    pub fn for_receiver(
        parameters: &Punctuated<GenericParam, Token![,]>,
        declared: &Type,
        actual: &'a Type,
    ) -> Self {
        let mut substitute = Self::default();
        substitute.bind(&Self::type_parameters(parameters), declared, actual);
        substitute
            .types
            .insert(Ident::new("Self", actual.span()), actual);
        substitute
    }

    pub fn set_type(&mut self, parameter: Ident, ty: &'a Type) {
        self.types.insert(parameter, ty);
    }

    pub fn bind_arguments(
        &mut self,
        parameters: &Punctuated<GenericParam, Token![,]>,
        declared: &[Type],
        actual: &'a [Type],
    ) {
        let parameters = Self::type_parameters(parameters);
        for (declared, actual) in declared.iter().zip(actual) {
            self.bind(&parameters, declared, actual);
        }
    }

    fn type_parameters(parameters: &Punctuated<GenericParam, Token![,]>) -> HashSet<&Ident> {
        parameters
            .iter()
            .filter_map(|param| match param {
                GenericParam::Type(param) => Some(&param.ident),
                _ => None,
            })
            .collect()
    }

    fn bind(&mut self, parameters: &HashSet<&Ident>, declared: &Type, actual: &'a Type) {
        if let (Type::Tuple(declared), Type::Tuple(actual)) = (declared, actual) {
            if declared.elems.len() == actual.elems.len() {
                for (declared, actual) in declared.elems.iter().zip(&actual.elems) {
                    self.bind(parameters, declared, actual);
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
        let Type::Path(actual_path) = actual else {
            return;
        };
        if actual_path.qself.is_some() {
            return;
        }
        let (Some(declared), Some(actual)) = (
            declared.path.segments.last(),
            actual_path.path.segments.last(),
        ) else {
            return;
        };
        if let (PathArguments::AngleBracketed(declared), PathArguments::AngleBracketed(actual)) =
            (&declared.arguments, &actual.arguments)
        {
            for (declared, actual) in declared.args.iter().zip(&actual.args) {
                if let (GenericArgument::Type(declared), GenericArgument::Type(actual)) =
                    (declared, actual)
                {
                    self.bind(parameters, declared, actual);
                }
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

pub(super) fn parameters(
    input: syn::parse::ParseStream<'_>,
) -> Result<Punctuated<GenericParam, Token![,]>> {
    let contents;
    syn::bracketed!(contents in input);
    Punctuated::parse_terminated(&contents)
}
