//! Generate the short loans of a branch list and of a reaction firing.

use crate::composition::driver_crate::DriverCrate;

use std::collections::{BTreeMap, BTreeSet, btree_map::Entry};

use proc_macro2::{Span, TokenStream};
use quote::{format_ident, quote};
use syn::{Error, Ident, Result, Type};

use super::{
    Answers, ExpansionKey, Model, Projection, ProjectionScope, position, project_in,
    require_sole_branch, route,
};
use crate::composition::{
    ReactsTo, answer,
    declarations::{spelling, spells_crate},
    list_value,
    needs::{NeedType, Needs, items, type_word},
    reaction::Guard,
};

#[allow(clippy::too_many_arguments)]
pub(super) fn project(
    scope: ProjectionScope,
    model: &Model<'_>,
    answers: &Answers,
    origin: usize,
    needs: &Needs,
    firing: &[String],
    expanding: &[ExpansionKey],
    marker: &TokenStream,
) -> Result<Option<Projection>> {
    for (index, need) in needs.items.iter().enumerate() {
        let Ok((word, arguments)) = type_word(&need.resolved) else {
            continue;
        };
        let (word @ ("SequentialNeeds" | "Fire"), [argument]) =
            (word.as_str(), arguments.as_slice())
        else {
            continue;
        };
        require_sole_branch(needs, &need.declared)?;
        let checked = match word {
            "SequentialNeeds" => branches(
                model,
                answers,
                origin,
                argument,
                firing,
                expanding,
                &needs.item_type(index).arg("SequentialNeeds", 0, 1),
                marker,
            )?,
            _ => fire(model, answers, origin, argument, firing)?,
        };
        return Ok(Some(wrap(scope, model, origin, checked, needs.list)));
    }
    Ok(None)
}

/// Shapes a single holding item in the same way as a scalar need or a one-item list.
fn wrap(
    scope: ProjectionScope,
    model: &Model<'_>,
    origin: usize,
    Projection { position, body }: Projection,
    list: bool,
) -> Projection {
    let position = if list {
        quote!(#DriverCrate::nitori_hetero::List![#position])
    } else {
        position
    };
    let values = list_value([quote!(loan)]);
    let resolve = route::live(model, origin);
    let success = quote! {
        let state = #DriverCrate::need::ScopeState::owned(root, context, at.clone());
        let loan = #body;
        Some(#DriverCrate::need::LoanValues::into_view(#values))
    };
    let body = match scope {
        ProjectionScope::Enclosing => quote! {
            #resolve?;
            #success
        },
        ProjectionScope::ShortLoan => quote! {
            if ::core::option::Option::is_some(&#resolve) {
                #success
            } else {
                ::core::option::Option::None
            }
        },
    };
    Projection { position, body }
}

fn reborrow() -> TokenStream {
    quote! {
        let root = state.root.reborrow();
        let at = &*state.anchor;
        let context = &mut *state.context;
    }
}

#[allow(clippy::too_many_arguments)]
fn branches(
    model: &Model<'_>,
    answers: &Answers,
    origin: usize,
    list: &Type,
    firing: &[String],
    expanding: &[ExpansionKey],
    expected: &NeedType,
    marker: &TokenStream,
) -> Result<Projection> {
    let q = &model.composition.target;
    let kind = &model.nodes[origin].view.kind;
    let reborrow = reborrow();
    let (positions, table) = if matches!(list, Type::Macro(mac) if mac.mac.path.segments.last().is_some_and(|name| name.ident == "List"))
    {
        let mut positions = Vec::new();
        let mut table = quote!(());
        let inputs = items(list)?;
        let len = inputs.len();
        let mut batch = answers.batch();
        let mut projections = Vec::new();
        for (index, branch) in inputs.iter().enumerate().rev() {
            projections.extend(batch.expand(|| {
                let needs = Needs::parse(branch, Type::clone)?.with_type(expected.list(index, len));
                let projected = project_in(
                    ProjectionScope::ShortLoan,
                    model,
                    answers,
                    origin,
                    &needs,
                    firing,
                    expanding,
                    marker,
                )?;
                Ok((index, projected))
            })?);
        }
        batch.complete()?;
        for (index, Projection { position, body }) in projections {
            positions.push(position);
            let entry = branch_entry(kind, marker, index, &reborrow, &body);
            table = quote!((#entry, #table,));
        }
        positions.reverse();
        (
            quote!(#DriverCrate::nitori_hetero::List![#(#positions),*]),
            table,
        )
    } else {
        let mut leaves = Vec::new();
        let tree = parse_branch_tree(list, expected, &mut leaves)?;
        if let BranchTree::Leaf(_) = tree {
            return Err(Error::new_spanned(
                list,
                "a branch tree needs at least two branches; write SequentialNeeds<List![...]> for one branch",
            ));
        }
        let mut batch = answers.batch();
        let mut projections = Vec::with_capacity(leaves.len());
        for (index, branch, branch_expected) in &leaves {
            projections.extend(batch.expand(|| {
                let needs = Needs::parse(branch, Type::clone)?.with_type(branch_expected.clone());
                let projected = project_in(
                    ProjectionScope::ShortLoan,
                    model,
                    answers,
                    origin,
                    &needs,
                    firing,
                    expanding,
                    marker,
                )?;
                Ok((*index, projected))
            })?);
        }
        batch.complete()?;
        let mut ordered: Vec<Option<Projection>> = (0..leaves.len()).map(|_| None).collect();
        for (index, projected) in projections {
            ordered[index] = Some(projected);
        }
        let projections: Vec<_> = ordered
            .into_iter()
            .map(|entry| entry.expect("all branch tree leaves expanded"))
            .collect();
        assemble_branch_tree(&tree, &projections, kind, marker, &reborrow)
    };
    let source =
        quote!(#DriverCrate::need::BranchPosition<#q, #kind, #DriverCrate::need::EmptyPos>);
    let position = position::named(
        model,
        answers,
        &quote! {
            type Branches = #source;
            type Inner = #positions;
        },
    );
    let list_type = expected.project();
    let body = quote!({
        #DriverCrate::need::Sequential::<#list_type, #positions, #source>::new(state, &#table)
    });
    Ok(Projection { position, body })
}

enum BranchTree {
    Leaf(usize),
    Node {
        arity: usize,
        children: Vec<BranchTree>,
    },
}

fn branch_tree_error(ty: &Type) -> Error {
    Error::new_spanned(
        ty,
        "SequentialNeeds expects List![...] or a balanced branch tree of branch needs",
    )
}

fn parse_branch_tree(
    ty: &Type,
    expected: &NeedType,
    leaves: &mut Vec<(usize, Type, NeedType)>,
) -> Result<BranchTree> {
    let Ok((word, args)) = type_word(ty) else {
        return Err(branch_tree_error(ty));
    };
    match (word.as_str(), args.as_slice()) {
        ("BranchLeaf", [inner]) => {
            let index = leaves.len();
            let leaf_expected = expected.arg("BranchLeaf", 0, 1);
            leaves.push((index, (*inner).clone(), leaf_expected));
            Ok(BranchTree::Leaf(index))
        }
        ("Branch2", children) if children.len() == 2 => {
            parse_branch_node("Branch2", children, expected, leaves)
        }
        ("Branch3", children) if children.len() == 3 => {
            parse_branch_node("Branch3", children, expected, leaves)
        }
        ("Branch4", children) if children.len() == 4 => {
            parse_branch_node("Branch4", children, expected, leaves)
        }
        _ => Err(branch_tree_error(ty)),
    }
}

fn parse_branch_node(
    word: &'static str,
    children: &[&Type],
    expected: &NeedType,
    leaves: &mut Vec<(usize, Type, NeedType)>,
) -> Result<BranchTree> {
    let arity = children.len();
    let parsed = children
        .iter()
        .enumerate()
        .map(|(index, child)| parse_branch_tree(child, &expected.arg(word, index, arity), leaves))
        .collect::<Result<Vec<_>>>()?;
    Ok(BranchTree::Node {
        arity,
        children: parsed,
    })
}

fn branch_entry(
    kind: &Type,
    marker: &TokenStream,
    index: usize,
    reborrow: &TokenStream,
    body: &TokenStream,
) -> TokenStream {
    quote! {
        |state| {
            #reborrow
            #DriverCrate::driver::expect_live_plan::<#kind, #marker, _>(
                #body, ::core::concat!("short loan branch ", ::core::stringify!(#index))
            )
        }
    }
}

fn assemble_branch_tree(
    tree: &BranchTree,
    projections: &[Projection],
    kind: &Type,
    marker: &TokenStream,
    reborrow: &TokenStream,
) -> (TokenStream, TokenStream) {
    match tree {
        BranchTree::Leaf(index) => {
            let Projection { position, body } = &projections[*index];
            (
                position.clone(),
                branch_entry(kind, marker, *index, reborrow, body),
            )
        }
        BranchTree::Node { arity, children } => {
            let mut positions = Vec::with_capacity(children.len());
            let mut tables = Vec::with_capacity(children.len());
            for child in children {
                let (pos, tab) = assemble_branch_tree(child, projections, kind, marker, reborrow);
                positions.push(pos);
                tables.push(tab);
            }
            let ident = format_ident!("Branch{arity}");
            (
                quote!(#DriverCrate::need::#ident<#(#positions),*>),
                quote!((#(#tables,)*)),
            )
        }
    }
}

// An edge back to a runner still being expanded can hide other points
// reachable through that runner. Recheck such paths under a new caller.
enum Reachable {
    Known(BTreeSet<String>),
    Incomplete,
}

impl Reachable {
    fn insert(&mut self, point: String) {
        if let Self::Known(points) = self {
            points.insert(point);
        }
    }

    fn include(&mut self, nested: &Self) {
        match nested {
            Self::Incomplete => *self = Self::Incomplete,
            Self::Known(more) => {
                if let Self::Known(points) = self {
                    points.extend(more.iter().cloned());
                }
            }
        }
    }

    fn needs_check(&self, firing: &[String]) -> bool {
        match self {
            Self::Known(points) => firing.iter().any(|point| points.contains(point)),
            Self::Incomplete => !firing.is_empty(),
        }
    }
}

struct FireRunner {
    name: Ident,
    definition: TokenStream,
    /// The point and its reactions, if they are compared with the parts.
    check: Option<TokenStream>,
    reachable: Reachable,
}

/// The runner of a deferred point's reactions at a kind: its number, which
/// a `Deferring` carries to the driver, the kind and the fire runner.
struct DeferredRunner {
    index: u32,
    origin: usize,
    point: TokenStream,
    fire: Ident,
}

struct Active {
    origin: usize,
    name: Ident,
    reachable: Reachable,
    guard: Option<Guard>,
}

#[derive(Default)]
pub(in crate::composition) struct FireRunners {
    runners: BTreeMap<(usize, String), FireRunner>,
    active: Vec<Active>,
    next_name: usize,
    type_checks: TokenStream,
    deferred: BTreeMap<(usize, String), DeferredRunner>,
    /// The first point written with `$crate` in each spelling and kind.
    crate_points: BTreeMap<(usize, String), TokenStream>,
}

impl FireRunners {
    pub(in crate::composition) fn definitions(&self) -> TokenStream {
        self.runners
            .values()
            .map(|runner| runner.definition.clone())
            .collect()
    }

    /// Whether a reaction runs at a lend point, or is a deferred firing's target.
    pub(in crate::composition) fn fires_at(&self, origin: usize) -> bool {
        self.runners.keys().any(|(index, _)| *index == origin)
    }

    /// The points to compare with the parts at a lend point, including the
    /// targets of deferred firings.
    pub(in crate::composition) fn point_checks(
        &self,
        origin: usize,
    ) -> impl Iterator<Item = &TokenStream> {
        self.runners
            .range((origin, String::new())..)
            .take_while(move |((index, _), _)| *index == origin)
            .filter_map(|(_, runner)| runner.check.as_ref())
    }

    pub(in crate::composition) fn has_runner(&self, origin: usize, point: &str) -> bool {
        self.runners.contains_key(&(origin, point.to_owned()))
    }

    /// The function that runs a deferred runner by its number, which the
    /// composition's `run_deferred` calls, and its definition; none when
    /// no need defers a point.
    pub(in crate::composition) fn deferred_definition(
        &self,
        model: &Model<'_>,
    ) -> Option<(Ident, TokenStream)> {
        if self.deferred.is_empty() {
            return None;
        }
        let q = &model.composition.target;
        let root = &model.composition.root;
        let decl_lead = model.composition.impl_decl_lead();
        let where_clause = model.composition.where_clause();
        let q_name = &model.composition.name;
        let name = format_ident!(
            "__nitori_{q_name}_deferred",
            span = Span::from(proc_macro::Span::def_site()),
        );
        let mut runners = self.deferred.values().collect::<Vec<_>>();
        runners.sort_by_key(|runner| runner.index);
        let arms = runners.iter().map(|runner| {
            let DeferredRunner {
                index,
                origin,
                point,
                fire,
            } = runner;
            let kind = &model.nodes[*origin].view.kind;
            let position =
                quote!(#DriverCrate::need::BranchPosition<#q, #kind, #DriverCrate::need::EmptyPos>);
            quote! {
                #index => {
                    let state = #DriverCrate::need::ScopeState::<#q, #kind>::owned(
                        root, context, #DriverCrate::driver::deferred_anchor(at),
                    );
                    let mut firing: #DriverCrate::need::Firing<'_, #point, #position> = #fire(state);
                    firing.fire(());
                }
            }
        });
        let definition = quote! {
            #[allow(non_snake_case)]
            fn #name<'r #decl_lead>(
                runner: #DriverCrate::driver::DeferredRunnerNumber,
                root: #DriverCrate::call::RootMut<'r, #q>,
                at: #DriverCrate::structure::KeyRoute<#root>,
                context: &'r mut #DriverCrate::call::ContextOf<#q>,
            ) #where_clause {
                match runner.get() {
                    #(#arms)*
                    // Invariant: a `Deferring` carries a number given above.
                    _ => {}
                }
            }
        };
        Some((name, definition))
    }

    // Only conditions on the cycle itself count. A contradictory prefix
    // must not hide a real cycle entered through another firing.
    pub(super) fn cycle(&mut self, firing: &[String], point: &str) -> bool {
        let Some(start) = firing.iter().rposition(|p| p == point) else {
            return false;
        };
        let mut choices = BTreeMap::new();
        for guard in self.active[start..]
            .iter()
            .filter_map(|active| active.guard.as_ref())
        {
            let (key, negated, selector) = guard.condition();
            if let Some((other, previous)) = choices.insert(key, (negated, selector))
                && other != negated
            {
                // Identical spellings from different part callbacks need
                // not name the same choice. Have Rust verify the identity.
                self.type_checks.extend(quote! {
                    let _: ::core::marker::PhantomData<#selector> =
                        ::core::marker::PhantomData::<#previous>;
                });
                return false;
            }
        }
        true
    }

    pub(in crate::composition) fn type_checks(&self) -> &TokenStream {
        &self.type_checks
    }

    /// A runner serves every use spelled alike. Have Rust verify that uses
    /// through `$crate` name the same point.
    fn same_point(&mut self, key: &(usize, String), point: &Type) {
        if !spells_crate(&key.1) {
            return;
        }
        let point = quote!(#point);
        match self.crate_points.entry(key.clone()) {
            Entry::Vacant(first) => {
                first.insert(point);
            }
            Entry::Occupied(first) => {
                let first = first.get();
                self.type_checks.extend(quote! {
                    let _: ::core::marker::PhantomData<#first> =
                        ::core::marker::PhantomData::<#point>;
                });
            }
        }
    }

    fn reuse(&mut self, key: &(usize, String), firing: &[String]) -> Option<Ident> {
        // An edge closing a mutually exclusive cycle may refer to the
        // runner being built. Reserve its name before walking its children.
        if let Some(index) = firing
            .iter()
            .enumerate()
            .position(|(i, point)| *point == key.1 && self.active[i].origin == key.0)
        {
            let name = self.active[index].name.clone();
            if let Some(parent) = self.active.last_mut() {
                parent.reachable = Reachable::Incomplete;
            }
            return Some(name);
        }
        let runner = self.runners.get(key)?;
        // Walk the original expansion again when needed to report the cycle
        // at the nested Fire, including cycles that cross an At relocation.
        if runner.reachable.needs_check(firing) {
            return None;
        }
        if let Some(parent) = self.active.last_mut() {
            parent.reachable.include(&runner.reachable);
        }
        Some(runner.name.clone())
    }
}

fn fire(
    model: &Model<'_>,
    answers: &Answers,
    origin: usize,
    point: &Type,
    firing: &[String],
) -> Result<Projection> {
    let spelling = spelling(point);
    if answers.fire_runners.borrow_mut().cycle(firing, &spelling) {
        return Err(Error::new_spanned(
            point,
            format!("reaction cycle fires `{spelling}` again"),
        ));
    }
    let q = &model.composition.target;
    let kind = &model.nodes[origin].view.kind;
    let position =
        quote!(#DriverCrate::need::BranchPosition<#q, #kind, #DriverCrate::need::EmptyPos>);
    let Some(name) = runner(model, answers, origin, point, firing)? else {
        // There is no registered point type to identify these tokens.
        // Keep empty firings local, with their own Rust type and order check.
        let body = quote! {
            #DriverCrate::need::Firing::<#point, #position>::new(state, |_, _| {
                #DriverCrate::driver::check_reactions::<
                    #q, #kind, #point, #DriverCrate::nitori_hetero::list::List0
                >();
            })
        };
        return Ok(Projection { position, body });
    };
    let body = quote!({
        let firing: #DriverCrate::need::Firing<'_, #point, #position> = #name(state);
        firing
    });
    Ok(Projection { position, body })
}

/// The number of the runner of the reactions to the deferred point `point`
/// at the kind `origin`, made when a need first defers it there; none when
/// no reaction to it is declared there. If all entries are conditional,
/// pass no target to the driver when the selection is empty.
pub(super) fn defer(
    model: &Model<'_>,
    answers: &Answers,
    origin: usize,
    point: &Type,
    firing: &[String],
) -> Result<Option<TokenStream>> {
    let Some(fire) = runner(model, answers, origin, point, firing)? else {
        return Ok(None);
    };
    let mut runners = answers.fire_runners.borrow_mut();
    let next = runners.deferred.len();
    let runner = runners
        .deferred
        .entry((origin, spelling(point)))
        .or_insert_with(|| DeferredRunner {
            index: u32::try_from(next).expect("fewer than 2^32 deferred runners"),
            origin,
            point: quote!(#point),
            fire,
        });
    let index = runner.index;
    let number = quote!(::core::option::Option::Some(#DriverCrate::driver::DeferredRunnerNumber::new(#index)));
    let reactions = model.reactions(origin, point);
    if reactions.iter().any(|item| item.guard.is_none()) {
        return Ok(Some(number));
    }
    let enabled = reactions
        .iter()
        .filter_map(|item| item.guard.as_ref())
        .map(|g| g.enabled());
    Ok(Some(
        quote!(if #(#enabled)||* { #number } else { ::core::option::Option::None }),
    ))
}

/// The check that no reaction to `point` is declared at the kind `origin`,
/// in the order the composition reads them.
pub(super) fn no_reactions(model: &Model<'_>, origin: usize, point: &TokenStream) -> TokenStream {
    let q = &model.composition.target;
    let kind = &model.nodes[origin].view.kind;
    quote! {
        #DriverCrate::driver::check_reactions::<
            #q, #kind, #point, #DriverCrate::nitori_hetero::list::List0
        >();
    }
}

/// The runner of the reactions to `point` at the kind `origin`: made when
/// first asked for, and the same one after; none when no reaction to it is
/// declared there. Fire and Defer check cycles at their own need spans.
fn runner(
    model: &Model<'_>,
    answers: &Answers,
    origin: usize,
    point: &Type,
    firing: &[String],
) -> Result<Option<Ident>> {
    let spelling = spelling(point);
    let q = &model.composition.target;
    let kind = &model.nodes[origin].view.kind;
    let position =
        quote!(#DriverCrate::need::BranchPosition<#q, #kind, #DriverCrate::need::EmptyPos>);
    let key = (origin, spelling);
    let cached = answers.fire_runners.borrow_mut().reuse(&key, firing);
    if let Some(name) = cached {
        answers.fire_runners.borrow_mut().same_point(&key, point);
        return Ok(Some(name));
    }
    let reactions = model.reactions(origin, point);
    if reactions.is_empty() {
        if let Some(parent) = answers.fire_runners.borrow_mut().active.last_mut() {
            parent.reachable.insert(key.1);
        }
        return Ok(None);
    }

    let mut nested = firing.to_vec();
    nested.push(key.1.clone());
    let name = {
        let mut runners = answers.fire_runners.borrow_mut();
        runners.same_point(&key, point);
        let name = if let Some(runner) = runners.runners.get(&key) {
            runner.name.clone()
        } else {
            let q_name = &model.composition.name;
            let index = runners.next_name;
            runners.next_name += 1;
            format_ident!(
                "__nitori_{q_name}_fire_{index}",
                span = Span::from(proc_macro::Span::def_site())
            )
        };
        runners.active.push(Active {
            origin,
            name: name.clone(),
            reachable: Reachable::Known(BTreeSet::new()),
            guard: None,
        });
        name
    };
    let run = fire_body(model, answers, origin, point, &reactions, &nested);
    let mut runners = answers.fire_runners.borrow_mut();
    let mut reachable = runners.active.pop().expect("the active firing").reachable;
    let run = run?;
    reachable.insert(key.1.clone());
    if let Some(parent) = runners.active.last_mut() {
        parent.reachable.include(&reachable);
    }
    let decl_lead = model.composition.impl_decl_lead();
    let where_clause = model.composition.where_clause();
    let check = model.checks_point(&key.1).then(|| {
        let selected = crate::composition::reaction::selected(&reactions);
        quote!(#point, #selected)
    });
    let definition = quote! {
        #[allow(non_snake_case)]
        #[inline]
        fn #name<'t #decl_lead>(
            state: #DriverCrate::need::ScopeState<'t, #q, #kind>,
        ) -> #DriverCrate::need::Firing<'t, #point, #position> #where_clause {
            #DriverCrate::need::Firing::<#point, #position>::new(
                state, |_state, _payload| { #run },
            )
        }
    };
    runners.runners.insert(
        key,
        FireRunner {
            name: name.clone(),
            definition,
            check,
            reachable,
        },
    );
    Ok(Some(name))
}

fn fire_body(
    model: &Model<'_>,
    answers: &Answers,
    origin: usize,
    point: &Type,
    reactions: &[&ReactsTo],
    firing: &[String],
) -> Result<TokenStream> {
    let kind = &model.nodes[origin].view.kind;
    let reborrow = quote! {
        let root = _state.root.reborrow();
        let at = &*_state.anchor;
        let context = &mut *_state.context;
    };
    let mut run = Vec::new();
    let mut batch = answers.batch();
    for item in reactions {
        let reaction = &item.reaction;
        answers
            .fire_runners
            .borrow_mut()
            .active
            .last_mut()
            .expect("expanding a reaction")
            .guard = item.guard.clone();
        let reaction_marker = quote!(#reaction);
        let Some(Projection { position, body }) = batch.expand(|| {
            let needs = answer(
                model,
                answers,
                reaction,
                super::super::NeedsFor::Reaction(point),
            )?;
            // A reaction starts its own need expansion. The firing path detects
            // cycles that pass through a reaction.
            project_in(
                ProjectionScope::ShortLoan,
                model,
                answers,
                origin,
                &needs,
                firing,
                &[],
                &reaction_marker,
            )
        })?
        else {
            continue;
        };
        let step = quote! {{
            #reborrow
            let view = #DriverCrate::driver::expect_live_plan::<#kind, #reaction, _>(
                #body, ::core::concat!("reaction to `", ::core::stringify!(#point), "`")
            );
            <#reaction as #DriverCrate::react::Reaction<#point>>::run::<#position>(view, _payload);
        }};
        run.push(if let Some(guard) = &item.guard {
            let enabled = guard.enabled();
            quote!(if #enabled #step)
        } else {
            step
        });
    }
    batch.complete()?;
    Ok(quote!(#(#run)*))
}
