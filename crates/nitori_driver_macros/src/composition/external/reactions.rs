//! Link each eligible reaction to the next one in registration order, or leave
//! the types to find them when points are named through `$crate`.

use std::collections::BTreeMap;

use proc_macro2::TokenStream;
use quote::quote;

use super::{Model, spelling};
use crate::composition::{at, driver_crate::DriverCrate, needs};

pub(super) fn facts(model: &Model<'_>) -> TokenStream {
    let q = &model.composition.target;
    let decl_trail = model.composition.impl_decl_trail();
    let where_clause = model.composition.where_clause();
    // Every registration, though several name one point: points of two crates
    // can be spelled alike.
    let registered = model
        .parts
        .iter()
        .flat_map(|part| {
            model
                .nodes
                .iter()
                .flat_map(|node| at(&part.reactions, &node.view.kind))
        })
        .map(|registration| &registration.point)
        .filter(|point| !matches!(needs::lifecycle_point(point), Ok(Some(_))))
        .collect::<Vec<_>>();
    if model.crate_points {
        return model
            .nodes
            .iter()
            .map(|node| {
                let kind = &node.view.kind;
                quote! {
                    impl<#decl_trail __NitoriPoint: #DriverCrate::react::Point>
                        __nitori_lending::ReactionsAt<
                            __nitori_lending::Fact<(#kind, __NitoriPoint)>
                        > for #q #where_clause
                    {
                        type First = __nitori_lending::Declared<
                            #DriverCrate::nitori_hetero::List![#(#registered),*]
                        >;
                    }
                }
            })
            .collect();
    }
    let points = registered
        .into_iter()
        .map(|point| (spelling(point), point))
        .collect::<BTreeMap<_, _>>();

    let mut facts = TokenStream::new();
    for (origin, node) in model.nodes.iter().enumerate() {
        let kind = &node.view.kind;
        for point in points.values() {
            let reactions = model.reactions(origin, point);
            // A link skips disabled entries before the external loan solver
            // asks whether their needs can be projected.
            let mut next = quote!(__nitori_lending::NoReaction);
            for (index, item) in reactions.into_iter().enumerate().rev() {
                let reaction = &item.reaction;
                facts.extend(quote! {
                    impl<#decl_trail> __nitori_lending::ReactionAt<
                        __nitori_lending::Fact<(#kind, #point, __nitori_lending::ReactionIndex<#index>)>
                    > for #q #where_clause {
                        type Reaction = #reaction;
                        type Next = #next;
                    }
                });
                let current = quote!(__nitori_lending::ReactionIndex<#index>);
                next = if let Some(guard) = &item.guard {
                    let choice = guard.choice();
                    // Refer to the suffix instead of expanding it again at each link.
                    quote!(<#choice as #DriverCrate::react::ReactionChoice>::Select<
                        #current, <Self as __nitori_lending::ReactionAt<
                            __nitori_lending::Fact<(#kind, #point, #current)>
                        >>::Next
                    >)
                } else {
                    current
                };
            }
            facts.extend(quote! {
                impl<#decl_trail> __nitori_lending::ReactionsAt<
                    __nitori_lending::Fact<(#kind, #point)>
                > for #q #where_clause {
                    type First = #next;
                }
            });
        }
    }
    facts
}
