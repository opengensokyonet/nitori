use proc_macro2::TokenStream;
use quote::quote;
use syn::{
    Error, Generics, Ident, Result, Token, Type, braced, bracketed,
    parse::{Parse, ParseStream},
};

struct Binding {
    generics: Generics,
    composition: Type,
    kind: Type,
    binding: Type,
    needs: Type,
    root: Ident,
    at: Ident,
    context: Ident,
    callback: Ident,
    body: syn::Block,
}

fn argument(input: ParseStream<'_>) -> Result<Type> {
    let contents;
    bracketed!(contents in input);
    let ty = contents.parse()?;
    if !contents.is_empty() {
        return Err(contents.error("unexpected tokens after the binding type"));
    }
    Ok(ty)
}

impl Parse for Binding {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        input.parse::<Token![impl]>()?;
        let mut generics: Generics = input.parse()?;
        input.parse::<Token![for]>()?;
        let composition = input.parse()?;
        generics.where_clause = input.parse()?;
        input.parse::<Token![;]>()?;
        let kind = argument(input)?;
        let binding = argument(input)?;
        let needs = argument(input)?;
        let closure;
        braced!(closure in input);
        closure.parse::<Token![|]>()?;
        let root = closure.parse()?;
        closure.parse::<Token![,]>()?;
        let at = closure.parse()?;
        closure.parse::<Token![,]>()?;
        let context = closure.parse()?;
        closure.parse::<Token![,]>()?;
        let callback = closure.parse()?;
        closure.parse::<Token![|]>()?;
        let body = closure.parse()?;
        if !closure.is_empty() {
            return Err(Error::new(
                closure.span(),
                "unexpected input after the binding body",
            ));
        }
        Ok(Self {
            generics,
            composition,
            kind,
            binding,
            needs,
            root,
            at,
            context,
            callback,
            body,
        })
    }
}

pub(crate) fn generate(input: TokenStream) -> Result<TokenStream> {
    let Binding {
        generics,
        composition,
        kind,
        binding,
        needs,
        root,
        at,
        context,
        callback,
        body,
    } = syn::parse2(input)?;
    let (generics, _, constraints) = generics.split_for_impl();
    Ok(quote! {
        impl #generics ::nitori_driver::driver::PlanDepth<#composition, #kind> for #binding #constraints {
            const DEPTH: usize = 0;
        }

        impl #generics ::nitori_driver::call::BindLoan<#composition, #kind, #needs> for #binding #constraints {
            fn bind<__R>(
                #root: ::nitori_driver::call::RootMut<'_, #composition>,
                #at: &::nitori_driver::structure::KeyAddress<::nitori_driver::call::RootOf<#composition>, #kind>,
                #context: &mut ::nitori_driver::call::ContextOf<#composition>,
                #callback: impl for<'a> FnOnce(
                    ::nitori_driver::need::View<'a, #needs, ::nitori_driver::need::EmptyPos>
                ) -> __R,
            ) -> Option<__R> #body
        }
    })
}
