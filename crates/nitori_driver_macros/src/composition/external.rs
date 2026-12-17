//! Generate concrete facts for external need resolution.

mod fields;
mod members;
mod reactions;

use crate::composition::driver_crate::DriverCrate;

use std::collections::BTreeMap;

use proc_macro2::TokenStream;
use quote::quote;
use syn::Type;

use super::{Model, declarations::spelling};

pub(super) fn facts(model: &Model<'_>) -> TokenStream {
    let fields = fields::facts(model);
    let members = members::facts(model);
    let reactions = reactions::facts(model);
    let context = context_facts(model);
    quote! {
        const _: () = {
            use #DriverCrate::{
                __private::lending as __nitori_lending,
                call as __nitori_call, driver as __nitori_driver,
                need as __nitori_need, structure as __nitori_structure,
            };

            #fields
            #members
            #reactions
            #context
        };
    }
}

/// Keep the types that occur exactly once among the supplied registrations.
fn unique<V>(entries: impl IntoIterator<Item = (String, V)>) -> impl Iterator<Item = V> {
    let mut occurrences = BTreeMap::<_, Option<V>>::new();
    for (name, value) in entries {
        occurrences
            .entry(name)
            .and_modify(|entry| *entry = None)
            .or_insert(Some(value));
    }
    occurrences.into_values().flatten()
}

fn context_facts(model: &Model<'_>) -> TokenStream {
    let q = &model.composition.target;
    let decl_trail = model.composition.impl_decl_trail();
    let where_clause = model.composition.where_clause();
    let root = &model.composition.root;
    let requests = model.nodes.iter().map(|node| {
        let kind = &node.view.kind;
        let request = quote!(#DriverCrate::request::NodeRequest<#root, #kind>);
        quote! {
            impl<#decl_trail> __nitori_lending::RequestFor<__nitori_lending::Fact<#request>> for #q #where_clause {
                fn requests<'a>(
                    context: &__nitori_driver::OperationContext<'a, Self>,
                ) -> __nitori_need::RequestBox<'a, #request> {
                    __nitori_driver::kind_operation_context::<Self, #kind, _>(context).requests
                }
            }
        }
    });
    let selectors = model.composition.locators.iter().map(|locator| {
        let (component, kind, selector) = locator.external_registration(model);
        quote! {
            impl<#decl_trail> __nitori_lending::SelectAt<__nitori_lending::Fact<#component>> for #q #where_clause {
                type Target = #kind;

                fn select(
                    root: &__nitori_call::RootMut<'_, Self>,
                    from: &__nitori_structure::KeyRoute<#root>,
                ) -> __nitori_structure::KeyAddress<#root, Self::Target> {
                    #selector(root, from)
                }
            }
        }
    });
    quote!(#(#requests)* #(#selectors)*)
}

fn kind<'a>(model: &Model<'a>, index: usize) -> &'a Type {
    &model.nodes[index].view.kind
}
