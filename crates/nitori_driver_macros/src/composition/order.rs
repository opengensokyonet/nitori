//! Check all nonempty reaction lists for a lend point against the same route.

use std::collections::BTreeMap;

use proc_macro2::{Span, TokenStream};
use quote::{format_ident, quote};

use super::{Model, advanced::FireRunners, driver_crate::DriverCrate, needs, reaction, spelling};

pub(super) fn checks(model: &Model<'_>, runners: &FireRunners) -> TokenStream {
    let q = &model.composition.target;
    let checks = format_ident!(
        "__nitori_reaction_checks",
        span = Span::from(proc_macro::Span::def_site()),
    );
    // A point may be reachable only through Driver::lend. Check conditional
    // registrations there too, even when no scoped firing asks for a runner.
    let mut optional = BTreeMap::new();
    for item in model
        .parts
        .iter()
        .flat_map(|part| &part.reactions)
        .flat_map(|row| &row.items)
    {
        if item.guard.is_some() && matches!(needs::lifecycle_point(&item.point), Ok(None)) {
            optional.insert(spelling(&item.point), &item.point);
        }
    }
    let mut groups = Vec::new();
    for (index, node) in model.nodes.iter().enumerate() {
        let kind = &node.view.kind;
        let additional = optional.iter().filter_map(|(key, point)| {
            if runners.has_order(index, key) {
                return None;
            }
            let reactions = model.reactions(index, point);
            if !reactions.iter().any(|item| item.guard.is_some()) {
                return None;
            }
            let selected = reaction::selected(&reactions);
            Some(quote!(#point, #selected))
        });
        let mut points = runners.orders(index).cloned().chain(additional).peekable();
        // Empty points retain the local type check at the original firing.
        // The driver checks an empty lifecycle list through RunLifecycle for ().
        if points.peek().is_none() && node.lifecycle.iter().all(Vec::is_empty) {
            continue;
        }
        let lifecycle = ["NodeStarted", "NodeEnding"]
            .into_iter()
            .zip(&node.lifecycle)
            .filter(|(_, reactions)| !reactions.is_empty())
            .map(|(point, reactions)| {
                let point = format_ident!("{point}");
                let selected = reaction::selected(reactions);
                quote! {
                    #checks.lifecycle::<
                        #DriverCrate::react::#point<#kind>,
                        #selected,
                    >();
                }
            });
        groups.push(quote! {{
            let #checks = #DriverCrate::__private::reaction_checks::<#q, #kind, _>();
            #(#checks.point::<#points>();)*
            #(#lifecycle)*
        }});
    }
    let guards = runners.guard_checks();
    if groups.is_empty() && guards.is_empty() {
        return TokenStream::new();
    }
    model
        .composition
        .wrap_check(model.composition.views_span, quote!(#guards #(#groups)*))
}
