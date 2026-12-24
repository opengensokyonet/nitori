//! A direct loan of rows on the path to the lend point. The driver walks
//! the typed route. This composition selects its columns, once for each
//! distinct set of fields and borrow modes. Context, capability assembly,
//! checks and reaction dispatch belong to the individual use.

use std::collections::{BTreeMap, BTreeSet};

use proc_macro2::{Ident, Span, TokenStream};
use quote::{format_ident, quote};

use super::{
    Answers, Model, ProjectionScope,
    emit::{
        assemble, column_name, deferring, emit_contexts, kind_context, lent_clock, needed_contexts,
        wake_box,
    },
    resolve::{Borrow, Column, Plan, Selection},
    route::{live, route_type},
};
use crate::composition::{driver_crate::DriverCrate, list_value};

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Key {
    origin: usize,
    fields: BTreeMap<Column, Borrow>,
    sources: BTreeSet<usize>,
}

#[derive(Default)]
pub(in crate::composition) struct PathLoans {
    names: BTreeMap<Key, Ident>,
    pub(in crate::composition) definitions: TokenStream,
}

fn row(i: usize) -> Ident {
    format_ident!("_row_{i}")
}

fn source(i: usize) -> Ident {
    format_ident!("_source_{i}")
}

impl PathLoans {
    fn register(&mut self, model: &Model<'_>, key: Key) -> Ident {
        if let Some(name) = self.names.get(&key) {
            return name.clone();
        }
        let target = &model.composition.name;
        let id = self.names.len();
        let name = format_ident!(
            "__nitori_{target}_path_{id}",
            span = Span::from(proc_macro::Span::def_site())
        );
        let q = &model.composition.target;
        let kind = &model.nodes[key.origin].view.kind;
        let root = &model.composition.root;
        let decl_lead = model.composition.impl_decl_lead();
        let clause = model.composition.where_clause();
        let route = route_type(model, 0, key.origin);
        let mut pattern = quote!(());
        for i in model.chain(key.origin) {
            let row = row(i);
            let source = source(i);
            pattern = quote!(((#row, #source), #pattern));
        }
        let mut types = Vec::new();
        let mut fields = Vec::new();
        for (column, mode) in &key.fields {
            let field = &model.nodes[column.kind].components[column.slot];
            let ty = field.ty;
            let member = &field.field;
            let data = row(column.kind);
            let exclusive = (*mode == Borrow::Exclusive).then(|| quote!(mut));
            types.push(quote!(&'__nitori_loan #exclusive #ty));
            fields.push(quote!(&#exclusive #data.#member));
        }
        for &node in &key.sources {
            let source = source(node);
            types.push(quote!(#DriverCrate::driver::WakerSource));
            fields.push(quote!(#source));
        }
        self.definitions.extend(quote! {
            #[allow(non_snake_case, clippy::type_complexity)]
            #[inline]
            fn #name<'__nitori_loan #decl_lead>(
                root: #DriverCrate::call::RootMut<'__nitori_loan, #q>,
                at: &#DriverCrate::structure::KeyAddress<#root, #kind>,
            ) -> ::core::option::Option<(#(#types,)*)> #clause {
                let #pattern = #DriverCrate::driver::route_walk::path_rows::<
                    #route, #DriverCrate::call::PartsOf<#q>
                >(root.into_parts(), at.route())?;
                Some((#(#fields,)*))
            }
        });
        self.names.insert(key, name.clone());
        name
    }
}

fn on_path(need: &Selection<'_>) -> bool {
    match need {
        Selection::At { .. } | Selection::Under { .. } | Selection::Key(..) | Selection::NewKey => {
            false
        }
        Selection::List(items) => items.iter().all(on_path),
        Selection::Capability { need, .. } | Selection::Contribution { need, .. } => on_path(need),
        _ => true,
    }
}

pub(super) fn projection(
    model: &Model<'_>,
    answers: &Answers,
    origin: usize,
    plan: &Plan<'_>,
    scope: ProjectionScope,
) -> Option<TokenStream> {
    if !plan.needs.iter().all(on_path) {
        return members(model, origin, plan, scope);
    }
    let sources = plan
        .defers
        .iter()
        .copied()
        .chain(plan.wakers.iter().map(|column| column.kind))
        .collect::<BTreeSet<_>>();
    let (pattern, lookup) = if plan.fields.is_empty() && sources.is_empty() {
        (quote!(()), live(model, origin))
    } else {
        let bindings = plan
            .fields
            .keys()
            .map(|&column| column_name(column, "field"))
            .chain(sources.iter().copied().map(source))
            .collect::<Vec<_>>();
        let key = Key {
            origin,
            fields: plan.fields.clone(),
            sources,
        };
        let name = answers.path_loans.borrow_mut().register(model, key);
        let (_, generics, _) = model.composition.generics.split_for_impl();
        let arguments = generics.as_turbofish();
        (quote!((#(#bindings,)*)), quote!(#name #arguments(root, at)))
    };
    let contexts = emit_contexts(model, &needed_contexts(&plan.needs));
    let values = list_value(plan.needs.iter().map(|need| value(model, need)));
    Some(loan(scope, pattern, lookup, contexts, values))
}

fn loan(
    scope: ProjectionScope,
    pattern: TokenStream,
    lookup: TokenStream,
    contexts: TokenStream,
    values: TokenStream,
) -> TokenStream {
    let success = quote! {
        #contexts
        Some(#DriverCrate::need::LoanValues::into_view(#values))
    };
    match scope {
        ProjectionScope::Enclosing => quote! {
            let #pattern = #lookup?;
            #success
        },
        ProjectionScope::ShortLoan => quote! {
            match #lookup {
                ::core::option::Option::Some(#pattern) => { #success }
                ::core::option::Option::None => ::core::option::Option::None,
            }
        },
    }
}

fn value(model: &Model<'_>, need: &Selection<'_>) -> TokenStream {
    match need {
        Selection::Component(column, _) => {
            let field = column_name(*column, "field");
            quote!(#field)
        }
        Selection::Waker(column) => {
            let source = source(column.kind);
            let slot = column.slot;
            quote!(#source.component_at(#slot))
        }
        Selection::Address(_) => quote!(::core::clone::Clone::clone(at)),
        Selection::Requests(kind) => {
            let cx = kind_context(*kind);
            quote!(#cx.requests)
        }
        Selection::Clock(clock) => lent_clock(clock),
        Selection::Wakes(priority) => wake_box(priority),
        Selection::Defer {
            kind,
            point,
            runner,
        } => {
            let source = source(*kind);
            deferring(model, point, runner, &quote!(#source))
        }
        Selection::EmptyContribution(value) => value.clone(),
        Selection::List(items) => list_value(items.iter().map(|item| value(model, item))),
        Selection::Contribution { need, .. } => value(model, need),
        Selection::Capability { ty, need } => assemble(model, ty, need, value(model, need)),
        Selection::At { .. } | Selection::Under { .. } | Selection::Key(..) | Selection::NewKey => {
            unreachable!("checked by on_path")
        }
    }
}

// For a single Under of local fields the composition already supplies the
// route, including how it tracks the lend point. Don't emit a second walk.
fn members(
    model: &Model<'_>,
    origin: usize,
    plan: &Plan<'_>,
    scope: ProjectionScope,
) -> Option<TokenStream> {
    let [
        Selection::Under {
            anchor,
            member,
            need,
        },
    ] = plan.needs.as_slice()
    else {
        return None;
    };
    let q = &model.composition.target;
    let anchor_kind = &model.nodes[*anchor].view.kind;
    let member_kind = &model.nodes[*member].view.kind;
    let body = member_value(model, *member, need)?;
    let list = list_value([quote!(members)]);
    let members = quote! {
        #DriverCrate::__private::lending::lend_members::<#q, #anchor_kind, #member_kind, _>(
            root, at.route(), |_data| #body,
        )
    };
    // The loan descends only to the anchor.
    let lookup = if *anchor == origin {
        members
    } else {
        let live = live(model, origin);
        quote! {
            if ::core::option::Option::is_some(&#live) {
                #members
            } else {
                ::core::option::Option::None
            }
        }
    };
    Some(loan(
        scope,
        quote!(members),
        lookup,
        quote!(let _ = context;),
        list,
    ))
}

fn member_value(model: &Model<'_>, member: usize, need: &Selection<'_>) -> Option<TokenStream> {
    match need {
        Selection::Component(column, mode) if column.kind == member => {
            let field = &model.nodes[member].components[column.slot].field;
            let exclusive = (*mode == Borrow::Exclusive).then(|| quote!(mut));
            Some(quote!(&#exclusive _data.#field))
        }
        Selection::List(items) => Some(list_value(
            items
                .iter()
                .map(|item| member_value(model, member, item))
                .collect::<Option<Vec<_>>>()?,
        )),
        Selection::Contribution { need, .. } => member_value(model, member, need),
        _ => None,
    }
}
