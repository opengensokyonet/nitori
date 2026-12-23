//! Emit the current named-plan DSL, with field names assigned by the composition.

use crate::composition::driver_crate::DriverCrate;

use std::collections::HashSet;

use proc_macro2::TokenStream;
use quote::{format_ident, quote, quote_spanned};
use syn::{Ident, Index, Result, Type};

use super::{
    Answers, BuiltFields, Model, NeedsFor, advanced, answer,
    needs::{Fields, Needs, prefix},
    scoped,
};

/// Emit the value layout defined by `nitori_hetero::__list_layout!`.
pub(super) fn list_value(values: impl IntoIterator<Item = TokenStream>) -> TokenStream {
    let values: Vec<_> = values.into_iter().collect();
    // The leading segment holds the remainder; every following segment holds seven.
    values.rchunks(7).fold(
        quote!(#DriverCrate::nitori_hetero::list::List0),
        |tail, items| {
            let shape = format_ident!("List{}", items.len());
            quote!(#DriverCrate::nitori_hetero::list::#shape(#(#items,)* #tail))
        },
    )
}

/// Emit direct tuple-field access to element `index` of a `len`-element `List!`.
fn list_slot_access(receiver: TokenStream, index: usize, len: usize) -> TokenStream {
    debug_assert!(index < len);
    let head_len = if len.is_multiple_of(7) { 7 } else { len % 7 };
    if index < head_len {
        let field = Index::from(index);
        return quote!(#receiver.#field);
    }
    let head_tail = Index::from(head_len);
    let mut access = quote!(#receiver.#head_tail);
    let rem = index - head_len;
    for _ in 0..(rem / 7) {
        access = quote!(#access.7);
    }
    let field = Index::from(rem % 7);
    quote!(#access.#field)
}

#[cfg(test)]
#[test]
fn generated_list_values_match_list_macro_for_zero_through_sixteen_items() {
    macro_rules! check_prefixes {
        ([$($value:literal),*]; $($next:literal),*) => {
            let values = [$(quote!($value)),*];
            let len = values.len();
            assert_eq!(
                list_value(values).to_string(),
                crate::list![$(quote!($value)),*].tokens().to_string(),
                "list with {len} elements",
            );
            check_prefixes!(@extend [$($value),*]; $($next),*);
        };
        (@extend [$($value:literal),*]; $next:literal $(, $more:literal)*) => {
            check_prefixes!([$($value,)* $next]; $($more),*);
        };
        (@extend [$($value:literal),*];) => {};
    }
    check_prefixes!([]; 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15);
}

#[cfg(test)]
#[test]
fn list_slot_access_matches_segmented_layout() {
    assert_eq!(list_slot_access(quote!(s), 0, 1).to_string(), "s . 0");
    assert_eq!(list_slot_access(quote!(s), 6, 7).to_string(), "s . 6");
    assert_eq!(list_slot_access(quote!(s), 0, 8).to_string(), "s . 0");
    assert_eq!(list_slot_access(quote!(s), 1, 8).to_string(), "s . 1 . 0");
    assert_eq!(list_slot_access(quote!(s), 7, 8).to_string(), "s . 1 . 6");
    assert_eq!(list_slot_access(quote!(s), 0, 15).to_string(), "s . 0");
    assert_eq!(list_slot_access(quote!(s), 1, 15).to_string(), "s . 1 . 0");
    assert_eq!(
        list_slot_access(quote!(s), 8, 15).to_string(),
        "s . 1 . 7 . 0"
    );
    assert_eq!(
        list_slot_access(quote!(s), 14, 15).to_string(),
        "s . 1 . 7 . 6"
    );
    assert_eq!(list_slot_access(quote!(s), 13, 14).to_string(), "s . 7 . 6");
}

pub(super) fn composition(model: &Model<'_>, answers: &Answers) -> Result<TokenStream> {
    let mut batch = answers.batch();
    let mut node_operations = Vec::new();
    for index in 0..model.nodes.len() {
        node_operations.extend(batch.expand(|| operations(model, answers, index))?);
    }
    let scoped_operations = if model.composition.scoped.is_empty() {
        None
    } else {
        batch.expand(|| scoped::generate(model, answers))?
    };
    batch.complete()?;

    let q = &model.composition.name;
    let q_ty = &model.composition.target;
    let decl_lead = model.composition.impl_decl_lead();
    let args_lead = model.composition.type_args_lead();
    let where_clause = model.composition.where_clause();
    let gen_group = model.composition.gen_group();
    let root = &model.composition.root;
    let clock = &model.composition.clock;
    let priority = &model.composition.priority;
    let contributions = model
        .composition
        .contributions
        .as_ref()
        .map(|ty| quote!(, #ty));
    let visibility = &model.nodes[0].view.visibility;
    let parts = &model.composition.parts;
    let layout = format_ident!("{q}Rows");
    let operation_set = format_ident!("{q}Operations");
    let budget = model
        .composition
        .budget
        .as_ref()
        .map(|budget| quote!(budget [#budget]));
    let service = model
        .composition
        .service
        .as_ref()
        .map(|service| quote!(service [#service]));
    let pack = format_ident!("{q}Pack");
    let tables = format_ident!("{q}Tables");
    let view_scope =
        DriverCrate::is_overridden().then(|| quote!(view_scope [__NitoriScope = #q_ty]));

    let mut callbacks = advanced::locator_helpers(model);
    let mut view_fields = Vec::new();
    let ambiguous = model
        .nodes
        .iter()
        .map(|node| {
            let mut seen = HashSet::new();
            node.components
                .iter()
                .map(|component| component.spelling.as_str())
                .filter(|ty| !seen.insert(*ty))
                .collect::<HashSet<_>>()
        })
        .collect::<Vec<_>>();
    let mut child_views = Vec::new();
    let mut rows = Vec::new();
    let mut operation_refs = Vec::new();
    let mut kind_tables = Vec::new();
    let root_build = format_ident!("{q}Build0");
    for (index, (node, ops)) in model.nodes.iter().zip(node_operations).enumerate() {
        let view = &node.view.name;
        let view_visibility = &node.view.visibility;
        let kind = &node.view.kind;
        let storage = format_ident!("{view}Storage");
        let wakers = format_ident!("{view}Wakers");
        let field_callbacks = (0..parts.len())
            .map(|owner| {
                let cols = node
                    .components
                    .iter()
                    .filter(|component| component.owner == owner)
                    .map(|component| {
                        let name = &component.field;
                        let ty = component.ty;
                        quote!(#name: #ty)
                    });
                let share = format_ident!("__nitori_{q}_{index}_row_{owner}");
                callbacks.push(quote! {
                    #[allow(non_snake_case)]
                    macro_rules! #share {
                        ([$($next:tt)+] ($($state:tt)*) ()) => {
                            $($next)+! { $($state)* => [#(#cols),*] }
                        };
                    }
                });
                quote!([#share]())
            })
            .collect::<Vec<_>>();
        rows.push(quote!(#view_visibility #storage for [#kind] { #(#field_callbacks),* }));
        if let Some(child) = &node.view.child {
            let path = route(model, index);
            let via = path.iter().map(|&(parent, child)| {
                let parent_view = &model.nodes[parent].view;
                let parent = &parent_view.kind;
                let ancestor = &parent_view.name;
                let child = &model.nodes[child].view.kind;
                quote!([#parent => #child; #ancestor])
            });
            let key = child.key.as_ref().map(|ty| quote!(key [#ty]));
            child_views.push(quote! {
                #view_visibility #view, #wakers for [#kind] from #storage #key
                    via [#(#via)*] { #(#field_callbacks),* }
            });
        } else {
            child_views.insert(
                0,
                quote!(#view_visibility root_view #view, #wakers from #storage { #(#field_callbacks),* }),
            );
        }

        let Ops {
            declarations,
            helpers,
            component_plans,
            handler_plan,
            started,
            ending,
        } = ops;
        callbacks.extend(helpers);
        let operation_callback = format_ident!("__nitori_{q}_{index}_operations");
        callbacks.push(quote! {
            #[allow(non_snake_case)]
            macro_rules! #operation_callback {
                (operations [$($next:tt)+] ($($state:tt)*) ()) => {
                    $($next)+! { $($state)* => [#(#declarations)*] }
                };
            }
        });
        operation_refs.push(quote!([#operation_callback]()));

        let table = format_ident!("kind_{index}");
        let plans = &component_plans;
        let handler = handler_plan;
        let build = node.parent.map(|_| {
            let plan = format_ident!("{q}Build{index}");
            quote!(build [#plan])
        });
        kind_tables.push(quote! {
            #table: #kind [#started, #ending] handler [#handler] components [#(#plans),*] #build
        });

        let mut seen = HashSet::new();
        let mut slot_types = Vec::new();
        let mut slot_values = Vec::new();
        let mut slot_components = Vec::new();
        let max_slots: usize = model
            .chain(index)
            .map(|node| model.nodes[node].components.len())
            .sum();
        let slot_width = usize::BITS - max_slots.leading_zeros();
        for node in model.chain(index) {
            let path = prefix(model, index, node);
            for component in &model.nodes[node].components {
                let ty = component.ty;
                let name = component.spelling.as_str();
                let is_ambiguous = ambiguous[node].contains(name);
                if !seen.insert(name) || is_ambiguous {
                    continue;
                }
                let field = &component.field;
                let slot_type = quote!(::core::option::Option<&'a mut #ty>);
                slot_types.push(slot_type);
                slot_values.push(quote!(::core::option::Option::Some(self.#path #field)));
                slot_components.push(ty);
                view_fields.push(quote! {
                    impl<'a #decl_lead> #DriverCrate::driver::ViewField<#ty> for #view<'a #args_lead> #where_clause {
                        type Field = &'a mut #ty;
                        fn into_field(self) -> Self::Field { self.#path #field }
                        fn field(&self) -> &#ty { self.#path #field }
                        fn field_mut(&mut self) -> &mut #ty { self.#path #field }
                        fn waker(&self) -> #DriverCrate::need::ComponentWaker {
                            self.#path wakers.#field
                        }
                    }
                });
            }
        }
        let total_slots = slot_types.len();
        for (slot_index, ty) in slot_components.into_iter().enumerate() {
            let slot_number = crate::bits_with_width(slot_index as u64, slot_width, &DriverCrate);
            let access = list_slot_access(quote!(slots), slot_index, total_slots);
            view_fields.push(quote! {
                impl<'a #decl_lead> #DriverCrate::driver::ViewFieldSlot<#ty> for #view<'a #args_lead> #where_clause {
                    type Index = #DriverCrate::driver::ViewFieldIndex<#slot_number>;
                    fn take_field(slots: &mut Self::Slots) -> Self::Field {
                        #access.take().expect("the requested view field occurs once in the selection")
                    }
                }
            });
        }
        let slot_values = list_value(slot_values);
        view_fields.push(quote! {
            impl<'a #decl_lead> #DriverCrate::driver::ViewFieldSlots for #view<'a #args_lead> #where_clause {
                type Slots = #DriverCrate::nitori_hetero::List![#(#slot_types),*];
                fn into_field_slots(self) -> Self::Slots {
                    #slot_values
                }
            }
            impl<'a #decl_lead> #view<'a #args_lead> #where_clause {
                /// Takes several components as mutable references with the original loan lifetime.
                ///
                /// List distinct component types in the desired order. Each type follows the
                /// same nearest-node and ambiguity rules as `ViewField`.
                #view_visibility fn into_fields<L: #DriverCrate::driver::SelectViewFields<Self>>(
                    self,
                ) -> L::Fields
                where L::Indices: #DriverCrate::driver::DistinctViewFields
                {
                    L::select(&mut #DriverCrate::driver::ViewFieldSlots::into_field_slots(self))
                }
            }
        });
    }
    if let Some(scoped::Plans {
        helpers,
        declarations,
    }) = scoped_operations
    {
        let operations = format_ident!("__nitori_{q}_scoped_operations");
        callbacks.push(quote! {
            #(#helpers)*
            #[allow(non_snake_case)]
            macro_rules! #operations {
                (operations [$($next:tt)+] ($($state:tt)*) ()) => {
                    $($next)+! { $($state)* => [#(#declarations)*] }
                };
            }
        });
        operation_refs.push(quote!([#operations]()));
    }
    // Model::new ensures the first view exists and is the root.
    let root_view = child_views.remove(0);
    let kinds = model.nodes.iter().map(|node| &node.view.kind);
    let views_span = model.composition.views_span;
    let driver = super::driver_crate::DriverPath::at(views_span);
    let check_view_order = model.composition.wrap_check(
        views_span,
        quote_spanned! { views_span =>
            #[allow(clippy::no_effect)]
            let _: () = <
                #driver::nitori_hetero::List![#(#kinds),*]
                as #driver::call::__pack::ViewsInPreorder<
                    <#root as #driver::call::__pack::AllKinds>::Kinds
                >
            >::CHECK;
        },
    );
    let external_facts = super::external::facts(model);
    let path_loans = &answers.path_loans.borrow().definitions;
    let positions = &answers.positions.borrow().definitions;
    let fire_runners = answers.fire_runners.borrow().definitions();
    let order_checks = super::order::checks(model, &answers.fire_runners.borrow());
    let (deferred, deferred_runner) = match answers.fire_runners.borrow().deferred_definition(model)
    {
        Some((name, definition)) => (quote!(deferred [#name]), definition),
        None => (TokenStream::new(), TokenStream::new()),
    };
    Ok(quote! {
        #check_view_order
        #order_checks
        #external_facts
        #path_loans
        #positions
        #fire_runners
        #deferred_runner
        #(#callbacks)*
        #DriverCrate::__compose_registered! {
            gen #gen_group
            impl for #q_ty: #root, #DriverCrate::nitori_hetero::List![#(#parts),*], #clock, #priority #contributions;
            #root_view
            #visibility operations #operation_set { #(#operation_refs,)* }
            node_views { #(#child_views)* }
            component_rows #visibility #layout { #(#rows)* }
            kind_tables #visibility #pack, #tables { #(#kind_tables),* }
            root_build [#root_build]
            #view_scope
            #budget
            #service
            #deferred
        }
        #(#view_fields)*
    })
}

struct Ops {
    declarations: Vec<TokenStream>,
    helpers: Vec<TokenStream>,
    /// The loan marker of each component, in the order of the node's components.
    component_plans: Vec<TokenStream>,
    /// The loan marker of the node's handler.
    handler_plan: TokenStream,
    started: TokenStream,
    ending: TokenStream,
}

fn operations(model: &Model<'_>, answers: &Answers, index: usize) -> Result<Ops> {
    let node = &model.nodes[index];
    let view = &node.view.name;
    let kind = &node.view.kind;
    let q = &model.composition.target;
    let args_lead = model.composition.type_args_lead();
    let mut declarations = Vec::new();
    let mut helpers = Vec::new();
    let mut component_plans = Vec::new();
    let mut batch = answers.batch();

    for component in &node.components {
        let ty = component.ty;
        let owner = &model.composition.parts[component.owner];
        let plan = &component.plan;
        let marker: Type = syn::parse_quote!(#plan);
        let needs = answer(model, answers, ty, NeedsFor::Component { owner, kind })?;
        let base = quote!(<#ty as #DriverCrate::component::Component<
            #owner, #DriverCrate::call::PartsOf<#q>, #kind
        >>::Needs);
        let vis = &model.nodes[0].view.visibility;
        if needs.is_empty_list() {
            // Compile cost: empty needs share one marker and one impl in the driver
            // crate instead of a marker and an impl for every component.
            component_plans.push(quote!(#DriverCrate::call::EmptyLoan));
            continue;
        }
        component_plans.push(quote!(#plan));
        helpers.push(quote! {
            /// The loan of the component's declared needs.
            #vis struct #plan;
        });
        if advanced::uses_projection(model, index, &needs) {
            helpers.extend(batch.expand(|| {
                advanced::binding(model, answers, index, &needs, &base, &quote!(#marker))
            })?);
        } else {
            declarations.push(binding(
                model,
                index,
                &marker,
                plan,
                &needs,
                base,
                &mut helpers,
            )?);
        }
    }
    for (slot, call) in node.calls.iter().enumerate() {
        let prefix = format_ident!("{view}Call{slot}");
        let needs = answer(model, answers, call, NeedsFor::Call(kind))?;
        let base = quote!(<#call as #DriverCrate::call::CallKind<#q, #kind>>::Needs);
        if needs.is_empty_list() {
            helpers.push(empty_binding(model, index, call));
        } else if advanced::uses_projection(model, index, &needs) {
            helpers.extend(batch.expand(|| {
                advanced::binding(model, answers, index, &needs, &base, &quote!(#call))
            })?);
        } else {
            declarations.push(binding(
                model,
                index,
                call,
                &prefix,
                &needs,
                base,
                &mut helpers,
            )?);
        }
    }
    let mut handler_plan = quote!(#DriverCrate::call::NoNeeds);
    if let Some(handler) = node.handler {
        let prefix = format_ident!("{view}Handler");
        handler_plan = quote!(#handler);
        let needs = answer(model, answers, handler, NeedsFor::Handler(kind))?;
        let priority = &model.composition.priority;
        let base =
            quote!(<#handler as #DriverCrate::request::HandleRequest<#kind, #priority>>::Needs);
        if needs.is_empty_list() {
            handler_plan = quote!(#DriverCrate::call::EmptyLoan);
        } else if advanced::uses_projection(model, index, &needs) {
            helpers.extend(batch.expand(|| {
                advanced::binding(model, answers, index, &needs, &base, &quote!(#handler))
            })?);
        } else {
            declarations.push(binding(
                model,
                index,
                handler,
                &prefix,
                &needs,
                base,
                &mut helpers,
            )?);
        }
    }
    let mut runners = Vec::new();
    for (edge, point) in ["started", "ending"].into_iter().enumerate() {
        let reactions = &node.lifecycle[edge];
        if reactions.is_empty() {
            runners.push(quote!(()));
            continue;
        }
        let when = format_ident!("{point}");
        let runner = format_ident!("{view}Lifecycle{edge}");
        let union = format_ident!("{runner}Loan");
        let point = if edge == 0 {
            format_ident!("NodeStarted")
        } else {
            format_ident!("NodeEnding")
        };
        let point_type = syn::parse_quote!(#DriverCrate::react::#point<#kind>);
        let inputs = reactions
            .iter()
            .map(|item| {
                answer(
                    model,
                    answers,
                    &item.reaction,
                    NeedsFor::Reaction(&point_type),
                )
            })
            .collect::<Result<Vec<_>>>()?;
        if reactions.iter().any(|item| item.guard.is_some())
            || inputs
                .iter()
                .any(|needs| advanced::requires_projection(model, index, needs))
        {
            let mut branches = Vec::new();
            for (slot, (item, needs)) in reactions.iter().zip(inputs).enumerate() {
                let reaction = &item.reaction;
                let enabled = item
                    .guard
                    .as_ref()
                    .map_or_else(|| quote!(true), |guard| guard.enabled());
                let marker = format_ident!("{runner}Binding{slot}");
                let base = quote!(<#reaction as #DriverCrate::react::Reaction<
                    #DriverCrate::react::#point<#kind>
                >>::Needs);
                if let Some(binding) = batch.expand(|| {
                    advanced::binding(model, answers, index, &needs, &base, &quote!(#marker))
                })? {
                    helpers.push(quote! { struct #marker; #binding });
                }
                branches.push(quote!([#reaction] with [#marker] if [#enabled]));
            }
            declarations.push(quote! {
                lifecycle #when [#runner] [#union] on [#kind] from_scoped { #(#branches)* }
            });
            runners.push(quote!(#runner));
            continue;
        }
        let mut branches = Vec::new();
        for (slot, item) in reactions.iter().enumerate() {
            let reaction = &item.reaction;
            let name = format_ident!("{runner}Fields{slot}");
            let method = format_ident!("lend_{slot}");
            let needs = answer(model, answers, reaction, NeedsFor::Reaction(&point_type))?;
            let Fields { fields, checks } = needs.fields(model, index)?;
            helpers.extend(checks);
            branches.push(quote!([#reaction] #method #name { #(#fields),* }));
        }
        declarations.push(quote! {
            lifecycle #when [#runner] [#union] on [#kind] from [#view<'a #args_lead>] {
                #(#branches)*
            }
        });
        runners.push(quote!(#runner));
    }
    batch.complete()?;
    declarations.push(build(model, answers, index)?);
    let ending = runners.remove(1);
    let started = runners.remove(0);
    Ok(Ops {
        declarations,
        helpers,
        component_plans,
        handler_plan,
        started,
        ending,
    })
}

fn empty_binding(model: &Model<'_>, index: usize, marker: &Type) -> TokenStream {
    let q = &model.composition.target;
    let decl_trail = model.composition.impl_decl_trail();
    let where_preds = model.composition.where_preds();
    let kind = &model.nodes[index].view.kind;
    // Compile cost: the impl is generic over the needs and its signature does not
    // name the component's `Needs` projection. A projection in the impl header and in
    // `bind`'s signature is normalized again in every impl's own parameter
    // environment (header, signature comparison, well-formedness), so it cannot be
    // shared between impls. "The needs are empty" is proved once where the marker
    // is used, through the where clause below.
    quote! {
        impl<#decl_trail __N> #DriverCrate::call::BindLoan<#q, #kind, __N> for #marker
        where
            #where_preds
            __N: #DriverCrate::need::Need,
            for<'a> #DriverCrate::nitori_hetero::list::List0:
                #DriverCrate::need::LoanValues<#DriverCrate::need::View<'a, __N, #DriverCrate::need::EmptyPos>>,
        {
            fn bind<R>(
                root: #DriverCrate::call::RootMut<'_, #q>,
                at: &#DriverCrate::structure::KeyAddress<#DriverCrate::call::RootOf<#q>, #kind>,
                _: &mut #DriverCrate::call::ContextOf<#q>,
                f: impl for<'a> FnOnce(#DriverCrate::need::View<'a, __N, #DriverCrate::need::EmptyPos>) -> R,
            ) -> ::core::option::Option<R> {
                #DriverCrate::call::bind_empty_loan::<#q, #kind, __N, R>(root, at, f)
            }
        }
    }
}

fn binding(
    model: &Model<'_>,
    index: usize,
    marker: &Type,
    prefix: &Ident,
    needs: &Needs,
    base: TokenStream,
    helpers: &mut Vec<TokenStream>,
) -> Result<TokenStream> {
    let node = &model.nodes[index];
    let kind = &node.view.kind;
    let view = &node.view.name;
    let args_lead = model.composition.type_args_lead();
    let union = format_ident!("{prefix}Loan");
    let branch = format_ident!("{prefix}Fields");
    let Fields { fields, checks } = needs.fields(model, index)?;
    helpers.extend(checks);
    let base = needs.signature_type(&base);
    Ok(quote! {
        call [#marker] [#union] needs [#base]
            on [#kind] from [#view<'a #args_lead>] {
                lend #branch { #(#fields),* }
            }
    })
}

fn route(model: &Model<'_>, index: usize) -> Vec<(usize, usize)> {
    let chain: Vec<_> = model.chain(index).rev().collect();
    chain.windows(2).map(|pair| (pair[0], pair[1])).collect()
}

fn build(model: &Model<'_>, answers: &Answers, index: usize) -> Result<TokenStream> {
    let node = &model.nodes[index];
    let q_name = &model.composition.name;
    let q = &model.composition.target;
    let kind = &node.view.kind;
    let storage = format_ident!("{}Storage", node.view.name);
    let plan = format_ident!("{q_name}Build{index}");
    let parts = &model.composition.parts;
    let own_args: Vec<_> = (0..parts.len())
        .map(|owner| format_ident!("_part_{owner}"))
        .collect();
    let mut loans = advanced::build::Loans::default();
    let mut constructors = Vec::new();
    for step in &node.builders {
        let ty = step.ty;
        let owner = &parts[step.owner];
        let own = &own_args[step.owner];
        let needs = answer(model, answers, ty, NeedsFor::Build { owner, kind })?;
        let advanced::Projection { position, body } =
            loans.project(model, answers, index, &needs, &mut constructors)?;
        let constructor = quote! {
            <#ty as #DriverCrate::component::Build<
                #owner, #DriverCrate::call::PartsOf<#q>, #kind
            >>::build::<#position>(
                _start, #own, args, #body,
            )
        };
        let construction = match &step.fields {
            BuiltFields::One(index) => {
                let field = &node.components[*index].field;
                quote!(let #field = #constructor;)
            }
            BuiltFields::Group(range) => {
                let outputs = &node.components[range.clone()];
                let fields = outputs.iter().map(|component| &component.field);
                let types = outputs.iter().map(|component| component.ty);
                quote! {
                    let #DriverCrate::nitori_hetero::list_pat![#(#fields),*]:
                        #DriverCrate::nitori_hetero::List![#(#types),*] = #constructor;
                }
            }
        };
        constructors.push(construction);
    }
    let fields = node.components.iter().map(|component| &component.field);
    let row = quote! {
        let #DriverCrate::nitori_hetero::list_pat![#(#own_args),*] = args;
        #(#constructors)*
        #storage::from_fields(#(#fields),*)
    };
    if node.parent.is_none() {
        return Ok(quote! { build root [#plan] on [#kind] { |_start, args| { #row } } });
    }
    let uses_key = loans.uses_key;
    let borrows_parent = loans.borrows_parent();
    let mut ancestors = Vec::new();
    let path = route(model, index);
    let lookup =
        (uses_key || borrows_parent).then(|| {
            let needed = if uses_key { path.len() } else { path.len() - 1 };
            let steps = path.iter().take(needed).enumerate().map(|(depth, &(parent, child))| {
            let parent = &model.nodes[parent].view.kind;
            let child = &model.nodes[child].view.kind;
            let final_step = depth == path.len() - 1;
            let bind_key = if final_step {
                quote!(let new_key = step.key;)
            } else if borrows_parent {
                let key = format_ident!("key_{depth}");
                ancestors.push((parent, child, key.clone()));
                quote!(let #key = step.key;)
            } else {
                TokenStream::new()
            };
            quote! {
                let step = #DriverCrate::driver::child_key_step::<#parent, #child, _>(route)?;
                let route = step.below;
                #bind_key
            }
        }).collect::<Vec<_>>();
            quote! {
                let route = _at.route();
                #(#steps)*
                let _ = route;
            }
        });
    let parent_address = if borrows_parent && let Some(parent) = node.parent {
        let parent = &model.nodes[parent].view.kind;
        let ancestor = ancestors.iter().rev().fold(
            quote!(#DriverCrate::structure::KeyAddress::<#parent, #parent>::here()),
            |address, (kind, child, key)| quote! {
                #DriverCrate::structure::KeyAddress::<#kind, #kind>::below::<#child, _, #parent>(
                    ::core::clone::Clone::clone(#key), #address,
                )
            },
        );
        quote! {
            let parent_address = #ancestor;
        }
    } else {
        TokenStream::new()
    };
    Ok(quote! {
        build child [#plan] on [#kind] {
            |_root, _at, _start, args, _context| {
                #lookup
                #parent_address
                Some({ #row })
            }
        }
    })
}
