//! Match tree needs to kinds and prove that simultaneous borrows can be split.

use std::{
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};

use proc_macro2::TokenStream;
use quote::ToTokens;
use syn::{Error, Result, Type};

use super::{
    Answers, ExpansionKey, Locator, Model, branches, check_expansion, contribution, locator,
    request_kind, sole_branch_message,
};
use crate::composition::{
    Component, NeedsFor, answer,
    declarations::{display_spelling, spelling},
    needs::{
        NeedType, Needs, check_from_part, component, diagnostic, items, part_spelling, type_word,
    },
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Borrow {
    Shared,
    Exclusive,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Column {
    pub kind: usize,
    pub slot: usize,
}

pub(super) enum Selection<'a> {
    Component(Column, Borrow),
    Waker(Column),
    Key(usize, TokenStream),
    Address(usize),
    Requests(usize),
    Clock(TokenStream),
    Wakes(TokenStream),
    /// `Defer<P>` at the node of a kind: the point and the composition's
    /// runner of its reactions there, none when no reaction is declared.
    Defer {
        kind: usize,
        point: TokenStream,
        runner: Option<u32>,
    },
    EmptyContribution(TokenStream),
    List(Vec<Selection<'a>>),
    Capability {
        ty: TokenStream,
        need: Box<Selection<'a>>,
    },
    /// The needs of a part's contribution to a family, expanded in place by
    /// `PartNeeds`. The selection reads like `need`; the wrapper only keeps
    /// where the needs come from for diagnostics.
    Contribution {
        family: Rc<str>,
        part: Rc<str>,
        need: Box<Selection<'a>>,
    },
    Under {
        anchor: usize,
        member: usize,
        need: Box<Selection<'a>>,
    },
    At {
        target: usize,
        selector: &'a Locator,
        need: Box<Selection<'a>>,
    },
}

impl Selection<'_> {
    pub fn is_exclusive(&self) -> bool {
        match self {
            Self::Component(_, Borrow::Exclusive) => true,
            Self::Under { need, .. }
            | Self::At { need, .. }
            | Self::Capability { need, .. }
            | Self::Contribution { need, .. } => need.is_exclusive(),
            Self::List(items) => items.iter().any(Self::is_exclusive),
            _ => false,
        }
    }
}

pub(super) struct Plan<'a> {
    answers: &'a Answers,
    /// The points whose reactions are being expanded around this plan.
    firing: Vec<String>,
    expanding: Vec<ExpansionKey>,
    has_contribution: bool,
    pub needs: Vec<Selection<'a>>,
    pub checks: Vec<TokenStream>,
    pub fields: BTreeMap<Column, Borrow>,
    fallbacks: BTreeMap<Column, String>,
    pub wakers: BTreeSet<Column>,
    /// The kinds a `Defer` records a point at.
    pub defers: BTreeSet<usize>,
    /// An error in the needs of a reaction a `Defer` expanded, already
    /// placed where those needs are written.
    nested: Option<Error>,
}

impl<'a> Plan<'a> {
    pub fn new(
        model: &'a Model<'a>,
        answers: &'a Answers,
        origin: usize,
        needs: &Needs,
        firing: &[String],
    ) -> Result<Self> {
        let mut result = Self {
            answers,
            firing: firing.to_vec(),
            expanding: Vec::new(),
            has_contribution: false,
            needs: Vec::new(),
            checks: Vec::new(),
            fields: BTreeMap::new(),
            fallbacks: BTreeMap::new(),
            wakers: BTreeSet::new(),
            defers: BTreeSet::new(),
            nested: None,
        };
        for (index, need) in needs.items.iter().enumerate() {
            let selected = result.resolve(
                model,
                origin,
                &need.resolved,
                &[],
                None,
                &needs.item_type(index),
            );
            let selected = selected.map_err(|error| {
                result
                    .nested
                    .take()
                    .unwrap_or_else(|| diagnostic(&need.declared, error))
            })?;
            result.needs.push(selected);
        }
        Ok(result)
    }

    fn expand(
        &mut self,
        model: &'a Model<'a>,
        at: usize,
        source: &Type,
        binding: NeedsFor<'_>,
        members: &[usize],
    ) -> Result<Selection<'a>> {
        let key = check_expansion(source, &binding, &self.expanding)?;
        let needs = answer(model, self.answers, source, binding)?;
        self.expanding.push(key);
        let result = needs
            .items
            .iter()
            .enumerate()
            .map(|(index, need)| {
                self.resolve(
                    model,
                    at,
                    &need.resolved,
                    members,
                    None,
                    &needs.item_type(index),
                )
                .map_err(|error| diagnostic(&need.declared, error))
            })
            .collect::<Result<Vec<_>>>();
        self.expanding.pop();
        let mut result = result?;
        if needs.list {
            Ok(Selection::List(result))
        } else {
            Ok(result.remove(0))
        }
    }

    fn resolve(
        &mut self,
        model: &'a Model<'a>,
        at: usize,
        ty: &Type,
        members: &[usize],
        owner: Option<&Type>,
        expected: &NeedType,
    ) -> Result<Selection<'a>> {
        if list_type(ty) {
            let items = items(ty)?;
            let len = items.len();
            return Ok(Selection::List(
                items
                    .iter()
                    .enumerate()
                    .map(|(index, item)| {
                        self.resolve(model, at, item, members, None, &expected.list(index, len))
                    })
                    .collect::<Result<_>>()?,
            ));
        }
        let (word, args) = type_word(ty)?;
        match (word.as_str(), args.as_slice()) {
            ("FromPart", [owner, inner]) => {
                check_from_part(inner)?;
                part_spelling(model, owner)?;
                self.resolve(
                    model,
                    at,
                    inner,
                    members,
                    Some(owner),
                    &expected.arg("FromPart", 1, 2),
                )
            }
            ("Ref" | "Mut" | "WakerOf", [component_type]) => {
                let matched = component(model, at, component_type, owner)?;
                let kind = matched.node;
                let field = matched.component;
                let column = column(model, kind, field);
                let need = match word.as_str() {
                    "Ref" => "Ref",
                    "Mut" => "Mut",
                    _ => "WakerOf",
                };
                self.checks
                    .extend(matched.check(model, &expected.arg(need, 0, 1), component_type));
                if word == "WakerOf" {
                    self.wakers.insert(column);
                    return Ok(Selection::Waker(column));
                }
                let mode = if word == "Mut" {
                    Borrow::Exclusive
                } else {
                    Borrow::Shared
                };
                if mode == Borrow::Exclusive
                    && members.iter().any(|&member| !within(model, kind, member))
                {
                    return Err(Error::new_spanned(
                        ty,
                        "an Under member cannot borrow a component outside its subtree exclusively",
                    ));
                }
                if self
                    .fields
                    .get(&column)
                    .is_some_and(|&old| old == Borrow::Exclusive || mode == Borrow::Exclusive)
                {
                    let note = matched
                        .fallback_note(component_type)
                        .or_else(|| self.fallbacks.get(&column).cloned())
                        .map_or_else(String::new, |note| format!("; {note}"));
                    return Err(Error::new_spanned(
                        ty,
                        format!(
                            "overlapping borrow of `{}` on `{}`{note}",
                            spelling(component_type),
                            spelling(&model.nodes[kind].view.kind)
                        ),
                    ));
                }
                if let Some(note) = matched.fallback_note(component_type) {
                    self.fallbacks.insert(column, note);
                }
                self.fields.insert(column, mode);
                Ok(Selection::Component(column, mode))
            }
            ("Under", [anchor_type, inner]) => {
                let matched = component(model, at, anchor_type, None)?;
                let anchor = matched.node;
                self.checks
                    .extend(matched.check(model, &expected.arg("Under", 0, 2), anchor_type));
                let mut direct = Vec::new();
                let mut nested = Vec::new();
                subjects(model, inner, None, &mut direct, &mut nested)?;
                let subjects = if direct.is_empty() { nested } else { direct };
                if subjects.is_empty() {
                    return Err(Error::new_spanned(
                        ty,
                        "an Under member must be chosen by a component",
                    ));
                }
                let candidates = (0..model.nodes.len())
                    .filter(|&index| within(model, index, anchor))
                    .filter(|&index| {
                        subjects.iter().all(|(ty, owner)| {
                            model.nodes[index].components.iter().any(|component| {
                                spelling(component.ty) == *ty
                                    && owner.as_ref().is_none_or(|owner| {
                                        spelling(&model.composition.parts[component.owner])
                                            == *owner
                                    })
                            })
                        })
                    })
                    .collect::<Vec<_>>();
                let [member] = candidates.as_slice() else {
                    let names = candidates
                        .iter()
                        .map(|&index| spelling(&model.nodes[index].view.kind))
                        .collect::<Vec<_>>()
                        .join(", ");
                    return Err(Error::new_spanned(
                        ty,
                        format!(
                            "Under requires one member kind under `{}` carrying all of its component needs; found {}{}",
                            spelling(anchor_type),
                            candidates.len(),
                            if names.is_empty() {
                                String::new()
                            } else {
                                format!(" ({names})")
                            }
                        ),
                    ));
                };
                let mut nested = members.to_vec();
                nested.push(*member);
                let need = self.resolve(
                    model,
                    *member,
                    inner,
                    &nested,
                    None,
                    &expected.arg("Under", 1, 2),
                )?;
                check_scope(model, ty, members, anchor, &need)?;
                Ok(Selection::Under {
                    anchor,
                    member: *member,
                    need: Box::new(need),
                })
            }
            ("At", [target_type, inner]) => {
                let (target, selector) = locator(model, target_type)?;
                let need = self.resolve(
                    model,
                    target,
                    inner,
                    members,
                    None,
                    &expected.arg("At", 1, 2),
                )?;
                check_scope(model, ty, members, target, &need)?;
                Ok(Selection::At {
                    target,
                    selector,
                    need: Box::new(need),
                })
            }
            ("List0", []) => Ok(Selection::List(Vec::new())),
            ("Cap", [capability]) => {
                let need = self.expand(model, at, capability, NeedsFor::Capability, members)?;
                Ok(Selection::Capability {
                    ty: capability.to_token_stream(),
                    need: Box::new(need),
                })
            }
            ("PartNeeds", [family, composition, part]) => {
                let declared = contribution::find(model, family, composition, part)?;
                match declared.registered {
                    Some(registered) => {
                        if self.has_contribution {
                            return Err(Error::new_spanned(
                                ty,
                                "one loan can take only one contribution; lend the contributions in separate short branches",
                            ));
                        }
                        self.has_contribution = true;
                        let need = self.expand(
                            model,
                            at,
                            &registered,
                            NeedsFor::Contribute {
                                family,
                                declared: Some(expected),
                            },
                            members,
                        )?;
                        Ok(Selection::Contribution {
                            family: display_spelling(&spelling(family)).into(),
                            part: display_spelling(&spelling(part)).into(),
                            need: Box::new(need),
                        })
                    }
                    None => Ok(Selection::EmptyContribution(expected.empty_contribution(
                        ty,
                        family,
                        part,
                        &declared.families,
                    ))),
                }
            }
            ("EachChild" | "SequentialNeeds" | "Fire", _) => Err(Error::new_spanned(
                ty,
                format!(
                    "{}, outside Under, FromPart, and directly nested List!s",
                    sole_branch_message(&word),
                ),
            )),
            ("OwnKey", [key])
                if model.nodes[at]
                    .view
                    .child
                    .as_ref()
                    .is_some_and(|child| child.key.is_some()) =>
            {
                Ok(Selection::Key(at, key.to_token_stream()))
            }
            ("OwnAddress", []) => Ok(Selection::Address(at)),
            ("OwnAddress", [address]) => {
                if type_word(address).is_ok_and(|(word, args)| {
                    match (word.as_str(), args.as_slice()) {
                        ("PosAddress", []) => true,
                        ("KeyAddress", [root, kind]) => {
                            model.composition.is_root(root)
                                && spelling(&model.composition.share_kind((*kind).clone()))
                                    == spelling(&model.nodes[at].view.kind)
                        }
                        _ => false,
                    }
                }) {
                    Ok(Selection::Address(at))
                } else {
                    Err(Error::new_spanned(
                        ty,
                        "OwnAddress must match the selected node kind",
                    ))
                }
            }
            ("Defer", [point]) => {
                let spelling = spelling(point);
                if self.firing.contains(&spelling) {
                    return Err(Error::new_spanned(
                        ty,
                        format!("reaction cycle fires `{spelling}` again"),
                    ));
                }
                let runner = match branches::defer(model, self.answers, at, point, &self.firing) {
                    Ok(runner) => runner,
                    Err(error) => {
                        self.nested = Some(error);
                        return Err(Error::new_spanned(ty, "in the reactions this need defers"));
                    }
                };
                if runner.is_none() {
                    self.checks
                        .push(branches::no_reactions(model, at, &point.to_token_stream()));
                }
                self.defers.insert(at);
                Ok(Selection::Defer {
                    kind: at,
                    point: point.to_token_stream(),
                    runner,
                })
            }
            ("Clock", [clock]) => Ok(Selection::Clock(clock.to_token_stream())),
            ("Wakes", [priority]) => Ok(Selection::Wakes(priority.to_token_stream())),
            ("Requests", [target]) => request_kind(model, target)
                .map(Selection::Requests)
                .ok_or_else(|| {
                    Error::new_spanned(
                        ty,
                        "Requests needs NodeRequest<Root, Kind> for a declared node kind",
                    )
                }),
            _ => Err(Error::new_spanned(
                ty,
                format!(
                    "need `{}` cannot be selected by the tree projection",
                    spelling(ty)
                ),
            )),
        }
    }
}

fn check_scope(
    model: &Model<'_>,
    ty: &Type,
    members: &[usize],
    point: usize,
    need: &Selection<'_>,
) -> Result<()> {
    if need.is_exclusive() && members.iter().any(|&member| !within(model, point, member)) {
        return Err(Error::new_spanned(
            ty,
            "an exclusive tree need cannot change scope outside its Under member",
        ));
    }
    Ok(())
}

pub(super) fn list_type(ty: &Type) -> bool {
    matches!(ty, Type::Macro(mac) if mac.mac.path.segments.last().is_some_and(|name| name.ident == "List"))
}

type Subject = (String, Option<String>);

fn subjects(
    model: &Model<'_>,
    ty: &Type,
    owner: Option<&Type>,
    direct: &mut Vec<Subject>,
    nested: &mut Vec<Subject>,
) -> Result<()> {
    if list_type(ty) {
        for item in items(ty)? {
            subjects(model, &item, owner, direct, nested)?;
        }
        return Ok(());
    }
    let (word, args) = type_word(ty)?;
    match (word.as_str(), args.as_slice()) {
        ("Mut" | "Ref" | "WakerOf", [component]) => {
            direct.push((spelling(component), owner.map(spelling)));
        }
        ("Under" | "At", [component, _]) => {
            nested.push((spelling(component), owner.map(spelling)));
        }
        ("FromPart", [owner, inner]) => {
            check_from_part(inner)?;
            part_spelling(model, owner)?;
            subjects(model, inner, Some(owner), direct, nested)?;
        }
        _ => {}
    }
    Ok(())
}

pub(super) fn within(model: &Model<'_>, kind: usize, ancestor: usize) -> bool {
    model.chain(kind).any(|node| node == ancestor)
}

fn column(model: &Model<'_>, kind: usize, field: &Component<'_>) -> Column {
    let slot = model.nodes[kind]
        .components
        .iter()
        .position(|component| component.field == field.field)
        .expect("selected component belongs to its node kind");
    Column { kind, slot }
}
