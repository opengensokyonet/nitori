//! Gather part and need declarations for each composition.

use std::collections::HashSet;

use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::{
    Ident, Path, Result, bracketed,
    parse::{Parse, ParseStream, Parser},
};

use super::{
    Answers, Composition, Exported, Model, NeedDeclaration, bracket_list, callback_path,
    driver_crate::{DriverCrate, with_driver},
    generate, parts, path_spelling,
};

pub(crate) fn collect_parts(input: TokenStream) -> Result<TokenStream> {
    collect_parts_inner(input, None)
}

pub(crate) fn collect_parts_with_driver(input: TokenStream) -> Result<TokenStream> {
    fn parse(input: ParseStream<'_>) -> Result<TokenStream> {
        let driver = group(input)?;
        collect_parts_inner(input.parse()?, Some(driver))
    }
    parse.parse2(input)
}

fn collect_parts_inner(input: TokenStream, driver: Option<TokenStream>) -> Result<TokenStream> {
    let composition: Composition = syn::parse2(input.clone())?;
    let paths = composition
        .parts
        .iter()
        .map(|part| callback_path(part, "part"))
        .collect::<Result<Vec<_>>>()?;
    let header = if let Some(driver) = &driver {
        quote!([#driver] #input)
    } else {
        input
    };
    let bounded = driver.is_some();
    Ok(with_driver(driver, || {
        collect_declarations(
            &composition.name,
            bounded,
            "parts",
            &paths,
            quote!(#DriverCrate::__composition_parts),
            quote!([#header]),
            TokenStream::new(),
        )
    }))
}

pub(super) fn group(input: ParseStream<'_>) -> Result<TokenStream> {
    let content;
    bracketed!(content in input);
    content.parse()
}

fn parse_header(header: TokenStream) -> Result<(Option<TokenStream>, Composition)> {
    fn parse(input: ParseStream<'_>) -> Result<(Option<TokenStream>, Composition)> {
        let driver = input
            .peek(syn::token::Bracket)
            .then(|| group(input))
            .transpose()?;
        Ok((driver, input.parse()?))
    }
    parse.parse2(header)
}

/// Collects declarations in balanced chunks so sibling answers are not repeatedly
/// forwarded through unrelated callbacks.
fn collect_declarations(
    composition: &Ident,
    _bounded: bool,
    round: &str,
    paths: &[Path],
    finish: TokenStream,
    input: TokenStream,
    answers: TokenStream,
) -> TokenStream {
    const CHUNK_SIZE: usize = 8;
    if paths.len() <= CHUNK_SIZE {
        return quote! {
            #DriverCrate::__collect_declarations! {
                [#finish] [#input] [#answers]; #([#paths])*
            }
        };
    }

    let place = crate::mix(crate::fnv1a(&crate::place("", composition)));
    let mut output = TokenStream::new();
    let mut level = Vec::new();
    for (i, callbacks) in paths.chunks(CHUNK_SIZE).enumerate() {
        let step = format_ident!("__nitori_{composition}_{place:016x}_{round}_c0_{i}");
        output.extend(quote! {
            #DriverCrate::__collect_declarations! {
                @chunk #step [#([#callbacks])*] []
            }
        });
        level.push(step);
    }

    let mut depth = 1usize;
    while level.len() > CHUNK_SIZE {
        let mut next_level = Vec::new();
        for (i, children) in level.chunks(CHUNK_SIZE).enumerate() {
            let step = format_ident!("__nitori_{composition}_{place:016x}_{round}_c{depth}_{i}");
            output.extend(quote! {
                #DriverCrate::__collect_declarations! {
                    @join #step [#(#children)*] []
                }
            });
            next_level.push(step);
        }
        level = next_level;
        depth += 1;
    }

    output.extend(quote! {
        #DriverCrate::__collect_declarations! {
            @finish [#finish] [#input] [#(#level)*] [#answers]
        }
    });
    output
}

pub(crate) fn collect_needs(input: TokenStream) -> Result<TokenStream> {
    fn parse(input: ParseStream<'_>) -> Result<TokenStream> {
        let header = group(input)?;
        let part_tokens = group(input)?;
        let (driver, composition) = parse_header(header.clone())?;
        let (parts, _) = with_driver(driver.clone(), || parts(&composition, part_tokens.clone()))?;
        let model = Model::new(&composition, &parts)?;
        let paths = model.callbacks()?;
        let bounded = driver.is_some();
        Ok(with_driver(driver, || {
            collect_declarations(
                &composition.name,
                bounded,
                "needs",
                &paths,
                quote!(#DriverCrate::__composition_finish),
                quote!([#header] [#part_tokens] [#(#paths),*]),
                TokenStream::new(),
            )
        }))
    }
    parse.parse2(input)
}

pub(crate) fn finish(input: TokenStream) -> Result<TokenStream> {
    fn parse(input: ParseStream<'_>) -> Result<TokenStream> {
        let header = group(input)?;
        let part_tokens = group(input)?;
        let paths: Vec<Path> = bracket_list(input)?;
        let tokens = group(input)?;
        let (driver, composition) = parse_header(header.clone())?;
        // Instantiating a part also constructs the path of each exported choice.
        let (parts, part_checks) =
            with_driver(driver.clone(), || parts(&composition, part_tokens.clone()))?;
        let model = Model::new(&composition, &parts)?;
        let answers = parse_answers::<Exported<NeedDeclaration>>(tokens.clone())?;
        if paths.len() != answers.len() {
            return Err(input.error("callback returned the wrong number of needs declarations"));
        }
        let answers = Answers::from_declarations(&paths, answers);
        let bounded = driver.is_some();
        with_driver(driver, || {
            let generated = generate::composition(&model, &answers);
            let mut requested = answers.requested.into_inner();
            if !requested.is_empty() {
                let mut seen = HashSet::new();
                requested.retain(|path| seen.insert(path_spelling(path)));
                return Ok(collect_declarations(
                    &composition.name,
                    bounded,
                    &format!("needs_{}", paths.len()),
                    &requested,
                    quote!(#DriverCrate::__composition_finish),
                    quote!([#header] [#part_tokens] [#(#paths,)* #(#requested),*]),
                    tokens,
                ));
            }
            let generated = generated?;
            let checks = answers.needs_checks.into_inner().into_values();
            let registrations = model.check_registration_types();
            Ok(quote! { #part_checks #registrations #(#checks)* #generated })
        })
    }
    parse.parse2(input)
}

pub(super) fn parse_answers<T: Parse>(tokens: TokenStream) -> Result<Vec<T>> {
    fn parse<T: Parse>(input: ParseStream<'_>) -> Result<Vec<T>> {
        let mut values = Vec::new();
        while !input.is_empty() {
            values.push(syn::parse2(group(input)?)?);
        }
        Ok(values)
    }
    parse.parse2(tokens)
}
