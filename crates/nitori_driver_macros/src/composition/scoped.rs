//! Scoped loans whose fields are selected from the same needs as a call.

use crate::composition::driver_crate::DriverCrate;

use proc_macro2::TokenStream;
use quote::quote;
use syn::{
    Error, Ident, Result, Token, Type,
    parse::{Parse, ParseStream},
};

use super::{
    Answers, Model, advanced,
    declarations::{kw, spelling},
    group,
    needs::Needs,
};

pub(super) struct Plan {
    method: Option<Ident>,
    name: Ident,
    kind: Type,
    needs: Type,
}

impl Parse for Plan {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        let method = input.peek(Ident).then(|| input.parse()).transpose()?;
        let name = syn::parse2(group(input)?)?;
        input.parse::<kw::on>()?;
        let kind = syn::parse2(group(input)?)?;
        input.parse::<kw::needs>()?;
        let needs = syn::parse2(group(input)?)?;
        input.parse::<Token![;]>()?;
        Ok(Self {
            method,
            name,
            kind,
            needs,
        })
    }
}

pub(super) struct Plans {
    pub helpers: Vec<TokenStream>,
    pub declarations: Vec<TokenStream>,
}

pub(super) fn generate(model: &Model<'_>, answers: &Answers) -> Result<Plans> {
    let composition = &model.composition.target;
    let decl_trail = model.composition.impl_decl_trail();
    let where_clause = model.composition.where_clause();
    let mut helpers = Vec::new();
    let mut declarations = Vec::new();
    let mut batch = answers.batch();
    for Plan {
        method,
        name,
        kind,
        needs,
    } in &model.composition.scoped
    {
        let node = model
            .nodes
            .iter()
            .position(|node| spelling(&node.view.kind) == spelling(kind))
            .ok_or_else(|| {
                Error::new_spanned(kind, "the scoped plan needs a declared node view")
            })?;
        let inputs = Needs::parse(needs, Type::clone)?;
        let Some(advanced::Projection { position, body }) =
            batch.expand(|| advanced::project(model, answers, node, &inputs, &quote!(#name)))?
        else {
            continue;
        };
        let view = quote!(#DriverCrate::need::View<'a, #needs, #position>);
        helpers.push(quote! {
            impl<#decl_trail> #DriverCrate::call::BindLoan<#composition, #kind, #needs> for #name #where_clause {
                type Position = #position;
                fn bind<R>(
                    root: #DriverCrate::call::RootMut<'_, #composition>,
                    at: &#DriverCrate::structure::KeyAddress<#DriverCrate::call::RootOf<#composition>, #kind>,
                    context: &mut #DriverCrate::call::ContextOf<#composition>,
                    f: impl for<'a> FnOnce(#view) -> R,
                ) -> Option<R> {
                    <Self as #DriverCrate::driver::ScopedOperation<#composition, #kind>>::lend(root, at, context, f)
                }
            }
        });
        declarations.push(quote! {
            scoped #method [#name] [#view] on [#kind] {
                |root, at, context| { #body }
            }
        });
    }
    batch.complete()?;
    Ok(Plans {
        helpers,
        declarations,
    })
}
