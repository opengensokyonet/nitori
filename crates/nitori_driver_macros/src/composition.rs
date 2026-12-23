//! Collect part shares and match needs before emitting the static loan plans.

mod advanced;
mod callback_batch;
mod collect;
mod declarations;
mod driver_crate;
mod external;
mod generate;
mod needs;
mod order;
mod reaction;
mod reexport;
mod scoped;
mod substitution;

use std::{
    cell::RefCell,
    collections::{BTreeMap, HashMap, HashSet},
};

use callback_batch::CallbackBatch;
use collect::{group, parse_answers};
use declarations::{
    Constructor, Shares, at, bracket_list, callback_path, display_spelling, kw,
    registration_spelling, spelling, spells_crate,
};
use driver_crate::DriverCrate;
use generate::list_value;
use proc_macro2::{Span, TokenStream};
use quote::{format_ident, quote, quote_spanned};
use reaction::ReactsTo;
use syn::{
    Error, GenericParam, Generics, Ident, Path, PathArguments, Result, Token, Type, TypePath,
    Visibility, WhereClause, braced, bracketed,
    parse::{Parse, ParseStream},
    punctuated::Punctuated,
};

pub(crate) use collect::{collect_needs, collect_parts, collect_parts_with_driver, finish};
pub(crate) use declarations::{export_needs, part};
pub(crate) use reexport::reexport_declarations;
use substitution::{Substitution, matches_pattern, parameters};

struct Composition {
    generics: Generics,
    name: Ident,
    target: Type,
    root: Type,
    clock: Type,
    priority: Type,
    contributions: Option<Type>,
    parts: Vec<Type>,
    views_span: Span,
    views: Vec<View>,
    handlers: Vec<Handler>,
    scoped: Vec<scoped::Plan>,
    locators: Vec<advanced::Locator>,
    budget: Option<Type>,
    service: Option<Type>,
    /// Compare the reactions of each point with the parts, not only the whole
    /// list of registrations. The driver's own tests write `check_points;` last,
    /// so that a mistake in `Model::reactions` fails to compile there. Other
    /// compositions do not pay for repeating what those tests establish.
    check_points: bool,
}
impl Parse for Composition {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        input.parse::<Token![impl]>()?;
        let mut generics: Generics = input.parse()?;
        input.parse::<Token![for]>()?;
        let mut target: Type = input.parse()?;
        while let Type::Group(group) = target {
            target = *group.elem;
        }
        let name = declarations::type_path(&target)?
            .segments
            .last()
            .expect("a type path has a name")
            .ident
            .clone();
        input.parse::<Token![:]>()?;
        let root = input.parse()?;
        input.parse::<Token![,]>()?;
        let clock = input.parse()?;
        input.parse::<Token![,]>()?;
        let priority = input.parse()?;
        let contributions = if input.peek(Token![,]) {
            input.parse::<Token![,]>()?;
            Some(input.parse()?)
        } else {
            None
        };
        if input.peek(Token![where]) {
            generics.where_clause = Some(input.parse::<WhereClause>()?);
        }
        input.parse::<Token![;]>()?;
        input.parse::<kw::parts>()?;
        let parts = bracket_list(input)?;
        input.parse::<Token![;]>()?;
        let views_span = input.parse::<kw::views>()?.span;
        let views;
        braced!(views in input);
        let mut parsed = Vec::new();
        while !views.is_empty() {
            parsed.push(views.parse()?);
        }
        let handlers = if input.peek(kw::handlers) {
            input.parse::<kw::handlers>()?;
            let handlers = bracket_list(input)?;
            input.parse::<Token![;]>()?;
            handlers
        } else {
            Vec::new()
        };
        let locators = if input.peek(kw::locators) {
            input.parse::<kw::locators>()?;
            let declarations;
            braced!(declarations in input);
            let mut locators = Vec::new();
            while !declarations.is_empty() {
                locators.push(declarations.parse()?);
            }
            locators
        } else {
            Vec::new()
        };
        let scoped = if input.peek(kw::scoped) {
            input.parse::<kw::scoped>()?;
            let declarations;
            braced!(declarations in input);
            let mut plans = Vec::new();
            while !declarations.is_empty() {
                plans.push(declarations.parse()?);
            }
            plans
        } else {
            Vec::new()
        };
        if input.peek(kw::operations) {
            return Err(input.error("declare external borrows in scoped with needs"));
        }
        let budget = if input.peek(kw::budget) {
            input.parse::<kw::budget>()?;
            Some(syn::parse2(group(input)?)?)
        } else {
            None
        };
        let service = if input.peek(kw::service) {
            input.parse::<kw::service>()?;
            Some(syn::parse2(group(input)?)?)
        } else {
            None
        };
        let check_points = input.peek(kw::check_points);
        if check_points {
            input.parse::<kw::check_points>()?;
            input.parse::<Token![;]>()?;
        }
        Ok(Self {
            generics,
            name,
            target,
            root,
            clock,
            priority,
            contributions,
            parts,
            views_span,
            views: parsed,
            handlers,
            scoped,
            locators,
            budget,
            service,
            check_points,
        })
    }
}

struct View {
    visibility: Visibility,
    name: Ident,
    kind: Type,
    child: Option<ChildView>,
}
struct ChildView {
    parent: Type,
    key: Option<Type>,
}
impl Parse for View {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        let visibility = input.parse()?;
        let name = input.parse()?;
        input.parse::<Token![for]>()?;
        let kind = input.parse()?;
        let child = if input.peek(kw::under) {
            input.parse::<kw::under>()?;
            let parent = input.parse()?;
            let key = if input.peek(kw::key) {
                input.parse::<kw::key>()?;
                Some(input.parse()?)
            } else {
                None
            };
            Some(ChildView { parent, key })
        } else {
            None
        };
        input.parse::<Token![;]>()?;
        Ok(Self {
            visibility,
            name,
            kind,
            child,
        })
    }
}

struct Handler {
    kind: Type,
    ty: Type,
}
impl Parse for Handler {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        let kind = input.parse()?;
        input.parse::<Token![:]>()?;
        Ok(Self {
            kind,
            ty: input.parse()?,
        })
    }
}

struct Exported<T> {
    parameters: Punctuated<GenericParam, Token![,]>,
    receiver: Type,
    declaration: T,
}

impl<T: Parse> Parse for Exported<T> {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        Ok(Self {
            parameters: parameters(input)?,
            receiver: syn::parse2(group(input)?)?,
            declaration: input.parse()?,
        })
    }
}

fn parts(composition: &Composition, tokens: TokenStream) -> Result<(Vec<Shares>, TokenStream)> {
    let declarations = parse_answers::<Exported<Shares>>(tokens)?;
    if declarations.len() != composition.parts.len() {
        return Err(Error::new_spanned(
            &composition.name,
            "part callback count does not match the parts list",
        ));
    }
    let mut checks = TokenStream::new();
    let parts = declarations
        .into_iter()
        .zip(&composition.parts)
        .map(|(exported, actual)| {
            let mut substitute =
                Substitution::for_receiver(&exported.parameters, &exported.receiver, actual)?;
            let bindings = substitute.check_type_bindings(actual);
            if !bindings.is_empty() {
                checks.extend(composition.wrap_check(Span::call_site(), bindings));
            }
            let mut shares = exported.declaration;
            shares.contributions = shares
                .contributions
                .as_ref()
                .map(|ty| substitute.resolve(ty));
            for row in shares.components.iter_mut().chain(&mut shares.calls) {
                row.kind = composition.share_kind(substitute.resolve(&row.kind));
                for ty in &mut row.items {
                    *ty = substitute.resolve(ty);
                }
            }
            for row in &mut shares.constructors {
                row.kind = composition.share_kind(substitute.resolve(&row.kind));
                for entry in &mut row.items {
                    match entry {
                        Constructor::One(ty) => *ty = substitute.resolve(ty),
                        Constructor::Group { builder, outputs } => {
                            *builder = substitute.resolve(builder);
                            for output in outputs {
                                *output = substitute.resolve(output);
                            }
                        }
                    }
                }
            }
            let mut choice = 0;
            for row in &mut shares.reactions {
                row.kind = composition.share_kind(substitute.resolve(&row.kind));
                for reaction in &mut row.items {
                    if let Some(guard) = &mut reaction.guard {
                        guard.resolve(actual, &composition.target, choice);
                        choice += 1;
                    }
                    reaction.point = composition.share_point(substitute.resolve(&reaction.point));
                    reaction.reaction = substitute.resolve(&reaction.reaction);
                }
            }
            Ok(shares)
        })
        .collect::<Result<_>>()?;
    Ok((parts, checks))
}

impl Composition {
    fn impl_decl_trail(&self) -> TokenStream {
        if self.generics.params.is_empty() {
            TokenStream::new()
        } else {
            let params = self.generics.params.iter();
            quote!(#(#params,)*)
        }
    }

    fn impl_decl_lead(&self) -> TokenStream {
        if self.generics.params.is_empty() {
            TokenStream::new()
        } else {
            let params = self.generics.params.iter();
            quote!(#(, #params)*)
        }
    }

    fn type_args_lead(&self) -> TokenStream {
        if self.generics.params.is_empty() {
            TokenStream::new()
        } else {
            let args = self.generics.params.iter().map(|param| match param {
                GenericParam::Type(ty) => {
                    let ident = &ty.ident;
                    quote!(#ident)
                }
                GenericParam::Const(konst) => {
                    let ident = &konst.ident;
                    quote!(#ident)
                }
                GenericParam::Lifetime(lt) => {
                    let lt = &lt.lifetime;
                    quote!(#lt)
                }
            });
            quote!(#(, #args)*)
        }
    }

    fn where_preds(&self) -> TokenStream {
        let Some(where_clause) = &self.generics.where_clause else {
            return TokenStream::new();
        };
        let preds = where_clause.predicates.iter();
        quote!(#(#preds,)*)
    }

    fn where_clause(&self) -> TokenStream {
        let preds = self.where_preds();
        if preds.is_empty() {
            TokenStream::new()
        } else {
            quote!(where #preds)
        }
    }

    fn gen_end(&self) -> TokenStream {
        let types: Vec<_> = self
            .generics
            .params
            .iter()
            .filter_map(|param| match param {
                GenericParam::Type(ty) => {
                    let ident = &ty.ident;
                    Some(quote!(#ident))
                }
                _ => None,
            })
            .collect();
        if types.is_empty() {
            quote!(())
        } else {
            quote!(::core::marker::PhantomData<fn() -> (#(#types,)*)>)
        }
    }

    fn gen_group(&self) -> TokenStream {
        let decl_trail = self.impl_decl_trail();
        let decl_lead = self.impl_decl_lead();
        let args_lead = self.type_args_lead();
        let where_preds = self.where_preds();
        let end = self.gen_end();
        quote!([[#decl_trail] [#decl_lead] [#args_lead] [#where_preds] [#end]])
    }

    fn wrap_check(&self, span: Span, body: TokenStream) -> TokenStream {
        if self.generics.params.is_empty() && self.generics.where_clause.is_none() {
            return quote_spanned! {span=>
                const _: fn() = || {
                    #body
                };
            };
        }
        let decl_trail = self.impl_decl_trail();
        let where_clause = self.where_clause();
        quote_spanned! {span=>
            const _: () = {
                #[allow(dead_code)]
                fn __nitori_check<#decl_trail>() #where_clause {
                    #body
                }
            };
        }
    }

    fn share_kind(&self, kind: Type) -> Type {
        if self.is_root(&kind) {
            self.root.clone()
        } else {
            kind
        }
    }

    /// Name the root in the driver's own points as in the rows, so that a point
    /// `NodeStarted<RootOf<Q>>` is found at the root.
    fn share_point(&self, point: Type) -> Type {
        let mut path = match needs::lifecycle_point(&point) {
            Ok(Some((_, kind))) if self.is_root(kind) => declarations::type_path(&point)
                .expect("a lifecycle point is a path")
                .clone(),
            _ => return point,
        };
        let root = &self.root;
        path.segments
            .last_mut()
            .expect("a type path has a name")
            .arguments = PathArguments::AngleBracketed(syn::parse_quote!(<#root>));
        Type::Path(TypePath { qself: None, path })
    }

    fn is_root(&self, kind: &Type) -> bool {
        spelling(kind) == spelling(&self.root)
            || needs::type_word(kind).is_ok_and(|(word, arguments)| {
                let target = spelling(&self.target);
                matches!(arguments.as_slice(), [q] if word == "RootOf" && spelling(q) == target)
            })
    }
}

fn path_spelling(path: &Path) -> String {
    quote!(#path).to_string()
}

struct Component<'a> {
    ty: &'a Type,
    spelling: String,
    head: Option<Ident>,
    owner: usize,
    field: Ident,
    plan: Ident,
}

struct BuildStep<'a> {
    ty: &'a Type,
    owner: usize,
    fields: BuiltFields,
}

enum BuiltFields {
    One(usize),
    Group(std::ops::Range<usize>),
}

struct Node<'a> {
    view: &'a View,
    parent: Option<usize>,
    components: Vec<Component<'a>>,
    builders: Vec<BuildStep<'a>>,
    calls: Vec<&'a Type>,
    lifecycle: [Vec<&'a ReactsTo>; 2],
    handler: Option<&'a Type>,
}

struct Model<'a> {
    parts: &'a [Shares],
    part_spellings: Vec<String>,
    node_kind_spellings: Vec<String>,
    composition: &'a Composition,
    nodes: Vec<Node<'a>>,
    /// Whether a part registers a reaction to a point named through `$crate`
    /// ([`spells_crate`]). Spelling then does not identify the points, so each
    /// firing is compared with the parts by type, and an external loan looks
    /// its reactions up by type.
    crate_points: bool,
}
impl<'a> Model<'a> {
    fn new(composition: &'a Composition, parts: &'a [Shares]) -> Result<Self> {
        let mut nodes = Vec::<Node<'a>>::new();
        let mut indices = HashMap::new();
        let mut handlers = HashMap::new();
        for handler in &composition.handlers {
            if handlers
                .insert(spelling(&handler.kind), &handler.ty)
                .is_some()
            {
                return Err(Error::new_spanned(
                    &handler.kind,
                    "duplicate handler for this node kind",
                ));
            }
        }

        for (index, view) in composition.views.iter().enumerate() {
            let kind = spelling(&view.kind);
            let parent = match &view.child {
                None if index == 0 && kind == spelling(&composition.root) => None,
                Some(child) if index > 0 => {
                    Some(*indices.get(&spelling(&child.parent)).ok_or_else(|| {
                        Error::new_spanned(
                            &child.parent,
                            "declare the parent's view before its child",
                        )
                    })?)
                }
                _ => {
                    return Err(Error::new_spanned(
                        &view.kind,
                        "declare the root view first and name each child's parent",
                    ));
                }
            };
            if indices.insert(kind.clone(), index).is_some() {
                return Err(Error::new_spanned(
                    &view.kind,
                    "duplicate view for this node kind",
                ));
            }
            let mut components = Vec::new();
            let mut calls = Vec::new();
            let mut builders = Vec::new();
            let mut used = HashMap::new();
            let mut registrations = HashMap::<String, (&Type, String)>::new();
            for (owner, shares) in parts.iter().enumerate() {
                let mut register = |components: &mut Vec<Component<'a>>, ty: &'a Type| {
                    let spelling = spelling(ty);
                    let (previous, registered) = registrations
                        .entry(registration_spelling(ty))
                        .or_insert_with(|| (ty, spelling.clone()));
                    if *registered != spelling {
                        let kind = display_spelling(&kind);
                        let first = display_spelling(registered);
                        let second = display_spelling(&spelling);
                        let mut error = needs::diagnostic(
                            ty,
                            format!(
                                "the same component type is registered on `{kind}` as `{first}` and `{second}`; use one spelling for both registrations"
                            ),
                        );
                        error.combine(needs::diagnostic(
                            previous,
                            "first spelling of this component type",
                        ));
                        return Err(error);
                    }
                    if let Some(previous) = used.insert((owner, spelling.clone()), ty) {
                        let mut error = Error::new_spanned(
                            ty,
                            "this part declares the component type twice on the same node kind",
                        );
                        error.combine(Error::new_spanned(
                            previous,
                            "first declaration of this component type",
                        ));
                        return Err(error);
                    }
                    let column = components.len();
                    let head = declarations::type_path(ty)
                        .ok()
                        .and_then(|path| path.segments.last())
                        .map(|segment| segment.ident.clone());
                    components.push(Component {
                        ty,
                        spelling,
                        head,
                        owner,
                        field: format_ident!("component_{column}"),
                        plan: format_ident!("{}Component{column}", view.name),
                    });
                    Ok(column)
                };
                for ty in at(&shares.components, &view.kind) {
                    builders.push(BuildStep {
                        ty,
                        owner,
                        fields: BuiltFields::One(register(&mut components, ty)?),
                    });
                }
                for constructor in at(&shares.constructors, &view.kind) {
                    match constructor {
                        Constructor::One(ty) => builders.push(BuildStep {
                            ty,
                            owner,
                            fields: BuiltFields::One(register(&mut components, ty)?),
                        }),
                        Constructor::Group { builder, outputs } => {
                            // Each constructor appends its output columns contiguously.
                            let first = components.len();
                            for ty in outputs {
                                register(&mut components, ty)?;
                            }
                            builders.push(BuildStep {
                                ty: builder,
                                owner,
                                fields: BuiltFields::Group(first..components.len()),
                            });
                        }
                    }
                }
                calls.extend(at(&shares.calls, &view.kind));
            }
            nodes.push(Node {
                view,
                parent,
                components,
                builders,
                calls,
                lifecycle: [Vec::new(), Vec::new()],
                handler: handlers.remove(&kind),
            });
        }
        if nodes.is_empty() {
            return Err(Error::new_spanned(
                &composition.root,
                "declare the root view",
            ));
        }
        if let Some((_, handler)) = handlers.into_iter().next() {
            return Err(Error::new_spanned(
                handler,
                "handler has no declared node view",
            ));
        }
        for index in 0..nodes.len() {
            let ancestors = Self::chain_from(&nodes, index).rev().collect::<Vec<_>>();
            let kind = spelling(&nodes[index].view.kind);
            for part in parts {
                for &source in &ancestors {
                    for registration in at(&part.reactions, &nodes[source].view.kind) {
                        if let Some((edge, target)) = needs::lifecycle_point(&registration.point)?
                            && spelling(target) == kind
                        {
                            nodes[index].lifecycle[edge].push(registration);
                        }
                    }
                }
            }
        }
        let part_spellings = composition.parts.iter().map(spelling).collect();
        let node_kind_spellings = nodes.iter().map(|node| spelling(&node.view.kind)).collect();
        let crate_points = parts.iter().any(|part| {
            nodes
                .iter()
                .flat_map(|node| at(&part.reactions, &node.view.kind))
                .any(|item| spells_crate(&spelling(&item.point)))
        });
        let model = Self {
            composition,
            part_spellings,
            node_kind_spellings,
            nodes,
            parts,
            crate_points,
        };
        advanced::validate_locators(&model)?;
        Ok(model)
    }

    fn check_registration_types(&self) -> TokenStream {
        let groups = self.nodes.iter().flat_map(|node| {
            let mut by_head = BTreeMap::<_, Vec<_>>::new();
            let mut spellings = HashSet::new();
            for component in &node.components {
                let Ok(path) = declarations::type_path(component.ty) else {
                    continue;
                };
                let Some(head) = path.segments.last() else {
                    continue;
                };
                if spellings.insert(spelling(component.ty)) {
                    by_head.entry(&head.ident).or_default().push(component.ty);
                }
            }
            by_head
                .into_values()
                .filter(|spellings| spellings.len() > 1)
        });
        let decl_trail = self.composition.impl_decl_trail();
        let where_clause = self.composition.where_clause();
        let target = &self.composition.target;
        let checks = groups.map(|spellings| {
            let impls = spellings.into_iter().map(|component| {
                let span = needs::diagnostic_span(component);
                quote_spanned!(span=>
                    impl<#decl_trail> ComponentRegistrationsMustUseTheSameSpelling<#target>
                        for #component #where_clause {}
                )
            });
            quote! {
                const _: () = {
                    trait ComponentRegistrationsMustUseTheSameSpelling<Q> {}
                    #(#impls)*
                };
            }
        });
        quote!(#(#checks)*)
    }

    fn chain_from(nodes: &[Node<'a>], index: usize) -> impl DoubleEndedIterator<Item = usize> {
        let mut chain = vec![index];
        let mut parent = nodes[index].parent;
        while let Some(index) = parent {
            chain.push(index);
            parent = nodes[index].parent;
        }
        chain.into_iter()
    }

    fn chain(&self, index: usize) -> impl DoubleEndedIterator<Item = usize> {
        Self::chain_from(&self.nodes, index)
    }

    /// Whether to compare the reactions to the point spelled `point` with the
    /// parts.
    fn checks_point(&self, point: &str) -> bool {
        self.composition.check_points || self.crate_points || spells_crate(point)
    }

    fn reactions(&self, origin: usize, point: &Type) -> Vec<&'a ReactsTo> {
        let point = spelling(point);
        let mut reactions = self.declared_reactions(origin);
        reactions.retain(|declaration| spelling(&declaration.point) == point);
        reactions
    }

    /// The reactions to any point declared on the path to the kind `origin`:
    /// in part order, and from the root down within each part.
    fn declared_reactions(&self, origin: usize) -> Vec<&'a ReactsTo> {
        let mut reactions = Vec::new();
        for part in self.parts {
            for kind in self.chain(origin).rev() {
                reactions.extend(at(&part.reactions, &self.nodes[kind].view.kind));
            }
        }
        reactions
    }

    fn callbacks(&self) -> Result<Vec<Path>> {
        let mut seen = HashSet::new();
        let mut callbacks = Vec::new();
        let mut push = |ty, role| -> Result<()> {
            let path = callback_path(ty, role)?;
            if seen.insert(path_spelling(&path)) {
                callbacks.push(path);
            }
            Ok(())
        };
        for node in &self.nodes {
            for component in &node.components {
                push(component.ty, "Component")?;
            }
            for builder in &node.builders {
                push(builder.ty, "Build")?;
            }
            for &call in &node.calls {
                push(call, "CallKind")?;
            }
            for part in self.parts {
                for ReactsTo { reaction, .. } in at(&part.reactions, &node.view.kind) {
                    push(reaction, "Reaction")?;
                }
            }
            if let Some(handler) = node.handler {
                push(handler, "HandleRequest")?;
            }
        }
        Ok(callbacks)
    }
}

struct NeedDeclaration {
    trait_arguments: Vec<Type>,
    /// The positions, among the export's parameters, of the arguments of its
    /// type alias when the alias spells the needs themselves (`direct`); `None`
    /// when the alias projects them from the part's impl (`projected`).
    direct: Option<Vec<usize>>,
    needs: Type,
}

impl Parse for NeedDeclaration {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        let trait_arguments = bracket_list(input)?;
        let contents;
        bracketed!(contents in input);
        let form: Ident = contents.parse()?;
        let direct = match form.to_string().as_str() {
            "direct" => {
                let mut used = Vec::new();
                while !contents.is_empty() {
                    used.push(contents.parse::<syn::LitInt>()?.base10_parse()?);
                }
                Some(used)
            }
            "projected" => None,
            _ => return Err(Error::new_spanned(form, "expected `direct` or `projected`")),
        };
        Ok(Self {
            trait_arguments,
            direct,
            needs: input.parse()?,
        })
    }
}

enum NeedsFor<'a> {
    Build {
        owner: &'a Type,
        kind: &'a Type,
    },
    Component {
        owner: &'a Type,
        kind: &'a Type,
    },
    Call(&'a Type),
    Handler(&'a Type),
    Reaction(&'a Type),
    Capability,
    Contribute {
        family: &'a Type,
        declared: Option<&'a needs::NeedType>,
    },
}

#[derive(Default)]
struct Answers {
    declarations: HashMap<String, Exported<NeedDeclaration>>,
    needs_checks: RefCell<BTreeMap<(String, String), TokenStream>>,
    fire_runners: RefCell<advanced::FireRunners>,
    path_loans: RefCell<advanced::PathLoans>,
    positions: RefCell<advanced::Positions>,
    // Capabilities and contributions are discovered in the instantiated needs.
    requested: RefCell<Vec<Path>>,
}

impl Answers {
    fn from_declarations(paths: &[Path], declarations: Vec<Exported<NeedDeclaration>>) -> Self {
        Self {
            declarations: paths.iter().map(path_spelling).zip(declarations).collect(),
            ..Self::default()
        }
    }

    fn batch(&self) -> CallbackBatch<'_> {
        CallbackBatch::new(&self.requested)
    }
}
fn answer(
    model: &Model<'_>,
    answers: &Answers,
    ty: &Type,
    binding: NeedsFor<'_>,
) -> Result<needs::Needs> {
    let q = &model.composition.target;
    let (role, module, arguments) = match binding {
        NeedsFor::Build { owner, kind } | NeedsFor::Component { owner, kind } => {
            let role = if matches!(binding, NeedsFor::Build { .. }) {
                "Build"
            } else {
                "Component"
            };
            (
                role,
                "component",
                vec![
                    owner.clone(),
                    syn::parse_quote!(#DriverCrate::call::PartsOf<#q>),
                    kind.clone(),
                ],
            )
        }
        NeedsFor::Call(kind) => (
            "CallKind",
            "call",
            vec![syn::parse_quote!(#q), kind.clone()],
        ),
        NeedsFor::Handler(kind) => (
            "HandleRequest",
            "request",
            vec![kind.clone(), model.composition.priority.clone()],
        ),
        NeedsFor::Reaction(point) => ("Reaction", "react", vec![point.clone()]),
        NeedsFor::Capability => ("Capability", "capability", Vec::new()),
        NeedsFor::Contribute { family, .. } => ("Contribute", "capability", vec![family.clone()]),
    };
    let path = callback_path(ty, role)?;
    let key = path_spelling(&path);
    let export = answers.declarations.get(&key).ok_or_else(|| {
        if matches!(binding, NeedsFor::Capability | NeedsFor::Contribute { .. }) {
            answers.requested.borrow_mut().push(path.clone());
        }
        Error::new_spanned(ty, "missing needs callback response")
    })?;
    let declared_args = &export.declaration.trait_arguments;
    if declared_args.len() != arguments.len() {
        return Err(needs::diagnostic(
            ty,
            format!(
                "the `{role}` needs export declares {} type arguments, but this registration requires {}",
                declared_args.len(),
                arguments.len()
            ),
        ));
    }
    let mut substitute = Substitution::for_receiver(&export.parameters, &export.receiver, ty)
        .map_err(|error| needs::diagnostic(ty, error))?;
    substitute
        .bind_arguments(&export.parameters, declared_args, &arguments)
        .map_err(|error| needs::diagnostic(ty, error))?;
    let instantiated = export
        .parameters
        .iter()
        .map(|parameter| substitute.argument(parameter))
        .collect::<Option<Vec<_>>>();
    if instantiated.is_none()
        && let Some(missing) = export.parameters.iter().find(|parameter| {
            !substitute.can_be_concealed(parameter) && substitute.argument(parameter).is_none()
        })
    {
        let missing = match missing {
            GenericParam::Lifetime(parameter) => parameter.lifetime.to_string(),
            GenericParam::Type(parameter) => parameter.ident.to_string(),
            GenericParam::Const(parameter) => parameter.ident.to_string(),
        };
        return Err(needs::diagnostic(
            ty,
            format!(
                "cannot check the `{role}` needs export for `{}`: cannot bind impl parameter `{missing}`; expose it as a generic argument that the registration names directly",
                display_spelling(&spelling(ty)),
            ),
        ));
    }
    let needs = needs::Needs::parse(&export.declaration.needs, |need| substitute.resolve(need))?;

    let name = format_ident!("{role}");
    let module = format_ident!("{module}");
    let member = format_ident!(
        "{}",
        if role == "Build" {
            "BuildNeeds"
        } else {
            "Needs"
        }
    );
    let ty_base = if let NeedsFor::Contribute { declared, .. } = binding {
        // The registered PartNeeds already resolves the receiver and family in
        // their declaration scopes. Traversal probes do not emit a type check.
        let Some(declared) = declared else {
            return Ok(needs);
        };
        declared.clone()
    } else {
        let args = (!arguments.is_empty()).then(|| quote!(<#(#arguments),*>));
        needs::NeedType::root(quote!(<#ty as #DriverCrate::#module::#name #args>::#member))
    };
    let binding_checks = substitute.check_type_bindings(ty);
    // The export's alias spells the needs when it is `direct`. An anonymous
    // lifetime cannot be named in an impl header and signature, so those keep
    // the projection.
    // The arguments of the export's type alias: those the alias keeps when it
    // spells the needs, otherwise all of the export's parameters.
    let alias_arguments =
        instantiated
            .as_ref()
            .and_then(|instantiated| match &export.declaration.direct {
                Some(used) => used
                    .iter()
                    .map(|&index| instantiated.get(index).cloned())
                    .collect::<Option<Vec<_>>>(),
                None => Some(instantiated.clone()),
            });
    // The export's pattern has to fit this registration; if not, the
    // registration's own needs differ from the export and are diagnosed through
    // the projection.
    // The part a registration belongs to is the one an export can be bound to
    // by mistake, so a declared part that is a plain path must be qualified like
    // the registration's.
    let owner_position = matches!(binding, NeedsFor::Build { .. } | NeedsFor::Component { .. });
    let applies = matches_pattern(&export.parameters, &export.receiver, ty, false)
        && declared_args.iter().zip(&arguments).enumerate().all(
            |(position, (declared, actual))| {
                matches_pattern(
                    &export.parameters,
                    declared,
                    actual,
                    owner_position && position == 0,
                )
            },
        );
    let spelled = alias_arguments
        .as_ref()
        .filter(|arguments| {
            export.declaration.direct.is_some()
                && applies
                && !matches!(binding, NeedsFor::Contribute { .. })
                // An anonymous lifetime cannot be named in an impl header.
                && !arguments.iter().any(|argument| {
                    matches!(argument, syn::GenericArgument::Lifetime(lifetime) if lifetime.ident == "_")
                })
        })
        .map(|arguments| {
            let alias_args = (!arguments.is_empty()).then(|| quote!(<#(#arguments),*>));
            quote!(#path #alias_args)
        });
    if instantiated.is_some() || !binding_checks.is_empty() {
        let base = ty_base.project();
        answers
            .needs_checks
            .borrow_mut()
            .entry((key, base.to_string()))
            .or_insert_with(|| {
                let span = needs::diagnostic_span(ty);
                let check_needs = alias_arguments.map(|arguments| {
                    let alias_args = (!arguments.is_empty()).then(|| quote!(<#(#arguments),*>));
                    let receiver = display_spelling(&spelling(ty))
                        .replace('{', "{{")
                        .replace('}', "}}");
                    let message = format!(
                        "the needs export for `{receiver}` differs from the needs of this `{role}` registration"
                    );
                    // Compare expression types so the proofs do not introduce
                    // new type items that can require revealing opaque types.
                    quote_spanned! {span=>
                        #[diagnostic::on_unimplemented(
                            message = #message,
                            label = "this registration's needs differ from the export",
                            note = "exported needs: `{Exported}`; registered needs: `{Self}`",
                            note = "give these impls the same needs or use distinct receiver types"
                        )]
                        trait MatchingNeeds<Exported> {}
                        #[diagnostic::do_not_recommend]
                        impl<N> MatchingNeeds<N> for N {}
                        fn check<E, R: MatchingNeeds<E>>(
                            _: ::core::marker::PhantomData<E>,
                            _: ::core::marker::PhantomData<R>,
                        ) {}
                        let exported = ::core::marker::PhantomData::<#path #alias_args>;
                        let registered = ::core::marker::PhantomData::<#base>;
                        check(exported, registered);
                    }
                });
                model.composition.wrap_check(
                    span,
                    quote_spanned! {span=>
                        #binding_checks
                        #check_needs
                    },
                )
            });
    }
    Ok(needs.with_type(ty_base).with_spelled(spelled))
}
