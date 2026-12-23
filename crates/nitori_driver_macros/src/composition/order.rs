//! Check the reactions read from the parts' declarations against the parts'
//! types, once for each lend point.
//!
//! The composition picks the reactions of a firing by how the points are
//! written. That is right if the declarations it read are those on the route,
//! in order, and no point is written in two ways. `Model::checks_point` names
//! the points whose reactions are compared on their own as well.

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
    let mut points = BTreeMap::<_, Vec<_>>::new();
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
            // Any other spelling than `$crate`'s is one point.
            let may_differ = spells_crate(&name);
            let same = points.entry(name).or_default();
            if same.is_empty() || may_differ {
                same.push(&item.point);
            }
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
                .any(|item| item.guard.is_some() && optional.contains_key(&spelling(&item.point)));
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
        let additional = optional.iter().filter_map(|(name, point)| {
            if !model.checks_point(name) || runners.has_runner(index, name) {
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
    let distinct = fires.then(|| {
        let firsts = points.values().map(|same| same[0]);
        // The first point of each spelling is compared with the others above;
        // the rest are compared with every point spelled differently.
        let rest = points.iter().flat_map(|(name, same)| {
            let others = points
                .iter()
                .filter(move |(other, _)| *other != name)
                .flat_map(|(_, points)| points)
                .collect::<Vec<_>>();
            same[1..].iter().map(move |point| {
                quote! {
                    #DriverCrate::__private::distinct_from::<
                        #point, #DriverCrate::nitori_hetero::List![#(#others),*]
                    >();
                }
            })
        });
        quote! {
            #DriverCrate::__private::distinct_points::<
                #DriverCrate::nitori_hetero::List![#(#firsts),*]
            >();
            #(#rest)*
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
