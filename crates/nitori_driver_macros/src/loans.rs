//! Compile branch borrows of named fields into a union and short reborrows.

use std::collections::{HashMap, HashSet};

use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::{
    Error, Ident, Result, Token, Type, Visibility, braced, bracketed,
    ext::IdentExt,
    parse::{Parse, ParseStream},
    punctuated::Punctuated,
};

struct Input {
    visibility: Visibility,
    union: Ident,
    source: Option<Source>,
    branches: Vec<Branch>,
}

enum Source {
    View(Type),
    Project(Type),
    State(Type),
    Ancestors(Type),
    Storage(Type),
}

struct Branch {
    method: Ident,
    view: Ident,
    fields: Vec<Field>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Ref,
    Mut,
    Copy,
    Clone,
}

impl Mode {
    fn is_value(self) -> bool {
        matches!(self, Self::Copy | Self::Clone)
    }
}

mod kw {
    syn::custom_keyword!(copy);
    syn::custom_keyword!(clone);
    syn::custom_keyword!(storage);
    syn::custom_keyword!(ancestors);
    syn::custom_keyword!(project);
    syn::custom_keyword!(state);
}

struct Field {
    mode: Mode,
    path: Vec<Ident>,
    binding: Ident,
    ty: Type,
}

impl Parse for Input {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        let visibility = input.parse()?;
        let union = input.parse()?;
        let source;
        bracketed!(source in input);
        let ty = if source.is_empty() {
            None
        } else if source.peek(kw::storage) {
            source.parse::<kw::storage>()?;
            Some(Source::Storage(source.parse()?))
        } else if source.peek(kw::ancestors) {
            source.parse::<kw::ancestors>()?;
            Some(Source::Ancestors(source.parse()?))
        } else if source.peek(Token![@]) {
            source.parse::<Token![@]>()?;
            if source.peek(kw::state) {
                source.parse::<kw::state>()?;
                Some(Source::State(source.parse()?))
            } else {
                source.parse::<kw::project>()?;
                Some(Source::Project(source.parse()?))
            }
        } else {
            Some(Source::View(source.parse()?))
        };
        let branches;
        braced!(branches in input);
        let mut parsed = Vec::new();
        while !branches.is_empty() {
            parsed.push(branches.parse()?);
        }
        Ok(Self {
            visibility,
            union,
            source: ty,
            branches: parsed,
        })
    }
}

impl Parse for Branch {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        let method = input.parse()?;
        let view = input.parse()?;
        let fields;
        braced!(fields in input);
        Ok(Self {
            method,
            view,
            fields: Punctuated::<Field, Token![,]>::parse_terminated(&fields)?
                .into_iter()
                .collect(),
        })
    }
}

impl Parse for Field {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        let mode = if input.peek(Token![mut]) {
            input.parse::<Token![mut]>()?;
            Mode::Mut
        } else if input.peek(kw::copy) {
            input.parse::<kw::copy>()?;
            Mode::Copy
        } else if input.peek(kw::clone) {
            input.parse::<kw::clone>()?;
            Mode::Clone
        } else {
            input.parse::<Token![ref]>()?;
            Mode::Ref
        };
        let mut path = vec![input.parse::<Ident>()?];
        while input.peek(Token![.]) {
            input.parse::<Token![.]>()?;
            path.push(input.parse()?);
        }
        let binding = if input.peek(Token![as]) {
            input.parse::<Token![as]>()?;
            input.parse()?
        } else {
            path.last()
                .expect("a field path starts with one name")
                .clone()
        };
        input.parse::<Token![:]>()?;
        Ok(Self {
            mode,
            path,
            binding,
            ty: input.parse()?,
        })
    }
}

fn field_type(field: &Field, lifetime: &TokenStream) -> TokenStream {
    let ty = &field.ty;
    match field.mode {
        Mode::Mut => quote!(&#lifetime mut #ty),
        Mode::Ref => quote!(&#lifetime #ty),
        Mode::Copy | Mode::Clone => quote!(#ty),
    }
}

fn is_field_prefix(ancestor: &str, member: &str) -> bool {
    member
        .strip_prefix(ancestor)
        .is_some_and(|suffix| suffix.starts_with('.'))
}

fn column_key(field: &Field) -> String {
    field
        .path
        .iter()
        .map(|name| name.unraw().to_string())
        .collect::<Vec<_>>()
        .join(".")
}

struct Column {
    name: Ident,
    field: Field,
}

fn columns_of(branches: &[Branch]) -> Result<(Vec<Column>, HashMap<String, usize>)> {
    let mut columns = Vec::<Column>::new();
    let mut positions = HashMap::new();
    let mut names = HashSet::new();

    for branch in branches {
        let mut used = Vec::<(String, Mode)>::new();
        let mut bindings = HashSet::new();
        for field in &branch.fields {
            let key = column_key(field);
            if let Some((previous, _)) = used.iter().find(|(previous, mode)| {
                (field.mode == Mode::Mut || *mode == Mode::Mut)
                    && (previous == &key
                        || is_field_prefix(previous, &key)
                        || is_field_prefix(&key, previous))
            }) {
                let fields = if previous == &key {
                    format!("`{key}`")
                } else {
                    format!("`{previous}` and `{key}`")
                };
                return Err(Error::new(
                    field.binding.span(),
                    format!("two borrows of {fields} overlap in the same branch"),
                ));
            }
            used.push((key.clone(), field.mode));
            if !bindings.insert(field.binding.to_string()) {
                return Err(Error::new(field.binding.span(), "duplicate branch binding"));
            }
            if let Some(&position) = positions.get(&key) {
                let column: &mut Column = &mut columns[position];
                let column: &mut Field = &mut column.field;
                if column.mode.is_value() != field.mode.is_value() {
                    return Err(Error::new(
                        field.binding.span(),
                        "a field cannot mix value and reference loans",
                    ));
                }
                if matches!(field.mode, Mode::Mut | Mode::Copy) {
                    column.mode = field.mode;
                }
                continue;
            }
            positions.insert(key.clone(), columns.len());
            let stem = key.replace('.', "_");
            let mut name = stem.clone();
            let mut suffix = 1;
            while !names.insert(name.clone()) {
                name = format!("{stem}_{suffix}");
                suffix += 1;
            }
            columns.push(Column {
                name: if field.path.len() == 1 && name == stem {
                    field.path[0].clone()
                } else {
                    format_ident!("{name}", span = field.binding.span())
                },
                field: Field {
                    mode: field.mode,
                    path: field.path.clone(),
                    binding: field.binding.clone(),
                    ty: field.ty.clone(),
                },
            });
        }
    }
    // A whole borrowed field can supply a shorter reborrow of any of
    // its members in other branches. Keep only the outermost loan.
    let mut covered_by: Vec<_> = (0..columns.len()).collect();
    for (key, &position) in &positions {
        let parent = key.match_indices('.').find_map(|(end, _)| {
            positions
                .get(&key[..end])
                .copied()
                .filter(|&index| !columns[index].field.mode.is_value())
        });
        if let Some(parent) = parent {
            covered_by[position] = parent;
            if columns[position].field.mode == Mode::Mut {
                columns[parent].field.mode = Mode::Mut;
            }
        }
    }
    let mut compact = Vec::new();
    let mut compact_indices = vec![0; columns.len()];
    for (index, column) in columns.into_iter().enumerate() {
        if covered_by[index] == index {
            compact_indices[index] = compact.len();
            compact.push(column);
        }
    }
    for position in positions.values_mut() {
        *position = compact_indices[covered_by[*position]];
    }
    Ok((compact, positions))
}

fn lifetime_field<'a>(names: impl IntoIterator<Item = &'a Ident>) -> Ident {
    let names: HashSet<_> = names
        .into_iter()
        .map(|name| name.unraw().to_string())
        .collect();
    let mut name = "__lifetime".to_owned();
    while names.contains(&name) {
        name.push('_');
    }
    format_ident!("{name}")
}

pub(crate) fn expand(input: TokenStream) -> Result<TokenStream> {
    let Input {
        visibility,
        union,
        source: source_ty,
        branches,
    } = syn::parse2(input)?;
    if matches!(source_ty, Some(Source::Ancestors(_))) {
        for field in branches.iter().flat_map(|branch| &branch.fields) {
            let name = field.path[0].unraw().to_string();
            let context = matches!(name.as_str(), "clock" | "wakes" | "requests");
            let own_key = name == "key" && field.path.len() == 1 && field.mode.is_value();
            if name != "parent" && !context && !own_key {
                return Err(Error::new(
                    field.path[0].span(),
                    "a node-ending reaction can borrow only ancestor components",
                ));
            }
        }
    }
    let (columns, positions) = columns_of(&branches)?;
    let compatibility_type = matches!(source_ty, Some(Source::Project(_) | Source::State(_))).then(
        || quote!(#[allow(dead_code, reason = "the direct projection can bypass this loan type")]),
    );

    // Views already own their value fields. Rows and callers using
    // `from_fields` can lend a shared reference until the branch clones it.
    let borrow_clone_source = matches!(source_ty, None | Some(Source::Storage(_)));
    let names: Vec<_> = columns.iter().map(|column| &column.name).collect();
    let types: Vec<_> = columns
        .iter()
        .map(|column| {
            let field = &column.field;
            if borrow_clone_source && field.mode == Mode::Clone {
                let ty = &field.ty;
                quote!(&'a #ty)
            } else {
                field_type(field, &quote!('a))
            }
        })
        .collect();
    let union_lifetime = lifetime_field(names.iter().copied());
    let empty = columns.is_empty();
    let from_source = source_ty.as_ref().map(|kind| {
        let source = if empty {
            quote!(_source)
        } else {
            quote!(source)
        };
        let initializers = columns.iter().map(|column| {
            let path = &column.field.path;
            match (kind, column.field.mode) {
                (
                    Source::View(_) | Source::Project(_) | Source::State(_) | Source::Ancestors(_),
                    Mode::Mut | Mode::Copy | Mode::Clone,
                )
                | (Source::Storage(_), Mode::Copy) => {
                    quote!(source.#(#path).*)
                }
                (
                    Source::View(_) | Source::Project(_) | Source::State(_) | Source::Ancestors(_),
                    Mode::Ref,
                ) => {
                    quote!(&*source.#(#path).*)
                }
                (Source::Storage(_), Mode::Mut) => quote!(&mut source.#(#path).*),
                (Source::Storage(_), Mode::Ref | Mode::Clone) => quote!(&source.#(#path).*),
            }
        });
        let (constructor, source_type) = match kind {
            Source::View(ty) | Source::Project(ty) | Source::State(ty) | Source::Ancestors(ty) => {
                (quote!(from_view), quote!(#ty))
            }
            Source::Storage(ty) => (quote!(from_storage), quote!(&'a mut #ty)),
        };
        quote! {
            #[doc(hidden)]
            pub fn #constructor(#source: #source_type) -> Self {
                Self::from_fields(#(#initializers),*)
            }
        }
    });
    let results = branches.iter().map(|branch| {
        let view = &branch.view;
        let names = branch.fields.iter().map(|field| &field.binding);
        let types = branch
            .fields
            .iter()
            .map(|field| field_type(field, &quote!('a)));
        let lifetime = lifetime_field(branch.fields.iter().map(|field| &field.binding));
        let projection = if let Some(Source::Project(source_type)) = &source_ty
            && branch.fields.iter().all(|field| field.mode != Mode::Clone)
        {
            let source = if branch.fields.is_empty() {
                quote!(_source)
            } else {
                quote!(source)
            };
            let initializers = branch.fields.iter().map(|field| {
                let path = &field.path;
                let binding = &field.binding;
                let value = quote!(#source.#(#path).*);
                let value = match field.mode {
                    Mode::Mut => value,
                    Mode::Ref => quote!(&*#value),
                    Mode::Copy => quote!({ let value = &#value; *value }),
                    Mode::Clone => {
                        unreachable!("clone loans keep their source alive through the callback")
                    }
                };
                quote!(#binding: #value)
            });
            Some(quote! {
                impl<'a> #view<'a> {
                    #[doc(hidden)]
                    pub fn __project_view(#source: #source_type) -> Self {
                        Self { #(#initializers,)* #lifetime: ::core::marker::PhantomData }
                    }
                }
            })
        } else {
            None
        };
        quote! {
            /// Fields borrowed by one declared branch.
            #compatibility_type
            #visibility struct #view<'a> {
                #(
                    #[doc = concat!("Borrows `", stringify!(#names), "`.")]
                    pub #names: #types,
                )*
                #lifetime: ::core::marker::PhantomData<&'a ()>,
            }
            #projection
        }
    });
    let methods = branches.iter().map(|branch| {
        let method = &branch.method;
        let view = &branch.view;
        let lifetime = lifetime_field(branch.fields.iter().map(|field| &field.binding));
        let split = branch.fields.iter().map(|field| {
            let column = &columns[positions[&column_key(field)]];
            let name = &column.name;
            let binding = &field.binding;
            let suffix = &field.path[column.field.path.len()..];
            if !suffix.is_empty() {
                let member = quote!(self.#name.#(#suffix).*);
                return match (field.mode, borrow_clone_source) {
                    (Mode::Mut, true) => quote!(#binding: &mut #member),
                    (Mode::Ref, true) => quote!(#binding: &#member),
                    (Mode::Mut, false) => quote!(#binding: &mut *#member),
                    (Mode::Ref, false) => quote!(#binding: &*#member),
                    (Mode::Copy, _) => quote!(#binding: #member),
                    (Mode::Clone, _) => quote!(#binding: ::core::clone::Clone::clone(&#member)),
                };
            }
            match field.mode {
                Mode::Mut => quote!(#binding: &mut *self.#name),
                Mode::Ref => quote!(#binding: &*self.#name),
                Mode::Copy => quote!(#binding: self.#name),
                Mode::Clone if borrow_clone_source && column.field.mode == Mode::Clone => {
                    quote!(#binding: ::core::clone::Clone::clone(self.#name))
                }
                Mode::Clone => quote!(#binding: ::core::clone::Clone::clone(&self.#name)),
            }
        });
        quote! {
            #[doc = concat!("Borrows the fields of `", stringify!(#method), "`.")]
            pub fn #method(&mut self) -> #view<'_> {
                #view { #(#split,)* #lifetime: ::core::marker::PhantomData }
            }
        }
    });
    Ok(quote! {
        /// The fields shared by the declared branches of an operation.
        #compatibility_type
        #visibility struct #union<'a> {
            #(#names: #types,)*
            #union_lifetime: ::core::marker::PhantomData<&'a ()>,
        }

        impl<'a> #union<'a> {
            #from_source

            /// Borrows exactly the fields used by this plan.
            pub fn from_fields(#(#names: #types),*) -> Self {
                Self { #(#names,)* #union_lifetime: ::core::marker::PhantomData }
            }

            #(#methods)*
        }

        #(#results)*
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rejected(input: TokenStream, message: &str) {
        assert_eq!(
            expand(input)
                .expect_err("the declaration must fail")
                .to_string(),
            message
        );
    }

    #[test]
    fn rejects_overlapping_borrows_in_the_same_branch() {
        rejected(
            quote!(Loan [] { run Fields { mut a: u32, ref a as b: u32 } }),
            "two borrows of `a` overlap in the same branch",
        );
        rejected(
            quote!(Loan [] { run Fields { mut a: Pair, ref a.b: u32 } }),
            "two borrows of `a` and `a.b` overlap in the same branch",
        );
        rejected(
            quote!(Loan [] { run Fields { mut a.b: u32, ref a: Pair } }),
            "two borrows of `a.b` and `a` overlap in the same branch",
        );
    }

    #[test]
    fn rejects_other_invalid_loan_declarations() {
        rejected(
            quote!(Loan [ancestors View] { run Fields { ref local: u32 } }),
            "a node-ending reaction can borrow only ancestor components",
        );
        rejected(
            quote!(Loan [] { run Fields { ref a as same: u32, ref b as same: u32 } }),
            "duplicate branch binding",
        );
        rejected(
            quote!(Loan [] { read Read { ref a: u32 } copy_a CopyA { copy a: u32 } }),
            "a field cannot mix value and reference loans",
        );
    }
}
