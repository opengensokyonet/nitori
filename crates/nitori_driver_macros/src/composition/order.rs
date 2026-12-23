//! Check the reactions read from the parts' declarations against the parts'
//! types, once for each lend point.
//!
//! The composition picks the reactions of a firing by how the points are
//! written. That is right if the declarations it read are those on the route,
//! in order, and no point is written in two ways.

use std::collections::{BTreeMap, BTreeSet};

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
    let mut points = BTreeMap::new();
    let mut optional = BTreeSet::new();
    for item in model
        .parts
        .iter()
        .flat_map(|part| &part.reactions)
        .flat_map(|row| &row.items)
    {
        if matches!(needs::lifecycle_point(&item.point), Ok(None)) {
            let name = spelling(&item.point);
            if item.guard.is_some() {
                optional.insert(name.clone());
            }
            points.insert(name, &item.point);
        }
    }
    let mut groups = Vec::new();
    let mut fires = false;
    for (index, node) in model.nodes.iter().enumerate() {
        let kind = &node.view.kind;
        let declared = model.declared_reactions(index);
        let fired = runners.fires_at(index)
            || declared
                .iter()
                .any(|item| item.guard.is_some() && optional.contains(&spelling(&item.point)));
        // Empty points retain the local type check at the original firing.
        // The driver checks an empty lifecycle list through RunLifecycle for ().
        if !fired && node.lifecycle.iter().all(Vec::is_empty) {
            continue;
        }
        fires |= fired;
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
        let declared = declared.iter().map(|item| item.registered(model));
        groups.push(quote! {{
            let #checks = #DriverCrate::__private::reaction_checks::<
                #q, #kind, #DriverCrate::nitori_hetero::List![#(#declared),*]
            >();
            let _ = &#checks;
            #(#lifecycle)*
        }});
    }
    let distinct = fires.then(|| {
        let points = points.values();
        quote! {
            #DriverCrate::__private::distinct_points::<
                #DriverCrate::nitori_hetero::List![#(#points),*]
            >();
        }
    });
    let guards = runners.guard_checks();
    if groups.is_empty() && guards.is_empty() {
        return TokenStream::new();
    }
    model.composition.wrap_check(
        model.composition.views_span,
        quote!(#guards #distinct #(#groups)*),
    )
}
