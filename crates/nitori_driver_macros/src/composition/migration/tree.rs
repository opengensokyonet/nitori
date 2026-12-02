//! Reuse the tree planner for the existing named rows of a concrete legacy layout.

use std::collections::HashSet;

use proc_macro2::TokenStream;
use quote::quote;
use syn::{
    Error, Ident, Path, Result, Token, Type, braced,
    parse::{Parse, ParseStream, Parser},
    token,
};

use super::super::{
    Answers, Composition, Model, NeedsFor, advanced, answer,
    declarations::{KindItems, ReactsTo, Shares, at, bracket_list, kw, spelling},
    group,
    needs::Needs,
    parse_answers,
};

mod syntax {
    syn::custom_keyword!(tree);
    syn::custom_keyword!(call);
    syn::custom_keyword!(layout);
    syn::custom_keyword!(fields);
}

struct Field {
    name: Ident,
    ty: Type,
}

impl Parse for Field {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        let name = input.parse()?;
        input.parse::<Token![:]>()?;
        let ty = input.parse()?;
        Ok(Self { name, ty })
    }
}

enum Inputs {
    Inline(Type),
    Call(Type),
}

struct Layout {
    composition: Composition,
    fields: Vec<KindItems<KindItems<Field>>>,
    reactions: Vec<KindItems<KindItems<ReactsTo>>>,
    origin: Type,
    plan: Type,
    inputs: Inputs,
}

impl Parse for Layout {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        let plan = syn::parse2(group(input)?)?;
        input.parse::<kw::on>()?;
        let origin = syn::parse2(group(input)?)?;
        let inputs = if input.peek(syntax::call) {
            input.parse::<syntax::call>()?;
            Inputs::Call(syn::parse2(group(input)?)?)
        } else {
            input.parse::<kw::needs>()?;
            Inputs::Inline(syn::parse2(group(input)?)?)
        };
        input.parse::<Token![;]>()?;
        input.parse::<syntax::layout>()?;
        let layout;
        braced!(layout in input);
        let composition = layout.parse()?;
        input.parse::<syntax::fields>()?;
        let fields = bracket_list(input)?;
        input.parse::<Token![;]>()?;
        let reactions = if input.peek(kw::reactions) {
            input.parse::<kw::reactions>()?;
            let reactions = bracket_list(input)?;
            input.parse::<Token![;]>()?;
            reactions
        } else {
            Vec::new()
        };
        Ok(Self {
            composition,
            fields,
            reactions,
            origin,
            plan,
            inputs,
        })
    }
}

impl Layout {
    fn check_rows<T>(&self, rows: &[KindItems<KindItems<T>>]) -> Result<()> {
        for owner in rows {
            if !self
                .composition
                .parts
                .iter()
                .any(|part| spelling(part) == spelling(&owner.kind))
            {
                return Err(Error::new_spanned(
                    &owner.kind,
                    "legacy metadata names an unknown part",
                ));
            }
            for row in &owner.items {
                self.kind_index(&row.kind)?;
            }
        }
        Ok(())
    }

    fn kind_index(&self, kind: &Type) -> Result<usize> {
        self.composition
            .views
            .iter()
            .position(|view| spelling(&view.kind) == spelling(kind))
            .ok_or_else(|| Error::new_spanned(kind, "legacy metadata names a kind without a view"))
    }

    fn shares(&self) -> Result<Vec<Shares>> {
        self.check_rows(&self.fields)?;
        self.check_rows(&self.reactions)?;
        let mut fields_seen = HashSet::new();
        self.composition
            .parts
            .iter()
            .map(|part| {
                let mut shares = Shares::default();
                for row in at(&self.fields, part) {
                    for field in &row.items {
                        if !fields_seen.insert((spelling(&row.kind), field.name.to_string())) {
                            return Err(Error::new_spanned(
                                &field.name,
                                "legacy field is declared twice on this kind",
                            ));
                        }
                    }
                    shares.components.push(KindItems {
                        kind: row.kind.clone(),
                        items: row.items.iter().map(|field| field.ty.clone()).collect(),
                    });
                }
                shares.reactions = at(&self.reactions, part)
                    .into_iter()
                    .map(|row| KindItems {
                        kind: row.kind.clone(),
                        items: row
                            .items
                            .iter()
                            .map(|entry| ReactsTo {
                                point: entry.point.clone(),
                                reaction: entry.reaction.clone(),
                            })
                            .collect(),
                    })
                    .collect();
                Ok(shares)
            })
            .collect()
    }

    fn model<'a>(&'a self, shares: &'a [Shares]) -> Result<Model<'a>> {
        let mut model = Model::new(&self.composition, shares)?;
        model.legacy = true;
        for node in &mut model.nodes {
            let fields = self
                .composition
                .parts
                .iter()
                .flat_map(|part| at(&self.fields, part))
                .filter(|row| spelling(&row.kind) == spelling(&node.view.kind))
                .flat_map(|row| &row.items);
            for (component, field) in node.components.iter_mut().zip(fields) {
                component.field = field.name.clone();
            }
        }
        Ok(model)
    }
}

pub(super) fn lend(input: TokenStream) -> Result<TokenStream> {
    fn parse(input: ParseStream<'_>) -> Result<TokenStream> {
        input.parse::<syntax::tree>()?;
        let header;
        braced!(header in input);
        let header: TokenStream = header.parse()?;
        let layout: Layout = syn::parse2(header.clone())?;
        let (paths, tokens) = if input.peek(token::Bracket) {
            (bracket_list::<Path>(input)?, group(input)?)
        } else {
            (Vec::new(), TokenStream::new())
        };
        let declarations = parse_answers(tokens.clone())?;
        if paths.len() != declarations.len() {
            return Err(input.error("callback returned the wrong number of legacy declarations"));
        }
        let answers = Answers::from_declarations(&paths, declarations);
        let shares = layout.shares()?;
        let model = layout.model(&shares)?;
        let origin = layout.kind_index(&layout.origin)?;
        let generated = binding(&layout, &model, &answers, origin);
        if let Some(next) = answers.requested.into_inner() {
            return Ok(quote! {
                ::nitori_driver::__collect_declarations! {
                    [::nitori_driver::__migration_lend] [tree { #header } [#(#paths,)* #next]] [#tokens];
                    [#next]
                }
            });
        }
        generated
    }
    parse.parse2(input)
}

fn binding(
    layout: &Layout,
    model: &Model<'_>,
    answers: &Answers,
    origin: usize,
) -> Result<TokenStream> {
    let q = &layout.composition.name;
    let kind = &layout.origin;
    let plan = &layout.plan;
    let (needs, base) = match &layout.inputs {
        Inputs::Inline(ty) => (Needs::parse(ty, Type::clone)?, quote!(#ty)),
        Inputs::Call(ty) => (
            answer(model, answers, ty, NeedsFor::Call(kind))?,
            quote!(<#ty as ::nitori_driver::call::CallKind<#q, #kind>>::Needs),
        ),
    };
    advanced::binding(model, answers, origin, &needs, &base, &quote!(#plan))
}
