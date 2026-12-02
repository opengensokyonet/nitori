//! Scoped loans whose fields are selected from the same needs as a call.

use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::{
    Error, Ident, Result, Token, Type,
    parse::{Parse, ParseStream},
};

use super::{
    Model, advanced,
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

pub(super) fn generate(model: &Model<'_>) -> Result<Plans> {
    let composition = &model.composition.name;
    let mut helpers = Vec::new();
    let mut declarations = Vec::new();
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
        let (position, body) = if advanced::uses_tree(model, node, &inputs) {
            let advanced::Projection { position, body } = advanced::project(model, node, &inputs)?;
            (position, body)
        } else {
            let source = &model.nodes[node].view.name;
            let fields = inputs.fields(model, node)?;
            let bindings = (0..fields.len()).map(|index| format_ident!("need_{index}"));
            let body = quote! {
                ::nitori_driver::driver::compile_loans!(
                    ScopedLoan [@project #source<'a>] { lend ScopedFields { #(#fields),* } }
                );
                let view = <#composition as ::nitori_driver::driver::OperationView<#kind>>::view(root, at, context)?;
                let _fields = ScopedFields::__project_view(view);
                Some(::nitori_driver::need::LoanValues::into_view(
                    ::nitori_driver::nitori_hetero::list![#(_fields.#bindings),*]
                ))
            };
            (quote!(::nitori_driver::need::EmptyPos), body)
        };
        let view = quote!(::nitori_driver::need::View<'a, #needs, #position>);
        helpers.push(quote! {
            impl ::nitori_driver::call::BindLoan<#composition, #kind, #needs> for #name {
                type Position = #position;
                fn bind<R>(
                    root: ::nitori_driver::call::RootMut<'_, #composition>,
                    at: &::nitori_driver::structure::KeyAddress<::nitori_driver::call::RootOf<#composition>, #kind>,
                    context: &mut ::nitori_driver::call::ContextOf<#composition>,
                    f: impl for<'a> FnOnce(#view) -> R,
                ) -> Option<R> {
                    <Self as ::nitori_driver::driver::ScopedOperation<#composition, #kind>>::lend(root, at, context, f)
                }
            }
        });
        declarations.push(quote! {
            scoped #method [#name] [#view] on [#kind] {
                |root, at, context| { #body }
            }
        });
    }
    Ok(Plans {
        helpers,
        declarations,
    })
}
