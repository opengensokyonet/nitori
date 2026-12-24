//! Resolve a tree projection and generate the borrows of its selected rows.

mod branches;
pub(super) mod build;
pub(super) use branches::FireRunners;
mod contribution;
mod emit;
pub(super) use emit::{children, edge_storage, member_route};
mod fixed;
mod path;
pub(super) use path::PathLoans;
mod position;
pub(super) use position::Positions;
mod resolve;
mod route;
pub(super) use route::route_type;
mod sequence;
mod wrapped;

use crate::composition::driver_crate::DriverCrate;

use std::collections::HashSet;

use proc_macro2::TokenStream;
use quote::{ToTokens, format_ident, quote};
use syn::{
    Error, Expr, Result, Token, Type,
    parse::{Parse, ParseStream},
};

use super::{
    Answers, Model, NeedsFor,
    declarations::{kw, spelling},
    group,
    needs::{Needs, diagnostic, type_word},
};

pub(super) struct Locator {
    component: Type,
    kind: Type,
    select: Expr,
}

impl Locator {
    pub(super) fn external_registration(&self, model: &Model<'_>) -> (&Type, &Type, syn::Ident) {
        (&self.component, &self.kind, selector_name(model, self))
    }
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
    let q = &model.composition.target;
    let decl_trail = model.composition.impl_decl_trail();
    let where_clause = model.composition.where_clause();
    let root = &model.composition.root;
    model.composition.locators.iter().map(|locator| {
        let name = selector_name(model, locator);
        let kind = &locator.kind;
        let select = &locator.select;
        quote! {
            #[allow(non_snake_case)]
            fn #name<#decl_trail>(
                root: &#DriverCrate::call::RootMut<'_, #q>,
                from: &#DriverCrate::structure::KeyRoute<#root>,
            ) -> #DriverCrate::structure::KeyAddress<#root, #kind> #where_clause {
                let select: fn(&#DriverCrate::call::RootMut<'_, #q>, &#DriverCrate::structure::KeyRoute<#root>)
                    -> #DriverCrate::structure::KeyAddress<#root, #kind> = #select;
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

/// Plain lifecycle loans expose a union and named branches. Only use
/// scoped lifecycle runners for needs that already require them.
pub(super) fn requires_projection(model: &Model<'_>, origin: usize, needs: &Needs) -> bool {
    uses_tree(model, origin, needs)
        || needs
            .items
            .iter()
            .any(|need| type_word(&need.resolved).is_ok_and(|(word, _)| word == "Defer"))
}

/// Keep the operation-view binding for cloned keys and for fields that
/// need a type-name fallback. Its diagnostics refer to the declared field.
/// Other flat calls use the same paths as short loans.
pub(super) fn uses_projection(model: &Model<'_>, origin: usize, needs: &Needs) -> bool {
    requires_projection(model, origin, needs)
        || (!needs.items.is_empty()
            && !needs
                .items
                .iter()
                .any(|need| type_word(&need.resolved).is_ok_and(|(word, _)| word == "OwnKey"))
            && needs
                .fields(model, origin)
                .is_ok_and(|fields| fields.checks.is_empty()))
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
    let projected = project_in(
        ProjectionScope::Enclosing,
        model,
        answers,
        origin,
        needs,
        &[],
        &[],
        marker,
    )?;
    Ok(with_marker(projected, marker))
}

fn with_marker(Projection { position, body }: Projection, marker: &TokenStream) -> Projection {
    Projection {
        position,
        body: quote! {
            let _ = ::core::marker::PhantomData::<#marker>;
            #body
        },
    }
}

fn sole_branch_message(name: &str) -> String {
    format!("{name} holds the tree between short borrows and must occupy a branch on its own")
}

fn require_sole_branch(needs: &Needs, ty: &Type) -> Result<()> {
    if needs.items.len() != 1 {
        let name = type_word(ty).map_or_else(|_| spelling(ty), |(word, _)| word);
        return Err(diagnostic(ty, sole_branch_message(&name)));
    }
    Ok(())
}

/// The same declaration can implement both roles, or contribute to different families.
#[derive(Clone, PartialEq, Eq)]
struct ExpansionKey {
    source: String,
    family: Option<String>,
}

fn check_expansion(
    source: &Type,
    binding: &NeedsFor<'_>,
    expanding: &[ExpansionKey],
) -> Result<ExpansionKey> {
    let key = ExpansionKey {
        source: spelling(source),
        family: match binding {
            NeedsFor::Contribute { family, .. } => Some(spelling(family)),
            _ => None,
        },
    };
    if expanding.contains(&key) {
        return Err(Error::new_spanned(
            source,
            format!("cyclic needs of `{}`", key.source),
        ));
    }
    Ok(key)
}

/// An enclosing binding returns an Option. A short loan must instead
/// produce that Option locally, so its caller can check the live anchor.
#[derive(Clone, Copy)]
enum ProjectionScope {
    Enclosing,
    ShortLoan,
}

impl ProjectionScope {
    // Child scopes and fixed paths can use both `?` and `return None`. Keep those
    // exits local when the caller expects a live loan rather than an Option.
    fn fallible(self, mut projection: Projection) -> Projection {
        if let Self::ShortLoan = self {
            let body = projection.body;
            projection.body = quote!({
                let project = move || { let context = context; #body };
                project()
            });
        }
        projection
    }
}

#[allow(clippy::too_many_arguments)]
fn project_in(
    scope: ProjectionScope,
    model: &Model<'_>,
    answers: &Answers,
    origin: usize,
    needs: &Needs,
    firing: &[String],
    expanding: &[ExpansionKey],
    marker: &TokenStream,
) -> Result<Projection> {
    if let Some(projected) = wrapped::project(
        scope, model, answers, origin, needs, firing, expanding, marker,
    )? {
        return Ok(projected);
    }
    if let Some(projected) = branches::project(
        scope, model, answers, origin, needs, firing, expanding, marker,
    )? {
        return Ok(projected);
    }
    if let Some(projected) =
        sequence::project(model, answers, origin, needs, firing, expanding, marker)?
    {
        return Ok(scope.fallible(projected));
    }
    let resolved = resolve::Plan::new(model, answers, origin, needs, firing)?;
    let tree = uses_tree(model, origin, needs);
    if let Some(direct) = path::projection(model, answers, origin, &resolved, scope) {
        let checks = &resolved.checks;
        let position = if tree {
            emit::top_position(model, &resolved.needs, needs.list)
        } else {
            quote!(#DriverCrate::need::EmptyPos)
        };
        return Ok(Projection {
            position,
            body: match scope {
                ProjectionScope::Enclosing => quote!(#(#checks)* #direct),
                ProjectionScope::ShortLoan => {
                    quote!({ let context = context; #(#checks)* #direct })
                }
            },
        });
    }
    if !tree {
        // Flat needs lend only the selected fields along this node's path.
        // The complete OperationView is still available to explicit operations.
        let direct = fixed::projection(model, origin, &resolved);
        let checks = &resolved.checks;
        return Ok(scope.fallible(Projection {
            position: quote!(#DriverCrate::need::EmptyPos),
            body: quote!(#(#checks)* #direct),
        }));
    }
    let position = emit::top_position(model, &resolved.needs, needs.list);
    let body = route::projection(model, origin, &resolved, needs, marker, scope)
        .map_err(|reasons| unsupported(needs, &reasons))?;
    Ok(Projection { position, body })
}

/// The error for a tree plan that the route generator does not cover: one
/// for each reason, at the first need that holds the `At` or `Under` the
/// reason is about.
fn unsupported(needs: &Needs, reasons: &[route::Refused]) -> Error {
    fn holds(tokens: TokenStream, word: &str) -> bool {
        tokens.into_iter().any(|token| match token {
            proc_macro2::TokenTree::Ident(ident) => ident == word,
            proc_macro2::TokenTree::Group(group) => holds(group.stream(), word),
            _ => false,
        })
    }
    let mut errors = reasons.iter().map(|refused| {
        let reason = refused.reason;
        let need = refused
            .need
            .and_then(|index| needs.items.get(index))
            .or_else(|| {
                needs
                    .items
                    .iter()
                    .find(|need| holds(need.declared.to_token_stream(), reason.subject()))
            })
            .or(needs.items.first());
        match need {
            Some(need) => diagnostic(&need.declared, reason.message(refused.source.as_deref())),
            None => Error::new(
                proc_macro2::Span::call_site(),
                reason.message(refused.source.as_deref()),
            ),
        }
    });
    let mut first = errors.next().expect("a refusal has a reason");
    for error in errors {
        first.combine(error);
    }
    first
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
    let q = &model.composition.target;
    let decl_trail = model.composition.impl_decl_trail();
    let where_clause = model.composition.where_clause();
    let kind = &model.nodes[origin].view.kind;
    // Compile cost: a spelled need keeps the impl header and `bind`'s signature
    // from projecting the part's needs in every impl's own environment. The
    // projection stays when the export cannot be spelled.
    let base = &needs.signature_type(base);
    Ok(quote! {
        impl<#decl_trail> #DriverCrate::call::BindLoan<#q, #kind, #base> for #marker #where_clause {
            type Position = #position;
            fn bind<R>(
                root: #DriverCrate::call::RootMut<'_, #q>,
                at: &#DriverCrate::structure::KeyAddress<#DriverCrate::call::RootOf<#q>, #kind>,
                context: &mut #DriverCrate::call::ContextOf<#q>,
                f: impl for<'a> FnOnce(#DriverCrate::need::View<'a, #base, Self::Position>) -> R,
            ) -> Option<R> {
                let projected = { #body }?;
                Some(f(projected))
            }
        }
    })
}
