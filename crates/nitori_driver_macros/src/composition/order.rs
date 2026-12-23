//! Check the reactions read from the parts' declarations against the parts'
//! types, once for each node kind.
//!
//! The composition picks the reactions of a firing by how the points are
//! written. That is right if the declarations it read are those on the route,
//! in order, and no point is written in two ways. An external loan can fire a
//! point at any kind, so every kind is compared once a part reacts to a point
//! of its own. `Model::checks_point` names the points whose reactions are
//! compared on their own as well.

use std::collections::BTreeMap;

use proc_macro2::{Span, TokenStream};
use quote::{format_ident, quote};

use super::{
    Model, advanced::FireRunners, at, driver_crate::DriverCrate, needs, reaction, spelling,
    spells_crate,
};

pub(super) fn checks(model: &Model<'_>, runners: &FireRunners) -> TokenStream {
    let q = &model.composition.target;
    let checks = format_ident!(
        "__nitori_reaction_checks",
        span = Span::from(proc_macro::Span::def_site()),
    );
    // A point may be reachable only through Driver::lend. Check conditional
    // registrations there too, even when no scoped firing asks for a runner.
    let mut points = BTreeMap::new();
    let mut optional = BTreeMap::new();
    // The composition ignores what a part registers for a kind it lacks.
    for item in model.parts.iter().flat_map(|part| {
        model
            .nodes
            .iter()
            .flat_map(|node| at(&part.reactions, &node.view.kind))
    }) {
        if matches!(needs::lifecycle_point(&item.point), Ok(None)) {
            let name = spelling(&item.point);
            if item.guard.is_some() {
                optional.insert(name.clone(), &item.point);
            }
            points.insert(name, &item.point);
        }
    }
    // Look at every row, also one for a kind that no view is spelled like: it
    // may name a kind of the composition, and is then refused here rather than
    // at the first loan that fires its point.
    let reacts = model
        .parts
        .iter()
        .flat_map(|part| &part.reactions)
        .flat_map(|row| &row.items)
        .any(|item| matches!(needs::lifecycle_point(&item.point), Ok(None)));
    let mut groups = Vec::new();
    let mut fires = false;
    for (index, node) in model.nodes.iter().enumerate() {
        let kind = &node.view.kind;
        let declared = model.declared_reactions(index);
        let fired = runners.fires_at(index)
            || declared
                .iter()
                .any(|item| item.guard.is_some() && optional.contains_key(&spelling(&item.point)));
        // Empty points retain the local type check at the original firing.
        // The driver checks an empty lifecycle list through RunLifecycle for ().
        if !reacts && !fired && node.lifecycle.iter().all(Vec::is_empty) {
            continue;
        }
        fires |= fired;
        let lifecycle = needs::LIFECYCLE_POINTS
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
        let additional = optional.iter().filter_map(|(name, point)| {
            if !model.composition.check_points
                || spells_crate(name)
                || runners.has_runner(index, name)
            {
                return None;
            }
            let reactions = model.reactions(index, point);
            if !reactions.iter().any(|item| item.guard.is_some()) {
                return None;
            }
            let selected = reaction::selected(&reactions);
            Some(quote!(#point, #selected))
        });
        let points = runners.point_checks(index).cloned().chain(additional);
        let declared = declared.iter().map(|item| item.registered());
        groups.push(quote! {{
            let #checks = #DriverCrate::__private::reaction_checks::<
                #q, #kind, #DriverCrate::nitori_hetero::List![#(#declared),*]
            >();
            let _ = &#checks;
            #(#checks.point::<#points>();)*
            #(#lifecycle)*
        }});
    }
    // With `$crate` among the points every firing is compared by type instead.
    let distinct = (fires && !model.crate_points).then(|| {
        let points = points.values();
        quote! {
            #DriverCrate::__private::distinct_points::<
                #DriverCrate::nitori_hetero::List![#(#points),*]
            >();
        }
    });
    let guards = runners.type_checks();
    if groups.is_empty() && guards.is_empty() {
        return TokenStream::new();
    }
    model.composition.wrap_check(
        model.composition.views_span,
        quote!(#guards #distinct #(#groups)*),
    )
}
