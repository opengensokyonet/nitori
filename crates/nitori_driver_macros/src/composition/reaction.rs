//! Carry a registration's condition from its part to every use in a composition.
use proc_macro2::TokenStream;
use quote::{ToTokens, format_ident, quote};
use syn::{
    Error, GenericArgument, Generics, Path, PathArguments, Result, Token, Type,
    parse::{Parse, ParseStream},
};

use super::{DriverCrate, Model, Shares, needs, registration_spelling, spelling};

pub(super) struct ReactsTo {
    pub point: Type,
    pub reaction: Type,
    pub guard: Option<Guard>,
}

#[derive(Clone)]
pub(super) struct Guard {
    selector: Type,
    negated: bool,
    // A part alias can conceal the receiver of an associated type. Match
    // the item name here and require type equality on every excluded cycle.
    key: String,
}

impl Parse for ReactsTo {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        let point = input.parse()?;
        input.parse::<Token![=>]>()?;
        let reaction = input.parse()?;
        let guard = if input.parse::<Option<Token![if]>>()?.is_some() {
            Some(Guard {
                negated: input.parse::<Option<Token![!]>>()?.is_some(),
                selector: input.parse()?,
                key: String::new(),
            })
        } else {
            None
        };
        Ok(Self {
            point,
            reaction,
            guard,
        })
    }
}

impl ToTokens for ReactsTo {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        let Self {
            point,
            reaction,
            guard,
        } = self;
        tokens.extend(quote!(#point => #reaction));
        if let Some(guard) = guard {
            let selector = &guard.selector;
            let negate = guard.negated.then(|| quote!(!));
            tokens.extend(quote!(if #negate #selector));
        }
    }
}

impl Guard {
    pub fn resolve(&mut self, owner: &Type, q: &Type, index: usize) {
        self.key = match &self.selector {
            Type::Path(path) => path
                .path
                .segments
                .last()
                .expect("a type path has a name")
                .ident
                .to_string(),
            other => registration_spelling(other),
        };
        self.selector = syn::parse_quote!(<#owner as #DriverCrate::__private::ChoiceAt<
            #DriverCrate::call::PartsOf<#q>, #index
        >>::Choice);
    }

    pub fn choice(&self) -> TokenStream {
        let selector = &self.selector;
        if self.negated {
            quote!(<#selector as #DriverCrate::react::ReactionChoice>::Inverse)
        } else {
            quote!(#selector)
        }
    }

    pub fn enabled(&self) -> TokenStream {
        let choice = self.choice();
        quote!(<#choice as #DriverCrate::react::ReactionChoice>::ENABLED)
    }

    pub fn condition(&self) -> (&str, bool, &Type) {
        (&self.key, self.negated, &self.selector)
    }
}

impl ReactsTo {
    /// The declaration as a type of the composition `model`: its guard
    /// resolved, and a lifecycle point named through the driver, because the
    /// composition need not import it.
    pub fn registered(&self, model: &Model<'_>) -> TokenStream {
        let Self {
            point,
            reaction,
            guard,
        } = self;
        let point = match needs::lifecycle_point(point) {
            Ok(Some((edge, kind))) => {
                let name = format_ident!("{}", ["NodeStarted", "NodeEnding"][edge]);
                let kind = model
                    .nodes
                    .iter()
                    .map(|node| &node.view.kind)
                    .find(|declared| spelling(declared) == kind)
                    .expect("lifecycle kinds were validated");
                quote!(#DriverCrate::react::#name<#kind>)
            }
            _ => quote!(#point),
        };
        if let Some(guard) = guard {
            let choice = guard.choice();
            quote!(#DriverCrate::__private::Conditional<#point, #reaction, #choice>)
        } else {
            quote!(#DriverCrate::react::ReactsTo<#point, #reaction>)
        }
    }

    pub fn declaration(&self) -> TokenStream {
        let Self {
            point,
            reaction,
            guard,
        } = self;
        if let Some(guard) = guard {
            let choice = guard.choice();
            quote!(::nitori_driver::__private::Conditional<#point, #reaction, #choice>)
        } else {
            quote!(::nitori_driver::react::ReactsTo<#point, #reaction>)
        }
    }
}

// Resolve associated types in the part, including for concrete consumers that
// do not import (or cannot name) the trait declaring the associated type.
pub(super) fn choices(
    shares: &Shares,
    generics: &Generics,
    implemented: &Path,
    owner: &Type,
) -> Result<TokenStream> {
    let (params, _, predicates) = generics.split_for_impl();
    let mut implementations = TokenStream::new();
    for (index, guard) in shares
        .reactions
        .iter()
        .flat_map(|row| &row.items)
        .filter_map(|item| item.guard.as_ref())
        .enumerate()
    {
        let parts = implemented
            .segments
            .last()
            .and_then(|last| match &last.arguments {
                PathArguments::AngleBracketed(args) => args.args.first(),
                _ => None,
            });
        let Some(GenericArgument::Type(parts)) = parts else {
            return Err(Error::new_spanned(
                implemented,
                "expected Part<L> for a conditional reaction",
            ));
        };
        let selector = &guard.selector;
        implementations.extend(quote! {
            impl #params ::nitori_driver::__private::ChoiceAt<#parts, #index> for #owner #predicates {
                type Choice = #selector;
            }
        });
    }
    Ok(implementations)
}

/// Build the actual list in the same order as the point filter. A disabled
/// entry leaves its tail untouched, including across list segment boundaries.
pub(super) fn selected(items: &[&ReactsTo]) -> TokenStream {
    if items.iter().all(|item| item.guard.is_none()) {
        let types = items.iter().map(|item| &item.reaction);
        return quote!(#DriverCrate::nitori_hetero::List![#(#types),*]);
    }
    let empty = quote!(#DriverCrate::nitori_hetero::list::List0);
    items.iter().rev().fold(empty, |tail, item| {
        let reaction = &item.reaction;
        if let Some(guard) = &item.guard {
            let choice = guard.choice();
            quote!(<#choice as #DriverCrate::react::ReactionChoice>::Prepend<#reaction, #tail>)
        } else {
            quote!(<#tail as #DriverCrate::nitori_hetero::list::List>::Prepended<#reaction>)
        }
    })
}
