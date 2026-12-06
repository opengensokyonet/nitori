//! Link each eligible reaction to the next one in registration order.

use std::collections::BTreeMap;

use proc_macro2::TokenStream;
use quote::quote;

use super::{Model, spelling};
use crate::composition::{at, needs};

pub(super) fn facts(model: &Model<'_>) -> TokenStream {
    let q = &model.composition.target;
    let decl_trail = model.composition.impl_decl_trail();
    let where_clause = model.composition.where_clause();
    let mut points = BTreeMap::new();
    for part in model.parts {
        for node in &model.nodes {
            for registration in at(&part.reactions, &node.view.kind) {
                let point = &registration.point;
                if needs::type_word(point)
                    .is_ok_and(|(name, _)| matches!(name.as_str(), "NodeStarted" | "NodeEnding"))
                {
                    continue;
                }
                points.insert(spelling(point), point);
            }
        }
    }

    let mut facts = TokenStream::new();
    for (origin, node) in model.nodes.iter().enumerate() {
        let kind = &node.view.kind;
        for point in points.values() {
            let reactions = model.reactions(origin, point);
            let count = reactions.len();
            let index_or_end = |index| {
                if index == count {
                    quote!(__nitori_lending::NoReaction)
                } else {
                    quote!(__nitori_lending::ReactionIndex<#index>)
                }
            };
            let first = index_or_end(0);
            facts.extend(quote! {
                impl<#decl_trail> __nitori_lending::ReactionsAt<#kind, #point> for #q #where_clause {
                    type First = #first;
                }
            });
            for (index, reaction) in reactions.into_iter().enumerate() {
                let next = index_or_end(index + 1);
                facts.extend(quote! {
                    impl<#decl_trail> __nitori_lending::ReactionAt<
                        #kind, #point, __nitori_lending::ReactionIndex<#index>
                    > for #q #where_clause {
                        type Reaction = #reaction;
                        type Next = #next;
                    }
                });
            }
        }
    }
    facts
}
