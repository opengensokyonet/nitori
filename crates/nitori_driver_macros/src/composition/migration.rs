//! Match exported needs against the named fields of a migrating composition.

mod tree;

use proc_macro2::{Span, TokenStream};
use quote::{format_ident, quote};
use syn::{
    Error, Expr, Ident, ItemImpl, Result, Token, Type, bracketed,
    parse::{Parse, ParseStream},
};

use super::{
    Exported, NeedDeclaration,
    declarations::{KindItems, bracket_list, callback_path, spelling},
    group,
    needs::{diagnostic, items, type_word},
    parse_answers,
    substitution::Substitution,
};

pub(crate) fn export_shares(item: ItemImpl) -> Result<TokenStream> {
    let shares = item.items.iter().find_map(|member| match member {
        syn::ImplItem::Type(member) if member.ident == "Shares" => Some(&member.ty),
        _ => None,
    });
    let Some(shares) = shares else {
        return Err(Error::new_spanned(&item, "expected a Shares declaration"));
    };
    let path = callback_path(&item.self_ty, "migration_shares")?;
    let name = &path
        .segments
        .last()
        .expect("callback_path supplies a name")
        .ident;
    let receiver = &item.self_ty;
    let parameters = &item.generics.params;
    Ok(quote! {
        #item

        /// Migration compatibility. Remove at the end of phase 3.
        #[doc(hidden)]
        #[macro_export]
        macro_rules! #name {
            ([$($next:tt)+] [$($state:tt)*]) => {
                $($next)+! { $($state)* [[#parameters] [#receiver] #shares] }
            };
        }
    })
}

struct Request {
    chain: Vec<Type>,
    view: Expr,
    apply: Expr,
    new_key: Option<Expr>,
    owners: Vec<KindItems<KindItems<Ident>>>,
    substitutions: Vec<TypeBinding>,
    needs: DeclaredNeeds,
    shares: Vec<Exported<Type>>,
}

enum DeclaredNeeds {
    Inline(Type),
    Exported {
        consumer: Type,
        answer: Box<Exported<NeedDeclaration>>,
    },
}

struct TypeBinding {
    parameter: Ident,
    value: Type,
}

impl Parse for TypeBinding {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        let parameter = input.parse()?;
        input.parse::<Token![=]>()?;
        Ok(Self {
            parameter,
            value: input.parse()?,
        })
    }
}

impl Parse for Request {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        let chain = bracket_list(input)?;
        let view = syn::parse2(group(input)?)?;
        let apply = syn::parse2(group(input)?)?;
        let key = group(input)?;
        let new_key = (!key.is_empty()).then(|| syn::parse2(key)).transpose()?;
        let owners = bracket_list(input)?;
        let substitutions = bracket_list(input)?;
        let consumer = group(input)?;
        let answers;
        bracketed!(answers in input);
        let declaration = group(&answers)?;
        let needs = if consumer.is_empty() {
            DeclaredNeeds::Inline(syn::parse2(declaration)?)
        } else {
            DeclaredNeeds::Exported {
                consumer: syn::parse2(consumer)?,
                answer: Box::new(syn::parse2(declaration)?),
            }
        };
        let shares = parse_answers(answers.parse()?)?;
        Ok(Self {
            chain,
            view,
            apply,
            new_key,
            owners,
            substitutions,
            needs,
            shares,
        })
    }
}

struct Field<'a> {
    ty: Type,
    name: &'a Ident,
    depth: usize,
    owner: &'a Type,
}

impl Request {
    fn apply_substitutions<'a>(&'a self, substitute: &mut Substitution<'a>) {
        for TypeBinding { parameter, value } in &self.substitutions {
            substitute.set_type(parameter.clone(), value);
        }
    }

    fn fields(&self) -> Result<Vec<Field<'_>>> {
        if self.owners.len() != self.shares.len() {
            return Err(Error::new_spanned(
                &self.view,
                "each part must export its shares",
            ));
        }
        let mut fields = Vec::new();
        for (owner, exported) in self.owners.iter().zip(&self.shares) {
            let mut substitute =
                Substitution::for_receiver(&exported.parameters, &exported.receiver, &owner.kind);
            self.apply_substitutions(&mut substitute);
            for share in items(&exported.declaration)? {
                let (word, args) = type_word(&share)?;
                let ("Share", [kind, row, ..]) = (word.as_str(), args.as_slice()) else {
                    return Err(Error::new_spanned(share, "expected Share<Kind, Data, …>"));
                };
                let kind = spelling(&substitute.resolve(kind));
                let Some(depth) = self.chain.iter().position(|node| spelling(node) == kind) else {
                    continue;
                };
                let Some(slots) = owner.items.iter().find(|row| spelling(&row.kind) == kind) else {
                    continue;
                };
                let components = component_types(row)?;
                if slots.items.len() > components.len() {
                    return Err(Error::new_spanned(
                        row,
                        "too many named fields for the component row",
                    ));
                }
                fields.extend(components.iter().zip(&slots.items).map(|(ty, name)| Field {
                    ty: substitute.resolve(ty),
                    name,
                    depth,
                    owner: &owner.kind,
                }));
            }
        }
        Ok(fields)
    }
}

// A grouped constructor's components need an explicit plan. The individually
// declared prefix of a constructor row still has a known field order.
fn component_types(row: &Type) -> Result<Vec<Type>> {
    if let Ok((word, args)) = type_word(row)
        && let ("Constructors", [entries]) = (word.as_str(), args.as_slice())
    {
        let mut components = Vec::new();
        for entry in items(entries)? {
            let (word, args) = type_word(&entry)?;
            if let ("One", [component]) = (word.as_str(), args.as_slice()) {
                components.push((*component).clone());
            } else {
                break;
            }
        }
        Ok(components)
    } else {
        items(row)
    }
}

fn select<'a>(
    fields: &'a [Field<'a>],
    required: &Type,
    owner: Option<&Type>,
) -> Result<&'a Field<'a>> {
    let wanted = spelling(required);
    let owner = owner.map(spelling);
    let visible = fields
        .iter()
        .filter(|field| {
            owner
                .as_ref()
                .is_none_or(|owner| spelling(field.owner) == *owner)
        })
        .collect::<Vec<_>>();
    let candidates = visible
        .iter()
        .copied()
        .filter(|field| spelling(&field.ty) == wanted)
        .collect::<Vec<_>>();
    match candidates.as_slice() {
        [field] => Ok(field),
        [] => {
            let mut registered = visible
                .iter()
                .map(|field| spelling(&field.ty))
                .collect::<Vec<_>>();
            registered.sort();
            registered.dedup();
            let available = if registered.is_empty() {
                String::from("no components are registered on the visible chain")
            } else {
                format!(
                    "visible registered spellings: `{}`",
                    registered.join("`, `")
                )
            };
            Err(Error::new_spanned(
                required,
                format!("no visible component matches `{wanted}`; {available}"),
            ))
        }
        _ => {
            let owners = candidates
                .iter()
                .map(|field| spelling(field.owner))
                .collect::<Vec<_>>()
                .join(", ");
            Err(Error::new_spanned(
                required,
                format!(
                    "ambiguous component `{wanted}` from {owners}; qualify the need with FromPart<Part, …>"
                ),
            ))
        }
    }
}

fn value(
    need: &Type,
    request: &Request,
    fields: &[Field<'_>],
    view: &Ident,
    owner: Option<&Type>,
) -> Result<TokenStream> {
    let (word, args) = type_word(need)?;
    let value = match (word.as_str(), args.as_slice()) {
        ("FromPart", [part, inner]) if owner.is_none() => {
            return value(inner, request, fields, view, Some(part));
        }
        ("OwnKey", [_]) if owner.is_none() => request.new_key.as_ref().map_or_else(
            || quote!(::core::clone::Clone::clone(&#view.key)),
            |key| quote!(::core::clone::Clone::clone(#key)),
        ),
        ("Clock", [_]) if owner.is_none() => quote!(#view.clock),
        ("Wakes", [_]) if owner.is_none() => quote!(#view.wakes),
        ("Mut" | "Ref" | "WakerOf", [required]) => {
            let field = select(fields, required, owner)?;
            let parent = std::iter::repeat_n(format_ident!("parent"), field.depth);
            let name = field.name;
            let source = quote!(#view.#(#parent.)*);
            match word.as_str() {
                "Mut" => quote!(&mut *#source #name),
                "Ref" => quote!(&*#source #name),
                _ => quote!(#source wakers.#name),
            }
        }
        _ => {
            return Err(Error::new_spanned(
                need,
                "this need requires an explicit plan",
            ));
        }
    };
    Ok(value)
}

pub(crate) fn lend(input: TokenStream) -> Result<TokenStream> {
    if matches!(input.clone().into_iter().next(), Some(proc_macro2::TokenTree::Ident(word)) if word == "tree")
    {
        return tree::lend(input);
    }
    let request: Request = syn::parse2(input)?;
    let fields = request.fields()?;
    let view = Ident::new("__migration_view", Span::mixed_site());
    let (declared, mut substitute) = match &request.needs {
        DeclaredNeeds::Inline(ty) => (ty, Substitution::default()),
        DeclaredNeeds::Exported { consumer, answer } => (
            &answer.declaration.needs,
            Substitution::for_receiver(&answer.parameters, &answer.receiver, consumer),
        ),
    };
    request.apply_substitutions(&mut substitute);
    let values = items(declared)?
        .iter()
        .map(|need| {
            let resolved = substitute.resolve(need);
            value(&resolved, &request, &fields, &view, None)
                .map_err(|error| diagnostic(need, error))
        })
        .collect::<Result<Vec<_>>>()?;
    let source = &request.view;
    let apply = &request.apply;
    let view = quote! {
        #[allow(unused_mut, reason = "the selected needs determine the borrow modes")]
        let mut #view = #source;
    };
    Ok(quote!({
        #view
        (#apply)(::nitori_driver::need::LoanValues::into_view(
            ::nitori_driver::nitori_hetero::list![#(#values),*]
        ))
    }))
}
