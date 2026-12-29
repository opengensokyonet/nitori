//! Match each need to a field on the visible chain.

use crate::composition::driver_crate::DriverCrate;

use std::collections::HashMap;

use proc_macro2::TokenStream;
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
    List {
        index: usize,
        len: usize,
    },
    Arg {
        word: &'static str,
        index: usize,
        len: usize,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ComponentNeedKind {
    Mut,
    Ref,
    WakerOf,
}

impl ComponentNeedKind {
    pub fn from_word(word: &str) -> Option<Self> {
        match word {
            "Mut" => Some(Self::Mut),
            "Ref" => Some(Self::Ref),
            "WakerOf" => Some(Self::WakerOf),
            _ => None,
        }
    }

    pub fn parse<'a>(word: &str, args: &[&'a Type]) -> Option<(Self, &'a Type)> {
        let kind = Self::from_word(word)?;
        let [component] = args else {
            return None;
        };
        Some((kind, *component))
    }

    pub const fn word(self) -> &'static str {
        match self {
            Self::Mut => "Mut",
            Self::Ref => "Ref",
            Self::WakerOf => "WakerOf",
        }
    }

    pub const fn arg_trait(self) -> &'static str {
        match self {
            Self::Mut => "MutArg",
            Self::Ref => "RefArg",
            Self::WakerOf => "WakerOfArg",
        }
    }

    pub const fn is_waker(self) -> bool {
        matches!(self, Self::WakerOf)
    }

    pub const fn is_exclusive(self) -> bool {
        matches!(self, Self::Mut)
    }
}

pub(super) fn parse_component_need(ty: &Type) -> Option<(ComponentNeedKind, &Type)> {
    let (word, args) = type_word(ty).ok()?;
    ComponentNeedKind::parse(&word, &args)
}

fn need_arg_trait(word: &str, index: usize, len: usize) -> &'static str {
    if let (Some(kind), 0, 1) = (ComponentNeedKind::from_word(word), index, len) {
        return kind.arg_trait();
    }
    match (word, index, len) {
        ("FromPart", 1, 2) => "FromPartInner",
        ("Under", 0, 2) => "UnderAnchor",
        ("Under", 1, 2) => "UnderInner",
        ("At", 1, 2) => "AtInner",
        ("EachChild", 0, 3) => "EachChildAnchor",
        ("EachChild", 2, 3) => "EachChildInner",
        ("SequentialNeeds", 0, 1) => "SequentialBranches",
        ("BranchLeaf", 0, 1) => "BranchLeafNeed",
        ("Branch2", 0, 2) | ("Branch3", 0, 3) | ("Branch4", 0, 4) => "BranchChild0",
        ("Branch2", 1, 2) | ("Branch3", 1, 3) | ("Branch4", 1, 4) => "BranchChild1",
        ("Branch3", 2, 3) | ("Branch4", 2, 4) => "BranchChild2",
        ("Branch4", 3, 4) => "BranchChild3",
        _ => unreachable!("precompiled need arg helper missing for `{word}[{index}/{len}]`"),
    }
}

impl NeedType {
    pub fn root(base: TokenStream) -> Self {
        Self {
            base,
            path: Vec::new(),
        }
    }

    pub fn list(&self, index: usize, len: usize) -> Self {
        let mut ty = self.clone();
        ty.path.push(NeedStep::List { index, len });
        ty
    }

    pub fn arg(&self, word: &'static str, index: usize, len: usize) -> Self {
        let mut ty = self.clone();
        ty.path.push(NeedStep::Arg { word, index, len });
        ty
    }

    /// Take arguments from the declared needs using precompiled projection traits.
    pub fn project(&self) -> TokenStream {
        let mut ty = self.base.clone();
        for step in &self.path {
            match *step {
                NeedStep::List { index, len } => {
                    debug_assert!(index < len);
                    let head_len = if len.is_multiple_of(7) { 7 } else { len % 7 };
                    let item_index = if index < head_len {
                        index
                    } else {
                        ty = quote!(<#ty as #DriverCrate::need::__arg::ListSegTail>::Output);
                        let rem = index - head_len;
                        for _ in 0..(rem / 7) {
                            ty = quote!(<#ty as #DriverCrate::need::__arg::ListSegTail>::Output);
                        }
                        rem % 7
                    };
                    let item_trait = format_ident!("ListItem{item_index}");
                    ty = quote!(<#ty as #DriverCrate::need::__arg::#item_trait>::Output);
                }
                NeedStep::Arg { word, index, len } => {
                    let helper = format_ident!("{}", need_arg_trait(word, index, len));
                    ty = quote!(<#ty as #DriverCrate::need::__arg::#helper>::Output);
                }
            }
        }
        ty
    }

    pub fn check(&self, model: &Model<'_>, required: &Type, registered: &Type) -> TokenStream {
        let expected = self.project();
        let span = diagnostic_span(required);
        model.composition.wrap_check(
            span,
            quote_spanned! {span=>
                #[allow(clippy::type_complexity)]
                let _: ::core::marker::PhantomData<fn(#expected) -> #expected> =
                    ::core::marker::PhantomData::<fn(#registered) -> #registered>;
            },
        )
    }

    // The lent field does not carry the identity of its part.
    pub fn check_part(&self, model: &Model<'_>, owner: &Type, index: usize) -> TokenStream {
        let part = &model.composition.parts[index];
        let inner = self.arg("FromPart", 1, 2).project();
        let registered = syn::parse_quote!(#DriverCrate::need::FromPart<#part, #inner>);
        self.check(model, owner, &registered)
    }

    pub fn empty_contribution(
        &self,
        need: &Type,
        family: &Type,
        part: &Type,
        families: &[String],
    ) -> TokenStream {
        let expected = self.project();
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
    /// The whole need as a concrete type through the part's export, when the
    /// export allows it.
    spelled: Option<TokenStream>,
}

pub(super) struct Need {
    pub declared: Type,
    pub resolved: Type,
}

impl Needs {
    pub fn parse(ty: &Type, mut resolve: impl FnMut(&Type) -> Type) -> Result<Self> {
        Ok(Self {
            ty: NeedType::root(quote!(#ty)),
            spelled: None,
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

    pub fn with_spelled(mut self, spelled: Option<TokenStream>) -> Self {
        self.spelled = spelled;
        self
    }

    /// The type to write in a signature in place of `projection`: the needs
    /// spelled through the part's export, or else the projection from the part.
    pub fn signature_type(&self, projection: &TokenStream) -> TokenStream {
        self.spelled.clone().unwrap_or_else(|| projection.clone())
    }

    pub fn ty(&self) -> &NeedType {
        &self.ty
    }

    pub fn is_empty_list(&self) -> bool {
        self.list && self.items.is_empty()
    }

    pub fn item_type(&self, index: usize) -> NeedType {
        if self.list {
            self.ty.list(index, self.items.len())
        } else {
            self.ty.clone()
        }
    }

    pub fn fields(&self, model: &Model<'_>, node: usize) -> Result<Fields> {
        let mut fields = Vec::new();
        let mut checks = Vec::new();
        let mut borrowed = HashMap::new();
        for (index, need) in self.items.iter().enumerate() {
            let field = field(model, node, node, &need.resolved, &self.item_type(index))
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

    pub fn check_new_key(model: &Model<'_>, node: usize, ty: &Type) -> Result<()> {
        if model.nodes[node]
            .view
            .child
            .as_ref()
            .is_some_and(|child| child.key.is_some())
        {
            Ok(())
        } else {
            Err(Error::new_spanned(ty, "the new node has no declared key"))
        }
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
                    Self::check_new_key(model, node, ty)?;
                    return Ok(None);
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

pub(super) fn check_from_part(inner: &Type) -> Result<(ComponentNeedKind, &Type)> {
    parse_component_need(inner).ok_or_else(|| {
        Error::new_spanned(
            inner,
            "FromPart qualifies one component need; put it directly on each Mut, Ref, or WakerOf",
        )
    })
}

/// The names of the driver's own points, in the order of `Node::lifecycle`.
pub(super) const LIFECYCLE_POINTS: [&str; 2] = ["NodeStarted", "NodeEnding"];

/// The driver's own point that `point` names: its place in
/// [`LIFECYCLE_POINTS`] and its node kind. Such a point has one type argument;
/// any other is a part's, whatever its name and arguments.
pub(super) fn lifecycle_point(point: &Type) -> Result<Option<(usize, &Type)>> {
    let path = type_path(point)
        .map_err(|_| Error::new_spanned(point, "write the component or context need directly"))?;
    let last = path.segments.last().expect("a type path has a name");
    let Some(edge) = LIFECYCLE_POINTS.iter().position(|name| last.ident == name) else {
        return Ok(None);
    };
    let PathArguments::AngleBracketed(args) = &last.arguments else {
        return Ok(None);
    };
    let mut args = args.args.iter();
    Ok(match (args.next(), args.next()) {
        (Some(GenericArgument::Type(kind)), None) => Some((edge, kind)),
        _ => None,
    })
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
    expected: &NeedType,
) -> Result<Field> {
    let (word, args) = type_word(need)?;
    let (owner, component_need) = match (word.as_str(), args.as_slice()) {
        ("FromPart", [part, inner]) => (Some(*part), Some(check_from_part(inner)?)),
        _ => (None, ComponentNeedKind::parse(&word, &args)),
    };
    if let Some((kind, ty)) = component_need {
        let matched = component(model, at, ty, owner)?;
        let inner = if owner.is_some() {
            expected.arg("FromPart", 1, 2)
        } else {
            expected.clone()
        };
        let arg = inner.arg(kind.word(), 0, 1);
        let check = if kind.is_waker() {
            Some(arg.check(model, ty, matched.component.ty))
        } else {
            matched.check(model, &arg, ty)
        };
        let check = if let Some(part) = owner {
            let owner = expected.check_part(model, part, matched.component.owner);
            Some(quote!(#owner #check))
        } else {
            check
        };
        let borrow = (!kind.is_waker()).then(|| FieldBorrow {
            exclusive: kind.is_exclusive(),
            fallback: matched.fallback_note(ty),
        });
        let ComponentMatch {
            node, component, ..
        } = matched;
        let prefix = prefix(model, start, node);
        let name = &component.field;
        let component_type = component.ty;
        let (mode, path, ty) = match kind {
            ComponentNeedKind::Mut => (quote!(mut), quote!(#prefix #name), quote!(#component_type)),
            ComponentNeedKind::Ref => (quote!(ref), quote!(#prefix #name), quote!(#component_type)),
            ComponentNeedKind::WakerOf => (
                quote!(copy),
                quote!(#prefix wakers.#name),
                quote!(#DriverCrate::need::ComponentWaker),
            ),
        };
        return Ok(Field {
            mode,
            path,
            ty,
            check,
            borrow,
        });
    }
    let check = None;
    let borrow = None;
    let (mode, path, ty) = match (word.as_str(), args.as_slice()) {
        ("OwnKey", [ty])
            if model.nodes[at]
                .view
                .child
                .as_ref()
                .is_some_and(|child| child.key.is_some()) =>
        {
            let prefix = prefix(model, start, at);
            (quote!(clone), quote!(#prefix key), quote!(#ty))
        }
        ("Wakes", [priority]) => (
            quote!(copy),
            quote!(wakes),
            quote!(#DriverCrate::need::WakeBox<'a, #priority>),
        ),
        ("Clock", [clock]) => (
            quote!(ref),
            quote!(clock),
            quote!(#DriverCrate::need::LentClock<#clock>),
        ),
        ("Requests", [target]) => {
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

#[cfg(test)]
mod tests {
    use quote::quote;

    use super::NeedType;

    #[test]
    fn list_projections_use_segmented_helpers() {
        let base = NeedType::root(quote!(N));
        assert_eq!(
            base.list(0, 1).project().to_string(),
            "< N as :: nitori_driver :: need :: __arg :: ListItem0 > :: Output"
        );
        assert_eq!(
            base.list(6, 7).project().to_string(),
            "< N as :: nitori_driver :: need :: __arg :: ListItem6 > :: Output"
        );
        assert_eq!(
            base.list(0, 8).project().to_string(),
            "< N as :: nitori_driver :: need :: __arg :: ListItem0 > :: Output"
        );
        assert_eq!(
            base.list(1, 8).project().to_string(),
            "< < N as :: nitori_driver :: need :: __arg :: ListSegTail > :: Output as :: nitori_driver :: need :: __arg :: ListItem0 > :: Output"
        );
        assert_eq!(
            base.list(7, 8).project().to_string(),
            "< < N as :: nitori_driver :: need :: __arg :: ListSegTail > :: Output as :: nitori_driver :: need :: __arg :: ListItem6 > :: Output"
        );
        assert_eq!(
            base.list(8, 15).project().to_string(),
            "< < < N as :: nitori_driver :: need :: __arg :: ListSegTail > :: Output as :: nitori_driver :: need :: __arg :: ListSegTail > :: Output as :: nitori_driver :: need :: __arg :: ListItem0 > :: Output"
        );
    }

    #[test]
    fn balanced_branch_and_constructor_projections_use_precompiled_helpers() {
        let projected = NeedType::root(quote!(N))
            .arg("SequentialNeeds", 0, 1)
            .arg("Branch4", 2, 4)
            .arg("Branch3", 1, 3)
            .arg("Branch2", 0, 2)
            .arg("BranchLeaf", 0, 1)
            .arg("FromPart", 1, 2)
            .arg("Mut", 0, 1)
            .project()
            .to_string();
        assert_eq!(
            projected,
            "< < < < < < < N as :: nitori_driver :: need :: __arg :: SequentialBranches > :: Output as :: nitori_driver :: need :: __arg :: BranchChild2 > :: Output as :: nitori_driver :: need :: __arg :: BranchChild1 > :: Output as :: nitori_driver :: need :: __arg :: BranchChild0 > :: Output as :: nitori_driver :: need :: __arg :: BranchLeafNeed > :: Output as :: nitori_driver :: need :: __arg :: FromPartInner > :: Output as :: nitori_driver :: need :: __arg :: MutArg > :: Output"
        );
    }
}
