//! Match each need to a field on the visible chain.

use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::{
    Error, GenericArgument, PathArguments, Result, Token, Type, parse::Parser,
    punctuated::Punctuated, spanned::Spanned,
};

use super::{
    Component, Model,
    declarations::{spelling, type_path},
};

pub(super) struct Needs {
    pub(super) items: Vec<Need>,
    pub(super) list: bool,
}

pub(super) struct Need {
    pub declared: Type,
    pub resolved: Type,
}

impl Needs {
    pub fn parse(ty: &Type, mut resolve: impl FnMut(&Type) -> Type) -> Result<Self> {
        Ok(Self {
            list: matches!(ty, Type::Macro(mac) if mac.mac.path.segments.last().is_some_and(|name| name.ident == "List")),
            items: items(ty)?
                .into_iter()
                .map(|declared| Need {
                    resolved: resolve(&declared),
                    declared,
                })
                .collect(),
        })
    }

    pub fn fields(&self, model: &Model<'_>, node: usize) -> Result<Vec<TokenStream>> {
        self.items
            .iter()
            .enumerate()
            .map(|(index, need)| {
                let Field { mode, path, ty } = field(model, node, node, &need.resolved, None)
                    .map_err(|error| diagnostic(&need.declared, error))?;
                let span = diagnostic_span(&need.declared);
                let binding = format_ident!("need_{index}", span = span);
                Ok(quote!(#mode #path as #binding: #ty))
            })
            .collect()
    }

    pub fn build(&self, model: &Model<'_>, node: usize) -> Result<BuildNeeds> {
        let child = &model.nodes[node];
        let mut values = Vec::new();
        let mut uses_key = false;
        let mut borrows_parent = false;
        for need in &self.items {
            let select = || {
                if let Ok((word, args)) = type_word(&need.resolved)
                    && let ("OwnKey", [ty]) = (word.as_str(), args.as_slice())
                {
                    return match child
                        .view
                        .child
                        .as_ref()
                        .and_then(|child| child.key.as_ref())
                    {
                        Some(_) => Ok(None),
                        None => Err(Error::new_spanned(ty, "the new node has no declared key")),
                    };
                }
                let parent = child.parent.ok_or_else(|| {
                    Error::new_spanned(
                        &need.resolved,
                        "the root constructor has no parent components to borrow",
                    )
                })?;
                field(model, parent, parent, &need.resolved, None).map(Some)
            };
            let value = match select().map_err(|error| diagnostic(&need.declared, error))? {
                None => {
                    uses_key = true;
                    quote!(::core::clone::Clone::clone(new_key))
                }
                Some(Field { mode, path, .. }) => {
                    borrows_parent = true;
                    let source = quote!(build_view.#path);
                    match mode.to_string().as_str() {
                        "mut" => quote!(&mut *#source),
                        "ref" => quote!(&*#source),
                        "clone" => quote!(::core::clone::Clone::clone(&#source)),
                        _ => quote!(#source),
                    }
                }
            };
            values.push(value);
        }
        Ok(BuildNeeds {
            values,
            uses_key,
            borrows_parent,
        })
    }
}

pub(super) struct BuildNeeds {
    pub values: Vec<TokenStream>,
    pub uses_key: bool,
    pub borrows_parent: bool,
}

pub(super) fn items(ty: &Type) -> Result<Vec<Type>> {
    if let Type::Macro(mac) = ty
        && mac
            .mac
            .path
            .segments
            .last()
            .is_some_and(|part| part.ident == "List")
    {
        let items =
            Punctuated::<Type, Token![,]>::parse_terminated.parse2(mac.mac.tokens.clone())?;
        return Ok(items.into_iter().collect());
    }
    Ok(vec![ty.clone()])
}

pub(super) fn diagnostic_span(need: &Type) -> proc_macro2::Span {
    let span = need.span().unwrap();
    // Preserve external macro locations while using the caller's context.
    span.resolved_at(span.source()).into()
}

pub(super) fn diagnostic(need: &Type, error: impl std::fmt::Display) -> Error {
    Error::new(diagnostic_span(need), error)
}

pub(super) fn type_word(ty: &Type) -> Result<(String, Vec<&Type>)> {
    let explicit = || Error::new_spanned(ty, "write the component or context need directly");
    let path = type_path(ty).map_err(|_| explicit())?;
    let last = path.segments.last().expect("a type path has a name");
    let args = match &last.arguments {
        PathArguments::None => Vec::new(),
        PathArguments::AngleBracketed(args) => args
            .args
            .iter()
            .map(|arg| match arg {
                GenericArgument::Type(arg) => Ok(arg),
                _ => Err(explicit()),
            })
            .collect::<Result<_>>()?,
        PathArguments::Parenthesized(_) => return Err(explicit()),
    };
    Ok((last.ident.to_string(), args))
}

pub(super) fn lifecycle_point(point: &Type) -> Result<Option<(usize, String)>> {
    let (word, args) = type_word(point)?;
    match (word.as_str(), args.as_slice()) {
        ("NodeStarted", [kind]) => Ok(Some((0, spelling(kind)))),
        ("NodeEnding", [kind]) => Ok(Some((1, spelling(kind)))),
        _ => Ok(None), // Other reaction points have their own declared operations.
    }
}

pub(super) fn part_spelling(model: &Model<'_>, part: &Type) -> Result<String> {
    let requested = spelling(part);
    let registered = model
        .composition
        .parts
        .iter()
        .map(spelling)
        .collect::<Vec<_>>();
    if registered.contains(&requested) {
        Ok(requested)
    } else {
        Err(Error::new_spanned(
            part,
            format!(
                "FromPart names an unregistered part `{requested}`; registered part spellings: `{}`",
                registered.join("`, `"),
            ),
        ))
    }
}

pub(super) fn component<'a>(
    model: &'a Model<'_>,
    at: usize,
    ty: &Type,
    owner: Option<&Type>,
) -> Result<(usize, &'a Component<'a>)> {
    let key = spelling(ty);
    let requested_owner = owner.map(|part| part_spelling(model, part)).transpose()?;
    let visible = model
        .chain(at)
        .flat_map(|node| {
            model.nodes[node]
                .components
                .iter()
                .map(move |component| (node, component))
        })
        .filter(|(_, component)| {
            requested_owner
                .as_ref()
                .is_none_or(|owner| spelling(&model.composition.parts[component.owner]) == *owner)
        })
        .collect::<Vec<_>>();
    let candidates = visible
        .iter()
        .copied()
        .filter(|(_, component)| spelling(component.ty) == key)
        .collect::<Vec<_>>();
    match candidates.as_slice() {
        [candidate] => Ok(*candidate),
        [] => {
            let mut registered = visible
                .iter()
                .map(|(_, component)| spelling(component.ty))
                .collect::<Vec<_>>();
            registered.sort();
            registered.dedup();
            let origin =
                requested_owner.map_or_else(String::new, |owner| format!(" from part `{owner}`"));
            let available = if registered.is_empty() {
                String::from("no components are registered on the visible chain")
            } else {
                format!(
                    "visible registered spellings: `{}`",
                    registered.join("`, `")
                )
            };
            Err(Error::new_spanned(
                ty,
                format!("no visible component matches `{key}`{origin}; {available}"),
            ))
        }
        _ => {
            let origins = candidates
                .iter()
                .map(|(node, component)| {
                    let part = spelling(&model.composition.parts[component.owner]);
                    let kind = spelling(&model.nodes[*node].view.kind);
                    format!("`{part}` on `{kind}`")
                })
                .collect::<Vec<_>>();
            let mut owners = std::collections::HashSet::new();
            let by_part = candidates
                .iter()
                .all(|(_, component)| owners.insert(component.owner));
            let hint = if by_part {
                "; qualify the need with FromPart<Part, …>"
            } else {
                "; identifying the part cannot distinguish registrations of that part on different nodes"
            };
            Err(Error::new_spanned(
                ty,
                format!(
                    "ambiguous component `{key}` registered by {}{hint}",
                    origins.join(", ")
                ),
            ))
        }
    }
}

pub(super) fn prefix(model: &Model<'_>, start: usize, target: usize) -> TokenStream {
    let ancestors = model
        .chain(start)
        .take_while(|&node| node != target)
        .map(|_| quote!(parent.));
    quote!(#(#ancestors)*)
}

struct Field {
    mode: TokenStream,
    path: TokenStream,
    ty: TokenStream,
}

fn field(
    model: &Model<'_>,
    start: usize,
    at: usize,
    need: &Type,
    owner: Option<&Type>,
) -> Result<Field> {
    let (word, args) = type_word(need)?;
    let (mode, path, ty) = match (word.as_str(), args.as_slice()) {
        ("FromPart", [part, inner]) if owner.is_none() => {
            return field(model, start, at, inner, Some(part));
        }
        ("Mut" | "Ref" | "WakerOf", [ty]) => {
            let (node, component) = component(model, at, ty, owner)?;
            let prefix = prefix(model, start, node);
            let name = &component.field;
            let component_type = component.ty;
            match word.as_str() {
                "Mut" => (quote!(mut), quote!(#prefix #name), quote!(#component_type)),
                "Ref" => (quote!(ref), quote!(#prefix #name), quote!(#component_type)),
                _ => (
                    quote!(copy),
                    quote!(#prefix wakers.#name),
                    quote!(::nitori_driver::need::ComponentWaker),
                ),
            }
        }
        ("OwnKey", [ty])
            if owner.is_none()
                && model.nodes[at]
                    .view
                    .child
                    .as_ref()
                    .is_some_and(|child| child.key.is_some()) =>
        {
            let prefix = prefix(model, start, at);
            (quote!(clone), quote!(#prefix key), quote!(#ty))
        }
        ("Wakes", [priority]) if owner.is_none() => (
            quote!(copy),
            quote!(wakes),
            quote!(::nitori_driver::need::WakeBox<'a, #priority>),
        ),
        ("Clock", [clock]) if owner.is_none() => (
            quote!(ref),
            quote!(clock),
            quote!(::nitori_driver::need::LentClock<#clock>),
        ),
        ("Requests", [target]) if owner.is_none() => {
            let (word, args) = type_word(target)?;
            let node = match (word.as_str(), args.as_slice()) {
                ("NodeRequest", [root, kind]) if model.composition.is_root(root) => {
                    model.chain(at).find(|&node| {
                        spelling(&model.composition.share_kind((*kind).clone()))
                            == spelling(&model.nodes[node].view.kind)
                    })
                }
                _ => None,
            }
            .ok_or_else(|| {
                Error::new_spanned(
                    target,
                    "Requests needs NodeRequest<Root, Kind> for a node on the visible chain",
                )
            })?;
            let prefix = prefix(model, start, node);
            let root = &model.composition.root;
            let kind = &model.nodes[node].view.kind;
            (
                quote!(copy),
                quote!(#prefix requests),
                quote!(::nitori_driver::need::RequestBox<'a, ::nitori_driver::request::NodeRequest<#root, #kind>>),
            )
        }
        _ => {
            return Err(Error::new_spanned(
                need,
                format!(
                    "need `{}` is not supported here; write the component or context needs directly",
                    spelling(need)
                ),
            ));
        }
    };
    Ok(Field { mode, path, ty })
}
