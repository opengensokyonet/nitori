//! Resolve a tree projection and generate the borrows of its selected rows.

mod branches;
mod contribution;
mod emit;
mod fixed;
mod resolve;
mod sequence;

use std::collections::HashSet;

use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::{
    Error, Expr, Result, Token, Type,
    parse::{Parse, ParseStream},
};

use super::{
    Answers, Model,
    declarations::{kw, spelling},
    group,
    needs::{Needs, diagnostic, items, type_word},
};

pub(super) struct Locator {
    component: Type,
    kind: Type,
    select: Expr,
}

impl Parse for Locator {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        let component = syn::parse2(group(input)?)?;
        input.parse::<kw::on>()?;
        let kind = syn::parse2(group(input)?)?;
        input.parse::<Token![=>]>()?;
        let select = input.parse()?;
        input.parse::<Token![;]>()?;
        Ok(Self {
            component,
            kind,
            select,
        })
    }
}

pub(super) fn validate_locators(model: &Model<'_>) -> Result<()> {
    let mut seen = HashSet::new();
    for locator in &model.composition.locators {
        if !seen.insert(spelling(&locator.component)) {
            return Err(Error::new_spanned(
                &locator.component,
                "a component has only one At selector",
            ));
        }
        let kind = kind_index(model, &locator.kind).ok_or_else(|| {
            Error::new_spanned(&locator.kind, "the At selector needs a declared node kind")
        })?;
        if !model.nodes[kind]
            .components
            .iter()
            .any(|component| spelling(component.ty) == spelling(&locator.component))
        {
            return Err(Error::new_spanned(
                &locator.component,
                "the At target kind must carry the component",
            ));
        }
    }
    Ok(())
}

fn locator<'a>(model: &'a Model<'_>, target: &Type) -> Result<(usize, &'a Locator)> {
    let name = spelling(target);
    let locator = model
        .composition
        .locators
        .iter()
        .find(|locator| spelling(&locator.component) == name)
        .ok_or_else(|| {
            Error::new_spanned(
                target,
                format!("declare an At selector for `{name}` in this composition"),
            )
        })?;
    let kind = kind_index(model, &locator.kind).expect("locator kinds were validated");
    Ok((kind, locator))
}

fn selector_name(model: &Model<'_>, locator: &Locator) -> syn::Ident {
    let index = model
        .composition
        .locators
        .iter()
        .position(|entry| core::ptr::eq(entry, locator))
        .expect("registered locator");
    let composition = &model.composition.name;
    format_ident!("__nitori_{composition}_locate_{index}")
}

pub(super) fn locator_helpers(model: &Model<'_>) -> Vec<TokenStream> {
    let q = &model.composition.name;
    let root = &model.composition.root;
    model.composition.locators.iter().map(|locator| {
        let name = selector_name(model, locator);
        let kind = &locator.kind;
        let select = &locator.select;
        quote! {
            #[allow(non_snake_case)]
            fn #name(
                root: &::nitori_driver::call::RootMut<'_, #q>,
                from: &::nitori_driver::structure::KeyRoute<#root>,
            ) -> ::nitori_driver::structure::KeyAddress<#root, #kind> {
                let select: fn(&::nitori_driver::call::RootMut<'_, #q>, &::nitori_driver::structure::KeyRoute<#root>)
                    -> ::nitori_driver::structure::KeyAddress<#root, #kind> = #select;
                select(root, from)
            }
        }
    }).collect()
}

fn kind_index(model: &Model<'_>, kind: &Type) -> Option<usize> {
    model
        .nodes
        .iter()
        .position(|node| spelling(&node.view.kind) == spelling(kind))
}

pub(super) fn request_kind(model: &Model<'_>, target: &Type) -> Option<usize> {
    let (word, args) = type_word(target).ok()?;
    if let ("NodeRequest", [root, kind]) = (word.as_str(), args.as_slice())
        && model.composition.is_root(root)
    {
        return kind_index(model, &model.composition.share_kind((*kind).clone()));
    }
    None
}

pub(super) fn uses_tree(model: &Model<'_>, origin: usize, needs: &Needs) -> bool {
    fn needs_tree(model: &Model<'_>, origin: usize, ty: &Type) -> bool {
        // Treat a nested canonical list as one item in its enclosing list.
        // The tree projector preserves that shape even for local fields.
        if resolve::list_type(ty) {
            return true;
        }
        type_word(ty).is_ok_and(|(word, args)| match (word.as_str(), args.as_slice()) {
            (
                "At" | "Under" | "OwnAddress" | "EachChild" | "SequentialNeeds" | "Fire" | "Cap"
                | "PartNeeds",
                _,
            ) => true,
            ("Requests", [target]) => request_kind(model, target)
                .is_some_and(|kind| !model.chain(origin).any(|ancestor| ancestor == kind)),
            ("FromPart", [_, inner]) => needs_tree(model, origin, inner),
            _ => false,
        })
    }
    needs
        .items
        .iter()
        .any(|need| needs_tree(model, origin, &need.resolved))
}

pub(super) struct Projection {
    pub position: TokenStream,
    pub body: TokenStream,
}

pub(super) fn project(
    model: &Model<'_>,
    answers: &Answers,
    origin: usize,
    needs: &Needs,
    marker: &TokenStream,
) -> Result<Projection> {
    let projected = project_with_state(model, answers, origin, needs, None, &[])?;
    Ok(with_marker(projected, marker))
}

fn with_marker(Projection { position, body }: Projection, marker: &TokenStream) -> Projection {
    Projection {
        position,
        body: quote! {
            type __NitoriPlan = #marker;
            let _ = ::core::marker::PhantomData::<__NitoriPlan>;
            #body
        },
    }
}

pub(super) fn project_component(
    model: &Model<'_>,
    answers: &Answers,
    origin: usize,
    needs: &Needs,
    slot: usize,
) -> Result<Projection> {
    let marker = &model.nodes[origin].components[slot].plan;
    let projected = project_with_state(
        model,
        answers,
        origin,
        needs,
        Some(resolve::Column { kind: origin, slot }),
        &[],
    )?;
    Ok(with_marker(projected, &quote!(#marker)))
}

// These views retain the tree and context so they can make later short
// borrows. Resolve an At around one of them before moving that state.
fn holds_tree(ty: &Type) -> Result<bool> {
    if resolve::list_type(ty) {
        for item in items(ty)? {
            if holds_tree(&item)? {
                return Ok(true);
            }
        }
        return Ok(false);
    }
    let Ok((word, args)) = type_word(ty) else {
        return Ok(false);
    };
    match (word.as_str(), args.as_slice()) {
        ("EachChild" | "SequentialNeeds" | "Fire", _) => Ok(true),
        ("At", [_, inner]) => holds_tree(inner),
        _ => Ok(false),
    }
}

fn relocate_holding(
    model: &Model<'_>,
    answers: &Answers,
    needs: &Needs,
    component_state: bool,
    firing: &[String],
) -> Result<Option<Projection>> {
    for need in &needs.items {
        let Ok((word, args)) = type_word(&need.resolved) else {
            continue;
        };
        let ("At", [target, inner]) = (word.as_str(), args.as_slice()) else {
            continue;
        };
        if !holds_tree(inner)? {
            continue;
        }
        let result = (|| {
            if component_state || needs.items.len() != 1 {
                return Err(Error::new_spanned(
                    &need.resolved,
                    "an At that holds the tree between short borrows must be the only input",
                ));
            }
            let (target, selector) = locator(model, target)?;
            let name = selector_name(model, selector);
            let label = emit::locator_label(selector);
            let kind = &model.nodes[target].view.kind;
            let inputs = Needs::parse(inner, Type::clone)?;
            let Projection { position, body } =
                project_with_state(model, answers, target, &inputs, None, firing)?;
            let position = quote!(::nitori_driver::need::TreePosition<::nitori_driver::need::Single, #position>);
            let position = if needs.list {
                quote!(::nitori_driver::nitori_hetero::List![#position])
            } else {
                position
            };
            let body = quote! {
                ::nitori_driver::structure::resolve_node(&root, at.route())?;
                let selected = #name(&root, at.route());
                let at = &selected;
                let view = (move || { let context = context; #body })();
                let view = ::nitori_driver::driver::expect_live_plan::<#kind, __NitoriPlan, _>(view, #label);
                Some(::nitori_driver::need::LoanValues::into_view(
                    ::nitori_driver::nitori_hetero::list![view]
                ))
            };
            Ok(Projection { position, body })
        })().map_err(|error| diagnostic(&need.declared, error))?;
        return Ok(Some(result));
    }
    Ok(None)
}

fn project_with_state(
    model: &Model<'_>,
    answers: &Answers,
    origin: usize,
    needs: &Needs,
    state: Option<resolve::Column>,
    firing: &[String],
) -> Result<Projection> {
    if let Some(projected) = relocate_holding(model, answers, needs, state.is_some(), firing)? {
        return Ok(projected);
    }
    if let Some(projected) =
        branches::project(model, answers, origin, needs, state.is_some(), firing)?
    {
        return Ok(projected);
    }
    if let Some(projected) =
        sequence::project(model, answers, origin, needs, state.is_some(), firing)?
    {
        return Ok(projected);
    }
    let resolved = resolve::Plan::new(model, answers, origin, needs, state)?;
    if state.is_none() && !model.legacy && !uses_tree(model, origin, needs) {
        return flat_projection(model, origin, needs);
    }
    let position = emit::top_position(model, &resolved.needs, needs.list);
    let body = emit::projection(model, origin, &resolved, state);
    let body = if let Some((keyed, direct)) = fixed::projection(model, origin, &resolved, state) {
        quote!(if !(#keyed) { #direct } else { #body })
    } else {
        body
    };
    let checks = emit::check_keyed_members(model, &resolved.needs);
    let body = quote! { #checks #body };
    Ok(Projection { position, body })
}

// This helper is used after the needs have been checked for overlap.
fn flat_projection(model: &Model<'_>, origin: usize, needs: &Needs) -> Result<Projection> {
    let q = &model.composition.name;
    let view = &model.nodes[origin].view.name;
    let kind = &model.nodes[origin].view.kind;
    let fields = needs.fields(model, origin)?;
    let bindings = (0..fields.len()).map(|index| format_ident!("need_{index}"));
    Ok(Projection {
        position: quote!(::nitori_driver::need::EmptyPos),
        body: quote! {
            ::nitori_driver::driver::compile_loans!(
                NeedsLoan [@project #view<'a>] { lend NeedsFields { #(#fields),* } }
            );
            let view = <#q as ::nitori_driver::driver::OperationView<#kind>>::view(root, at, context)?;
            let _fields = NeedsFields::__project_view(view);
            Some(::nitori_driver::need::LoanValues::into_view(
                ::nitori_driver::nitori_hetero::list![#(_fields.#bindings),*]
            ))
        },
    })
}

pub(super) fn binding(
    model: &Model<'_>,
    answers: &Answers,
    origin: usize,
    needs: &Needs,
    base: &TokenStream,
    marker: &TokenStream,
) -> Result<TokenStream> {
    let Projection { position, body } = project(model, answers, origin, needs, marker)?;
    let local_locators = if model.legacy {
        locator_helpers(model)
    } else {
        Vec::new()
    };
    let q = &model.composition.name;
    let kind = &model.nodes[origin].view.kind;
    Ok(quote! {
        impl ::nitori_driver::driver::PlanDepth<#q, #kind> for #marker {
            const DEPTH: usize = 0;
        }
        impl ::nitori_driver::call::BindLoan<#q, #kind, #base> for #marker {
            type Position = #position;
            fn bind<R>(
                root: ::nitori_driver::call::RootMut<'_, #q>,
                at: &::nitori_driver::structure::KeyAddress<::nitori_driver::call::RootOf<#q>, #kind>,
                context: &mut ::nitori_driver::call::ContextOf<#q>,
                f: impl for<'a> FnOnce(::nitori_driver::need::View<'a, #base, Self::Position>) -> R,
            ) -> Option<R> {
                #(#local_locators)*
                let projected = { #body }?;
                Some(f(projected))
            }
        }
    })
}
