//! Callbacks export the original tokens without resolving Rust names.

use proc_macro2::TokenStream;
use quote::{ToTokens, format_ident, quote};
use syn::{
    Error, GenericArgument, GenericParam, Generics, Ident, ImplItem, ImplItemType, ItemImpl, Path,
    PathArguments, Result, Token, Type, braced, bracketed,
    parse::{Parse, ParseStream},
    punctuated::Punctuated,
    visit_mut::VisitMut,
};

use super::reaction::ReactsTo;
use super::substitution::{Substitution, head_parameters, parameter_name};

pub(super) mod kw {
    syn::custom_keyword!(components);
    syn::custom_keyword!(constructors);
    syn::custom_keyword!(contributions);
    syn::custom_keyword!(scoped);
    syn::custom_keyword!(locators);
    syn::custom_keyword!(on);
    syn::custom_keyword!(needs);
    syn::custom_keyword!(parts);
    syn::custom_keyword!(calls);
    syn::custom_keyword!(reactions);
    syn::custom_keyword!(views);
    syn::custom_keyword!(under);
    syn::custom_keyword!(key);
    syn::custom_keyword!(handlers);
    syn::custom_keyword!(operations);
    syn::custom_keyword!(budget);
    syn::custom_keyword!(service);
    syn::custom_keyword!(check_points);
}

pub(super) fn bracket_list<T: Parse>(input: ParseStream<'_>) -> Result<Vec<T>> {
    let list;
    bracketed!(list in input);
    Ok(Punctuated::<T, Token![,]>::parse_terminated(&list)?
        .into_iter()
        .collect())
}

pub(super) fn spelling(ty: &Type) -> String {
    ty.to_token_stream().to_string()
}

/// Whether `spelling` names something through `$crate`, which every crate's
/// macros spell alike: equal spellings may then name different types.
pub(super) fn spells_crate(spelling: &str) -> bool {
    spelling.contains("$crate")
}

pub(super) fn display_spelling(spelling: &str) -> String {
    spelling
        .replace(" ::", "::")
        .replace(":: ", "::")
        .replace(" <", "<")
        .replace("< ", "<")
        .replace(" >", ">")
        .replace(" ,", ",")
}

/// Normalize punctuation that cannot change which Rust type a registration names.
pub(super) fn registration_spelling(ty: &Type) -> String {
    use syn::visit_mut::{self, VisitMut};

    struct Normalize;
    impl VisitMut for Normalize {
        fn visit_type_mut(&mut self, ty: &mut Type) {
            visit_mut::visit_type_mut(self, ty);
            if let Type::Paren(paren) = ty {
                *ty = (*paren.elem).clone();
            }
        }

        fn visit_angle_bracketed_generic_arguments_mut(
            &mut self,
            arguments: &mut syn::AngleBracketedGenericArguments,
        ) {
            visit_mut::visit_angle_bracketed_generic_arguments_mut(self, arguments);
            arguments.args.pop_punct();
        }
    }

    let mut ty = ty.clone();
    Normalize.visit_type_mut(&mut ty);
    spelling(&ty)
}

pub(super) fn type_path(ty: &Type) -> Result<&Path> {
    match ty {
        Type::Path(path) if path.qself.is_none() => Ok(&path.path),
        Type::Group(group) => type_path(&group.elem),
        _ => Err(Error::new_spanned(ty, "expected a named type")),
    }
}

pub(super) fn callback_path(ty: &Type, role: &str) -> Result<Path> {
    let mut path = type_path(ty)?.clone();
    let Some(last) = path.segments.last_mut() else {
        return Err(Error::new_spanned(
            ty,
            "expected a type name for the declaration callback",
        ));
    };
    last.ident = format_ident!("__nitori_{role}_{}", last.ident);
    last.arguments = PathArguments::None;
    if path
        .segments
        .iter()
        .any(|segment| !segment.arguments.is_empty())
    {
        return Err(Error::new_spanned(
            ty,
            "a declaration callback path cannot have generic qualifiers",
        ));
    }
    Ok(path)
}

fn callback(name: &Ident, export: bool, value: TokenStream) -> TokenStream {
    let suffix = crate::mix(crate::fnv1a(&crate::place("", name)));
    let internal = format_ident!("{name}_{suffix:016x}");
    let (export_attribute, visibility) = if export {
        (quote!(#[macro_export]), quote!(pub))
    } else {
        (TokenStream::new(), quote!(pub(crate)))
    };
    // The alias is unique within its module. Rust diagnoses competing impls
    // of the same role for one type head at their two alias declarations.
    quote! {
        #export_attribute
        #[doc(hidden)]
        #[allow(unused_macros, reason = "a composition may use only some of the exported declarations")]
        #[allow(clippy::crate_in_macro_def, reason = "the callback forwards declaration tokens to the composition")]
        macro_rules! #internal {
            ([$($next:tt)+] [$($state:tt)*]) => {
                $($next)+! { $($state)* [#value] }
            };
        }

        #[doc(hidden)]
        #[allow(unused_imports, reason = "a composition may use only some of the exported declarations")]
        #visibility use #internal as #name;
    }
}

pub(crate) fn export_needs(attr: TokenStream, item: ItemImpl) -> Result<TokenStream> {
    let export = if attr.is_empty() {
        false
    } else {
        let flag: Ident = syn::parse2(attr)?;
        if flag != "export" {
            return Err(Error::new_spanned(flag, "expected `export`"));
        }
        true
    };
    let Some((_, implemented, _)) = &item.trait_ else {
        return Err(Error::new_spanned(
            &item,
            "expected a trait impl that declares Needs",
        ));
    };
    let role = &implemented
        .segments
        .last()
        .expect("a trait path has a name")
        .ident;
    let assoc = match role.to_string().as_str() {
        "Build" => "BuildNeeds",
        "CallKind" | "Component" | "Reaction" | "HandleRequest" | "Capability" | "Contribute" => {
            "Needs"
        }
        _ => {
            return Err(Error::new_spanned(
                implemented,
                "unsupported trait for export_needs",
            ));
        }
    };
    let declared_needs = item.items.iter().find_map(|member| match member {
        ImplItem::Type(member) if member.ident == assoc => Some(member.ty.clone()),
        _ => None,
    });
    let needs = match declared_needs.as_ref().map(ToTokens::to_token_stream) {
        Some(needs) => needs,
        None if role == "Build" || role == "Component" => {
            quote!(::nitori_driver::nitori_hetero::List![])
        }
        None => {
            return Err(Error::new_spanned(
                implemented,
                format!("declare `type {assoc}`"),
            ));
        }
    };
    let receiver = &item.self_ty;
    let params = &item.generics.params;
    let trait_arguments = match &implemented.segments.last().unwrap().arguments {
        PathArguments::AngleBracketed(arguments) => arguments
            .args
            .iter()
            .filter_map(|arg| match arg {
                GenericArgument::Type(ty) => Some(ty.clone()),
                _ => None,
            })
            .collect::<Vec<_>>(),
        _ => Vec::new(),
    };
    let head = head_parameters(params, receiver, &trait_arguments).collect::<Vec<_>>();
    let mut substitution = Substitution::with_self(receiver);
    let mut generics = item.generics.clone();
    let mut implemented = implemented.clone();
    substitution.visit_generics_mut(&mut generics);
    substitution.visit_path_mut(&mut implemented);
    // The alias spells the needs themselves when it can, so a composition can
    // write the needs as a concrete type in its own signatures instead of
    // projecting them from the part's impl. Otherwise the alias is the projection.
    let spelled =
        declared_needs.and_then(|declared| spell(&generics, &head, &mut substitution, declared));
    let form = match &spelled {
        Some(spelled) => {
            let used = spelled
                .used
                .iter()
                .map(|&index| proc_macro2::Literal::usize_unsuffixed(index));
            quote!(direct #(#used)*)
        }
        None => quote!(projected),
    };
    let declaration = quote!([#(#head),*] [#receiver] [#(#trait_arguments),*] [#form] #needs);
    let callback = callback_path(&item.self_ty, &role.to_string())?;
    let name = &callback
        .segments
        .last()
        .expect("callback_path supplies a name")
        .ident;
    let visibility = if export {
        quote!(pub)
    } else {
        quote!(pub(crate))
    };
    let assoc = format_ident!("{assoc}");
    let (all_generics, _, bounds) = generics.split_for_impl();
    let mut needs_type = match &spelled {
        Some(spelled) => {
            let needs = &spelled.needs;
            quote!(#needs)
        }
        None => quote!(<#receiver as #implemented>::#assoc),
    };
    let mut projection = TokenStream::new();
    let alias_generics = if let Some(spelled) = &spelled {
        let (generics, _, bounds) = spelled.generics.split_for_impl();
        quote!(#generics #bounds)
    } else if head.len() < params.len() {
        // The original bounds determine parameters that occur only in the
        // where clause. The caller only supplies the parameters in the head.
        let helper = format_ident!("{name}_Projection");
        let exposed = Generics {
            params: head
                .iter()
                .map(|parameter| -> GenericParam {
                    match *parameter {
                        GenericParam::Type(parameter) => {
                            let name = &parameter.ident;
                            syn::parse_quote!(#name: ?Sized)
                        }
                        GenericParam::Lifetime(parameter) => {
                            let lifetime = &parameter.lifetime;
                            syn::parse_quote!(#lifetime)
                        }
                        GenericParam::Const(parameter) => {
                            let name = &parameter.ident;
                            let ty = &parameter.ty;
                            syn::parse_quote!(const #name: #ty)
                        }
                    }
                })
                .collect(),
            ..Generics::default()
        };
        let (head_generics, head_arguments, _) = exposed.split_for_impl();
        projection = quote! {
            #[doc(hidden)]
            #[allow(non_camel_case_types)]
            #visibility trait #helper #head_generics {
                type Needs;
            }
            impl #all_generics #helper #head_arguments for () #bounds {
                type Needs = #needs_type;
            }
        };
        needs_type = quote!(<() as #helper #head_arguments>::Needs);
        quote!(#head_generics)
    } else {
        quote!(#all_generics #bounds)
    };
    let callback = self::callback(name, export, declaration);
    // A re-export of this name carries the type alias and the callback in
    // separate namespaces. Only the crate-root macro needs a unique suffix.
    Ok(quote! {
        #item
        #projection
        #[doc(hidden)]
        #[allow(non_camel_case_types, type_alias_bounds, dead_code)]
        #visibility type #name #alias_generics = #needs_type;
        #callback
    })
}

/// The needs of an impl written out as a type alias body.
struct Spelled {
    needs: Type,
    /// The alias's parameters: the head parameters that the needs mention.
    generics: Generics,
    /// The positions of those parameters among the head parameters.
    used: Vec<usize>,
}

/// Spell `needs` as an alias over the head parameters that it mentions.
///
/// A type alias may not leave a parameter unused, and a parameter that is not
/// in the head is not supplied by a registration. So the needs may only
/// mention head parameters, and every bound that involves a parameter the alias
/// keeps may only involve other parameters the alias keeps. `None` when the
/// needs cannot be spelled that way.
fn spell(
    generics: &Generics,
    head: &[&GenericParam],
    substitution: &mut Substitution<'_>,
    mut needs: Type,
) -> Option<Spelled> {
    // `Self::Assoc` names an associated type of the trait the impl implements.
    // The substitution would turn it into `<Receiver>::Assoc`, which is
    // ambiguous outside the impl.
    if mentions_self_path(&needs.to_token_stream()) {
        return None;
    }
    substitution.visit_type_mut(&mut needs);
    let needs = &needs;
    let tokens = needs.to_token_stream();
    // `Self` that the substitution did not reach, as inside another macro, has
    // no meaning in an alias.
    if mentions_ident(&tokens, "Self") {
        return None;
    }
    let is_head = |parameter: &GenericParam| {
        head.iter()
            .any(|head| parameter_name(head) == parameter_name(parameter))
    };
    let kept = |parameter: &GenericParam| is_head(parameter) && mentions(&tokens, parameter);
    if generics
        .params
        .iter()
        .any(|parameter| !is_head(parameter) && mentions(&tokens, parameter))
    {
        return None;
    }
    let (kept_params, dropped): (Vec<_>, Vec<_>) = generics.params.iter().partition(|p| kept(p));
    let involves = |tokens: &TokenStream| -> (bool, bool) {
        (
            kept_params.iter().any(|p| mentions(tokens, p)),
            dropped.iter().any(|p| mentions(tokens, p)),
        )
    };
    let mut alias = Generics::default();
    for parameter in &kept_params {
        let (_, drops) = involves(&bounds_tokens(parameter));
        if drops {
            return None;
        }
        alias.params.push((*parameter).clone());
    }
    if let Some(clause) = &generics.where_clause {
        let mut kept_clause = syn::WhereClause {
            where_token: clause.where_token,
            predicates: Punctuated::new(),
        };
        for predicate in &clause.predicates {
            match involves(&predicate.to_token_stream()) {
                (true, true) => {
                    // A bound on a compound type cannot name an associated
                    // type of a parameter, so the alias can do without it.
                    // A bound on a parameter itself might, so give up.
                    let subject = match predicate {
                        syn::WherePredicate::Type(predicate) => {
                            Some(predicate.bounded_ty.to_token_stream())
                        }
                        _ => None,
                    };
                    if subject.is_some_and(|subject| involves(&subject) == (true, false)) {
                        return None;
                    }
                }
                (true, false) => kept_clause.predicates.push(predicate.clone()),
                (false, _) => {}
            }
        }
        alias.where_clause = Some(kept_clause);
    }
    let used = head
        .iter()
        .enumerate()
        .filter(|(_, parameter)| kept(parameter))
        .map(|(index, _)| index)
        .collect();
    Some(Spelled {
        needs: needs.clone(),
        generics: alias,
        used,
    })
}

/// Whether `tokens` contain a path that starts with `Self` and goes on, as
/// `Self::Assoc` or `<Self>::Assoc`.
fn mentions_self_path(tokens: &TokenStream) -> bool {
    use proc_macro2::TokenTree;
    let tokens = tokens.clone().into_iter().collect::<Vec<_>>();
    let punct = |token: Option<&TokenTree>, c: char| matches!(token, Some(TokenTree::Punct(p)) if p.as_char() == c);
    tokens.iter().enumerate().any(|(index, token)| match token {
        TokenTree::Group(group) => mentions_self_path(&group.stream()),
        TokenTree::Ident(ident) if *ident == "Self" => {
            let after = tokens.get(index + 1);
            let leads_path = !(index > 0 && punct(tokens.get(index - 1), ':'));
            leads_path
                && (punct(after, ':')
                    || (punct(after, '>')
                        && punct(tokens.get(index + 2), ':')
                        && index > 0
                        && punct(tokens.get(index - 1), '<')))
        }
        _ => false,
    })
}

fn mentions_ident(tokens: &TokenStream, name: &str) -> bool {
    tokens.clone().into_iter().any(|token| match token {
        proc_macro2::TokenTree::Ident(ident) => ident == name,
        proc_macro2::TokenTree::Group(group) => mentions_ident(&group.stream(), name),
        _ => false,
    })
}

/// What a parameter's declaration says besides its own name.
fn bounds_tokens(parameter: &GenericParam) -> TokenStream {
    match parameter {
        GenericParam::Type(parameter) => {
            let (bounds, default) = (&parameter.bounds, &parameter.default);
            quote!(#bounds #default)
        }
        GenericParam::Lifetime(parameter) => parameter.bounds.to_token_stream(),
        GenericParam::Const(parameter) => {
            let (ty, default) = (&parameter.ty, &parameter.default);
            quote!(#ty #default)
        }
    }
}

/// Whether `tokens` name the generic parameter, as a type, a const or a lifetime.
///
/// A path segment after `::` or a field after `.` is not the parameter.
fn mentions(tokens: &TokenStream, parameter: &GenericParam) -> bool {
    use proc_macro2::TokenTree;

    fn scan(tokens: TokenStream, name: &Ident, lifetime: bool) -> bool {
        let mut previous: Option<TokenTree> = None;
        for token in tokens {
            let found = match &token {
                TokenTree::Group(group) => scan(group.stream(), name, lifetime),
                TokenTree::Ident(ident) if *ident == *name => match &previous {
                    Some(TokenTree::Punct(punct)) if punct.as_char() == '\'' => lifetime,
                    Some(TokenTree::Punct(punct)) if matches!(punct.as_char(), ':' | '.') => false,
                    _ => !lifetime,
                },
                _ => false,
            };
            if found {
                return true;
            }
            previous = Some(token);
        }
        false
    }

    match parameter {
        GenericParam::Type(parameter) => scan(tokens.clone(), &parameter.ident, false),
        GenericParam::Const(parameter) => scan(tokens.clone(), &parameter.ident, false),
        GenericParam::Lifetime(parameter) => scan(tokens.clone(), &parameter.lifetime.ident, true),
    }
}

pub(super) struct KindItems<T> {
    pub kind: Type,
    pub items: Vec<T>,
}
impl<T: Parse> Parse for KindItems<T> {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        let kind = input.parse()?;
        input.parse::<Token![:]>()?;
        Ok(Self {
            kind,
            items: bracket_list(input)?,
        })
    }
}

/// An entry of a share with explicitly ordered constructors.
pub(super) enum Constructor {
    One(Type),
    Group { builder: Type, outputs: Vec<Type> },
}

impl Parse for Constructor {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        let form: Ident = input.parse()?;
        input.parse::<Token![<]>()?;
        let builder: Type = input.parse()?;
        input.parse::<Token![>]>()?;
        match form.to_string().as_str() {
            "One" => Ok(Self::One(builder)),
            "Group" => {
                input.parse::<Token![=>]>()?;
                Ok(Self::Group {
                    builder,
                    outputs: bracket_list(input)?,
                })
            }
            _ => Err(Error::new_spanned(
                form,
                "expected One<C> or Group<G> => [components]",
            )),
        }
    }
}

impl Constructor {
    fn declaration(&self) -> TokenStream {
        match self {
            Self::One(component) => quote!(One<#component>),
            Self::Group { builder, outputs } => quote!(Group<#builder> => [#(#outputs),*]),
        }
    }

    fn share_type(&self) -> TokenStream {
        match self {
            Self::One(component) => quote!(::nitori_driver::component::One<#component>),
            Self::Group { builder, .. } => quote!(::nitori_driver::component::Group<#builder>),
        }
    }
}

#[derive(Default)]
pub(super) struct Shares {
    pub contributions: Option<Type>,
    pub components: Vec<KindItems<Type>>,
    pub constructors: Vec<KindItems<Constructor>>,
    pub calls: Vec<KindItems<Type>>,
    pub reactions: Vec<KindItems<ReactsTo>>,
}
impl Parse for Shares {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        let components = if input.peek(kw::constructors) {
            Vec::new()
        } else {
            input.parse::<kw::components>()?;
            let components = bracket_list(input)?;
            input.parse::<Token![;]>()?;
            components
        };
        let constructors = if input.peek(kw::constructors) {
            input.parse::<kw::constructors>()?;
            let constructors = bracket_list(input)?;
            input.parse::<Token![;]>()?;
            constructors
        } else {
            Vec::new()
        };
        let calls = if input.peek(kw::calls) {
            input.parse::<kw::calls>()?;
            let calls = bracket_list(input)?;
            input.parse::<Token![;]>()?;
            calls
        } else {
            Vec::new()
        };
        let reactions = if input.peek(kw::reactions) {
            input.parse::<kw::reactions>()?;
            let reactions = bracket_list(input)?;
            input.parse::<Token![;]>()?;
            reactions
        } else {
            Vec::new()
        };
        let contributions = if input.peek(kw::contributions) {
            input.parse::<kw::contributions>()?;
            let ty = input.parse()?;
            input.parse::<Token![;]>()?;
            Some(ty)
        } else {
            None
        };
        Ok(Self {
            contributions,
            components,
            constructors,
            calls,
            reactions,
        })
    }
}

pub(crate) fn part(input: TokenStream) -> Result<TokenStream> {
    fn parse(input: ParseStream<'_>) -> Result<TokenStream> {
        let export = input.parse::<Option<Token![pub]>>()?.is_some();
        input.parse::<Token![impl]>()?;
        let mut generics: Generics = input.parse()?;
        let implemented: Path = input.parse()?;
        input.parse::<Token![for]>()?;
        let owner: Type = input.parse()?;
        generics.where_clause = input.parse()?;
        let body;
        braced!(body in input);
        let mut items = Vec::<ImplItemType>::new();
        while body.peek(Token![type]) {
            let item: ImplItemType = body.parse()?;
            if item.ident == "Shares" {
                return Err(Error::new_spanned(
                    item.ident,
                    "declare shares with components, calls and reactions",
                ));
            }
            items.push(item);
        }
        let mut shares: Shares = body.parse()?;
        if shares.contributions.is_some() {
            return Err(body.error("declare contributions with `type Contributions`"));
        }
        shares.contributions = items
            .iter()
            .find(|item| item.ident == "Contributions")
            .map(|item| item.ty.clone());
        if !body.is_empty() {
            return Err(body.error("unexpected tokens in the part declaration"));
        }
        let Shares {
            components,
            constructors,
            calls,
            reactions,
            ..
        } = &shares;
        let mut kinds = Vec::<&Type>::new();
        for kind in components
            .iter()
            .map(|row| &row.kind)
            .chain(constructors.iter().map(|row| &row.kind))
            .chain(calls.iter().map(|row| &row.kind))
            .chain(reactions.iter().map(|row| &row.kind))
        {
            if !kinds.iter().any(|other| spelling(other) == spelling(kind)) {
                kinds.push(kind);
            }
        }
        let entries = kinds.iter().flat_map(|kind| {
            let components = rows_at(components, kind).collect::<Vec<_>>();
            let constructors = rows_at(constructors, kind).collect::<Vec<_>>();
            let calls = rows_at(calls, kind).collect::<Vec<_>>();
            let reactions = rows_at(reactions, kind).collect::<Vec<_>>();
            let occurrences = (components.len() + constructors.len())
                .max(calls.len())
                .max(reactions.len());
            // Keep repeated declarations separate so the share proof rejects
            // them only when the composition actually contains that kind.
            (0..occurrences).map(move |index| {
                let data = match index
                    .checked_sub(components.len())
                    .and_then(|index| constructors.get(index))
                {
                    Some(row) => {
                        let entries = row.items.iter().map(Constructor::share_type);
                        quote!(
                            ::nitori_driver::component::Constructors<
                                ::nitori_driver::nitori_hetero::List![#(#entries),*],
                            >
                        )
                    }
                    None => {
                        let entries = components.get(index).into_iter().flat_map(|row| &row.items);
                        quote!(::nitori_driver::nitori_hetero::List![#(#entries),*])
                    }
                };
                let calls = calls.get(index).into_iter().flat_map(|row| &row.items);
                let reactions = reactions
                    .get(index)
                    .into_iter()
                    .flat_map(|row| &row.items)
                    .map(ReactsTo::declaration);
                quote!(::nitori_driver::structure::Share<
                    #kind,
                    #data,
                    ::nitori_driver::nitori_hetero::List![#(#calls),*],
                    ::nitori_driver::nitori_hetero::List![#(#reactions),*],
                >)
            })
        });
        let choices = super::reaction::choices(&shares, &generics, &implemented, &owner)?;
        let data = input_tokens(&shares);
        let path = callback_path(&owner, "part")?;
        let name = &path
            .segments
            .last()
            .expect("callback_path supplies a name")
            .ident;
        let parameters = &generics.params;
        let callback = callback(name, export, quote!([#parameters] [#owner] #data));
        let (impl_generics, _, where_clause) = generics.split_for_impl();
        Ok(quote! {
            #choices
            impl #impl_generics #implemented for #owner #where_clause {
                #(#items)*
                type Shares = ::nitori_driver::nitori_hetero::List![#(#entries),*];
            }
            #callback
        })
    }

    use syn::parse::Parser;
    parse.parse2(input)
}

fn input_tokens(shares: &Shares) -> TokenStream {
    let components = shares
        .components
        .iter()
        .map(|KindItems { kind, items }| quote!(#kind: [#(#items),*]));
    let constructors = shares.constructors.iter().map(|KindItems { kind, items }| {
        let entries = items.iter().map(Constructor::declaration);
        quote!(#kind: [#(#entries),*])
    });
    let calls = shares
        .calls
        .iter()
        .map(|KindItems { kind, items }| quote!(#kind: [#(#items),*]));
    let reactions = shares
        .reactions
        .iter()
        .map(|KindItems { kind, items }| quote!(#kind: [#(#items),*]));
    let contributions = shares
        .contributions
        .as_ref()
        .map(|ty| quote!(contributions #ty;));
    quote!(components [#(#components),*]; constructors [#(#constructors),*]; calls [#(#calls),*]; reactions [#(#reactions),*]; #contributions)
}

fn rows_at<'a, T>(rows: &'a [KindItems<T>], kind: &Type) -> impl Iterator<Item = &'a KindItems<T>> {
    let key = spelling(kind);
    rows.iter().filter(move |row| spelling(&row.kind) == key)
}

pub(super) fn at<'a, T>(rows: &'a [KindItems<T>], kind: &Type) -> Vec<&'a T> {
    rows_at(rows, kind).flat_map(|row| &row.items).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use syn::{ItemImpl, parse_quote};

    /// `spell` for the impl `item` with the needs `needs`; the head is every
    /// parameter that the receiver and trait arguments name.
    fn spelled(item: ItemImpl, needs: Type) -> Option<Spelled> {
        let receiver = (*item.self_ty).clone();
        let head = head_parameters(&item.generics.params, &receiver, &[]).collect::<Vec<_>>();
        let mut substitution = Substitution::with_self(&receiver);
        let mut generics = item.generics.clone();
        substitution.visit_generics_mut(&mut generics);
        spell(&generics, &head, &mut substitution, needs)
    }

    fn alias_parameters(spelled: &Spelled) -> String {
        spelled.generics.params.to_token_stream().to_string()
    }

    #[test]
    fn a_parameter_only_the_where_clause_names_is_dropped() {
        let item: ItemImpl = parse_quote! {
            impl<O, A> Component<O> for Gauge
            where
                O: Part<Args = A>,
                A: 'static,
            {}
        };
        let spelled = spelled(item, parse_quote!(Mut<Self>)).expect("spells");
        assert_eq!(alias_parameters(&spelled), "");
        assert!(spelled.used.is_empty());
    }

    #[test]
    fn the_head_parameters_the_needs_mention_are_kept() {
        let item: ItemImpl = parse_quote! {
            impl<O, L> Component<O, L> for Gauge<O> {}
        };
        let spelled = spelled(item, parse_quote!(Ref<Gauge<O>>)).expect("spells");
        assert_eq!(alias_parameters(&spelled), "O");
        assert_eq!(spelled.used, [0]);
    }

    #[test]
    fn a_kept_parameter_bounded_by_a_dropped_one_projects() {
        let item: ItemImpl = parse_quote! {
            impl<O, L> Component<O, L> for Tally
            where
                O: Part<L> + Tagged<L>,
            {}
        };
        assert!(spelled(item, parse_quote!(FromPart<O, Mut<Tally>>)).is_none());
    }

    #[test]
    fn needs_that_name_a_parameter_outside_the_head_project() {
        let item: ItemImpl = parse_quote! {
            impl<O, A> Component<O> for Gauge
            where
                O: Part<Args = A>,
            {}
        };
        assert!(spelled(item, parse_quote!(Ref<A>)).is_none());
    }

    #[test]
    fn a_self_left_inside_another_macro_projects() {
        let item: ItemImpl = parse_quote! {
            impl<O> Component<O> for Gauge {}
        };
        assert!(spelled(item, parse_quote!(other::Wrapped![Self])).is_none());
    }

    #[test]
    fn an_associated_type_of_self_projects() {
        let item: ItemImpl = parse_quote! {
            impl<O> Build<O> for Gauge {
                type Output = Gauge;
            }
        };
        for needs in [
            parse_quote!(List![Ref<Self::Output>]),
            parse_quote!(Ref<Self::Output>),
            parse_quote!(Ref<<Self>::Output>),
        ]
        .map(|needs: Type| needs)
        {
            assert!(
                spelled(item.clone(), needs.clone()).is_none(),
                "{}",
                needs.to_token_stream()
            );
        }
        // A qualified path through `Self` names its trait, so it can be spelled.
        let spelled = spelled(item, parse_quote!(Ref<<Self as Build>::Output>));
        assert!(spelled.is_some());
    }
}
