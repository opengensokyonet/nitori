//! Match each need to a field on the visible chain.

use crate::composition::driver_crate::DriverCrate;

use std::collections::HashMap;

use proc_macro2::{Span, TokenStream};
use quote::{format_ident, quote, quote_spanned};
use syn::{
    Error, GenericArgument, Ident, PathArguments, Result, Token, Type, parse::Parser,
    punctuated::Punctuated, spanned::Spanned,
};

use super::{
    Component, Model,
    declarations::{display_spelling, spelling, type_path},
};

/// The type of the whole need as seen by Rust, and the path to one of its inputs.
#[derive(Clone)]
pub(super) struct NeedType {
    base: TokenStream,
    path: Vec<NeedStep>,
}

#[derive(Clone)]
enum NeedStep {
    List(usize),
    Arg {
        word: &'static str,
        index: usize,
        len: usize,
    },
}

impl NeedType {
    pub fn root(base: TokenStream) -> Self {
        Self {
            base,
            path: Vec::new(),
        }
    }

    pub fn list(&self, index: usize) -> Self {
        let mut ty = self.clone();
        ty.path.push(NeedStep::List(index));
        ty
    }

    pub fn arg(&self, word: &'static str, index: usize, len: usize) -> Self {
        let mut ty = self.clone();
        ty.path.push(NeedStep::Arg { word, index, len });
        ty
    }

    /// Take arguments from the declared needs without emitting their spelling.
    /// For wrappers the projection traits are local to the generated block.
    pub fn project(&self) -> (TokenStream, TokenStream) {
        let mut declarations = TokenStream::new();
        let mut ty = self.base.clone();
        for (depth, step) in self.path.iter().enumerate() {
            match *step {
                NeedStep::List(index) => {
                    for _ in 0..index {
                        ty = quote!(<#ty as #DriverCrate::nitori_hetero::list::NonEmpty>::Tail);
                    }
                    ty = quote!(<#ty as #DriverCrate::nitori_hetero::list::NonEmpty>::Head);
                }
                NeedStep::Arg { word, index, len } => {
                    let name =
                        format_ident!("__NitoriNeedArgument{depth}", span = Span::mixed_site());
                    let word = format_ident!("{word}");
                    let params = (0..len).map(|i| format_ident!("T{i}")).collect::<Vec<_>>();
                    let output = &params[index];
                    declarations.extend(quote! {
                        trait #name { type Output; }
                        impl<#(#params),*> #name for #DriverCrate::need::#word<#(#params),*> {
                            type Output = #output;
                        }
                    });
                    ty = quote!(<#ty as #name>::Output);
                }
            }
        }
        (declarations, ty)
    }

    fn check(&self, model: &Model<'_>, required: &Type, registered: &Type) -> TokenStream {
        let (declarations, expected) = self.project();
        let span = diagnostic_span(required);
        model.composition.wrap_check(
            span,
            quote_spanned! {span=>
                #declarations
                let _: ::core::marker::PhantomData<fn(#expected) -> #expected> =
                    ::core::marker::PhantomData::<fn(#registered) -> #registered>;
            },
        )
    }

    pub fn empty_contribution(
        &self,
        need: &Type,
        family: &Type,
        part: &Type,
        families: &[String],
    ) -> TokenStream {
        let (declarations, expected) = self.project();
        let message = format!(
            "no contribution of part `{}` to family `{}` matched by spelling, but this PartNeeds has nonempty inputs",
            display_spelling(&spelling(part)),
            display_spelling(&spelling(family)),
        )
        .replace('{', "{{")
        .replace('}', "}}");
        let note = if families.is_empty() {
            "use the same part and family spelling as in the registered contribution".to_owned()
        } else {
            format!(
                "declared families: `{}`; use the declaration's family spelling in PartNeeds",
                families.join("`, `"),
            )
        }
        .replace('{', "{{")
        .replace('}', "}}");
        let span = diagnostic_span(need);
        let driver = super::driver_crate::DriverPath::at(span);
        quote_spanned! {span=>
            {
                #declarations
                #[diagnostic::on_unimplemented(
                    message = #message,
                    label = "this family spelling did not select the registered contribution",
                    note = #note
                )]
                trait EmptyContributionNeeds {
                    type Value;
                    fn empty() -> Self::Value;
                }
                #[diagnostic::do_not_recommend]
                impl EmptyContributionNeeds for #driver::nitori_hetero::list::List0 {
                    type Value = Self;
                    fn empty() -> Self { Self }
                }
                <#expected as EmptyContributionNeeds>::empty()
            }
        }
    }
}

pub(super) struct Needs {
    pub(super) items: Vec<Need>,
    pub(super) list: bool,
    ty: NeedType,
}

pub(super) struct Need {
    pub declared: Type,
    pub resolved: Type,
}

impl Needs {
    pub fn parse(ty: &Type, mut resolve: impl FnMut(&Type) -> Type) -> Result<Self> {
        Ok(Self {
            ty: NeedType::root(quote!(#ty)),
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

    pub fn with_type(mut self, ty: NeedType) -> Self {
        self.ty = ty;
        self
    }

    pub fn ty(&self) -> &NeedType {
        &self.ty
    }

    pub fn is_empty_list(&self) -> bool {
        self.list && self.items.is_empty()
    }

    pub fn item_type(&self, index: usize) -> NeedType {
        if self.list {
            self.ty.list(index)
        } else {
            self.ty.clone()
        }
    }

    pub fn fields(&self, model: &Model<'_>, node: usize) -> Result<Fields> {
        let mut fields = Vec::new();
        let mut checks = Vec::new();
        let mut borrowed = HashMap::new();
        for (index, need) in self.items.iter().enumerate() {
            let field = field(
                model,
                node,
                node,
                &need.resolved,
                None,
                &self.item_type(index),
            )
            .map_err(|error| diagnostic(&need.declared, error))?;
            check_field_overlap(&mut borrowed, &field, &need.declared)?;
            let Field {
                mode,
                path,
                ty,
                check,
                ..
            } = field;
            checks.extend(check);
            let span = diagnostic_span(&need.declared);
            let binding = format_ident!("need_{index}", span = span);
            fields.push(quote!(#mode #path as #binding: #ty));
        }
        Ok(Fields { fields, checks })
    }

    pub fn build(&self, model: &Model<'_>, node: usize) -> Result<BuildNeeds> {
        let child = &model.nodes[node];
        let mut values = Vec::new();
        let mut checks = Vec::new();
        let mut uses_key = false;
        let mut borrows_parent = false;
        let mut borrowed = HashMap::new();
        for (index, need) in self.items.iter().enumerate() {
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
                field(
                    model,
                    parent,
                    parent,
                    &need.resolved,
                    None,
                    &self.item_type(index),
                )
                .map(Some)
            };
            let value = match select().map_err(|error| diagnostic(&need.declared, error))? {
                None => {
                    uses_key = true;
                    quote!(::core::clone::Clone::clone(new_key))
                }
                Some(field) => {
                    check_field_overlap(&mut borrowed, &field, &need.declared)?;
                    let Field {
                        mode, path, check, ..
                    } = field;
                    checks.extend(check);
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
            checks,
            uses_key,
            borrows_parent,
        })
    }
}

pub(super) struct Fields {
    pub fields: Vec<TokenStream>,
    pub checks: Vec<TokenStream>,
}

pub(super) struct BuildNeeds {
    pub values: Vec<TokenStream>,
    pub checks: Vec<TokenStream>,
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

pub(super) fn check_from_part(inner: &Type) -> Result<()> {
    if type_word(inner).is_ok_and(|(word, args)| {
        matches!(word.as_str(), "Mut" | "Ref" | "WakerOf") && args.len() == 1
    }) {
        Ok(())
    } else {
        Err(Error::new_spanned(
            inner,
            "FromPart qualifies one component need; put it directly on each Mut, Ref, or WakerOf",
        ))
    }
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
    if model.part_spellings.contains(&requested) {
        Ok(requested)
    } else {
        Err(Error::new_spanned(
            part,
            format!(
                "FromPart names an unregistered part `{requested}`; registered part spellings: `{}`",
                model.part_spellings.join("`, `"),
            ),
        ))
    }
}

pub(super) struct ComponentMatch<'a> {
    pub node: usize,
    pub component: &'a Component<'a>,
    pub by_name: bool,
}

fn type_head(ty: &Type) -> Option<&Ident> {
    let Type::Path(ty) = ty else {
        return None;
    };
    ty.path.segments.last().map(|segment| &segment.ident)
}

impl ComponentMatch<'_> {
    pub fn check(
        &self,
        model: &Model<'_>,
        expected: &NeedType,
        required: &Type,
    ) -> Option<TokenStream> {
        self.by_name
            .then(|| expected.check(model, required, self.component.ty))
    }

    pub fn fallback_note(&self, required: &Type) -> Option<String> {
        self.by_name.then(|| {
            format!(
                "`{}` matched the registration `{}` by type name",
                spelling(required),
                spelling(self.component.ty),
            )
        })
    }
}

pub(super) fn component<'a>(
    model: &'a Model<'_>,
    at: usize,
    ty: &Type,
    owner: Option<&Type>,
) -> Result<ComponentMatch<'a>> {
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
                .is_none_or(|owner| model.part_spellings[component.owner] == *owner)
        })
        .collect::<Vec<_>>();
    let candidates = visible
        .iter()
        .copied()
        .filter(|(_, component)| component.spelling == key)
        .collect::<Vec<_>>();
    match candidates.as_slice() {
        [(node, component)] => Ok(ComponentMatch {
            node: *node,
            component,
            by_name: false,
        }),
        [] => {
            let same_name = type_head(ty).map_or_else(Vec::new, |head| {
                visible
                    .iter()
                    .copied()
                    .filter(|(_, component)| component.head.as_ref() == Some(head))
                    .collect()
            });
            if let [(node, component)] = same_name.as_slice() {
                return Ok(ComponentMatch {
                    node: *node,
                    component,
                    by_name: true,
                });
            }
            let registered = if same_name.is_empty() {
                &visible
            } else {
                &same_name
            };
            let mut registered = registered
                .iter()
                .map(|(_, component)| component.spelling.clone())
                .collect::<Vec<_>>();
            registered.sort();
            registered.dedup();
            let origin =
                requested_owner.map_or_else(String::new, |owner| format!(" from part `{owner}`"));
            let available = if registered.is_empty() {
                String::from("no components are registered on the visible chain")
            } else if same_name.is_empty() {
                format!(
                    "visible registered spellings: `{}`",
                    registered.join("`, `")
                )
            } else {
                format!(
                    "multiple components have the same type name; use one of the registered spellings: `{}`",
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
                    let part = &model.part_spellings[component.owner];
                    let kind = &model.node_kind_spellings[*node];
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
    check: Option<TokenStream>,
    borrow: Option<FieldBorrow>,
}

#[derive(Clone)]
struct FieldBorrow {
    exclusive: bool,
    fallback: Option<String>,
}

fn check_field_overlap(
    borrowed: &mut HashMap<String, FieldBorrow>,
    field: &Field,
    need: &Type,
) -> Result<()> {
    let Some(next) = &field.borrow else {
        return Ok(());
    };
    let path = field.path.to_string();
    let Some(prior) = borrowed.get_mut(&path) else {
        borrowed.insert(path, next.clone());
        return Ok(());
    };
    // Leave the existing exact-match diagnostics to the typed loan generator.
    if (prior.exclusive || next.exclusive)
        && let Some(note) = next.fallback.as_ref().or(prior.fallback.as_ref())
    {
        return Err(diagnostic(
            need,
            format!("overlapping borrow of `{}`; {note}", field.ty),
        ));
    }
    prior.exclusive |= next.exclusive;
    if let Some(fallback) = &next.fallback {
        prior.fallback = Some(fallback.clone());
    }
    Ok(())
}

fn field(
    model: &Model<'_>,
    start: usize,
    at: usize,
    need: &Type,
    owner: Option<&Type>,
    expected: &NeedType,
) -> Result<Field> {
    let (word, args) = type_word(need)?;
    let mut check = None;
    let mut borrow = None;
    let (mode, path, ty) = match (word.as_str(), args.as_slice()) {
        ("FromPart", [part, inner]) if owner.is_none() => {
            check_from_part(inner)?;
            return field(
                model,
                start,
                at,
                inner,
                Some(part),
                &expected.arg("FromPart", 1, 2),
            );
        }
        ("Mut" | "Ref" | "WakerOf", [ty]) => {
            let matched = component(model, at, ty, owner)?;
            let kind = match word.as_str() {
                "Mut" => "Mut",
                "Ref" => "Ref",
                _ => "WakerOf",
            };
            check = matched.check(model, &expected.arg(kind, 0, 1), ty);
            if kind != "WakerOf" {
                borrow = Some(FieldBorrow {
                    exclusive: kind == "Mut",
                    fallback: matched.fallback_note(ty),
                });
            }
            let ComponentMatch {
                node, component, ..
            } = matched;
            let prefix = prefix(model, start, node);
            let name = &component.field;
            let component_type = component.ty;
            match word.as_str() {
                "Mut" => (quote!(mut), quote!(#prefix #name), quote!(#component_type)),
                "Ref" => (quote!(ref), quote!(#prefix #name), quote!(#component_type)),
                _ => (
                    quote!(copy),
                    quote!(#prefix wakers.#name),
                    quote!(#DriverCrate::need::ComponentWaker),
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
            quote!(#DriverCrate::need::WakeBox<'a, #priority>),
        ),
        ("Clock", [clock]) if owner.is_none() => (
            quote!(ref),
            quote!(clock),
            quote!(#DriverCrate::need::LentClock<#clock>),
        ),
        ("Requests", [target]) if owner.is_none() => {
            let (word, args) = type_word(target)?;
            let node = match (word.as_str(), args.as_slice()) {
                ("NodeRequest", [root, kind]) if model.composition.is_root(root) => {
                    let requested = spelling(&model.composition.share_kind((*kind).clone()));
                    model
                        .chain(at)
                        .find(|&node| requested == model.node_kind_spellings[node])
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
                quote!(#DriverCrate::need::RequestBox<'a, #DriverCrate::request::NodeRequest<#root, #kind>>),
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
    Ok(Field {
        mode,
        path,
        ty,
        check,
        borrow,
    })
}
