use super::*;
use quote::quote;

fn expand_cap(attr: Tokens, item: Tokens) -> Result<Tokens> {
    let options = Options::parse2(attr)?;
    let trait_item: ItemTrait = syn::parse2(item)?;
    expand_capability(trait_item, options)
}

fn expand_op(attr: Tokens, item: Tokens) -> Result<Tokens> {
    let options = Options::parse2(attr)?;
    let fn_item: ItemFn = syn::parse2(item)?;
    expand_call(fn_item, options)
}

#[test]
fn only_free_lifetimes_are_collected_across_higher_ranked_scopes() {
    // Exercise name collisions directly, since Rust rejects shadowing in a signature.
    let mut generics: Generics = parse_quote!(<'a, 'b, 'c, 'd, 'e, T>);
    generics.where_clause = Some(parse_quote!(where
        for<'b> &'b T: Fn(&'b str),
        T: for<'c> Fn(&'c str),
        T: for<'e> Fn(&'e str),
        &'e T: Copy,
    ));
    let yielded = parse_quote!(for<'d> fn(&'d u8) -> &'a str);
    let kept = call_lifetimes(&mut [], &mut generics, &parse_quote!(()), Some(&yielded));
    assert_eq!(kept, [parse_quote!('a), parse_quote!('e)]);
}

#[test]
fn closure_binders_hide_only_their_own_lifetimes() {
    let mut generics: Generics = parse_quote!(<'a, 'b>);
    generics.where_clause = Some(parse_quote!(where
        [u8; {
            let _ = for<'b> |x: &'b u8| -> &'b u8 {
                let _: Option<&'a u8> = None;
                x
            };
            0
        }]: Copy,
    ));
    let kept = call_lifetimes(&mut [], &mut generics, &parse_quote!(()), None);
    assert_eq!(kept, [parse_quote!('a)]);
}

#[test]
fn loop_targets_are_ignored_but_break_values_are_visited() {
    let mut generics: Generics = parse_quote!(<'a, 'b>);
    let yielded = parse_quote!(
        [u8; {
            'b: loop {
                if false {
                    continue 'b;
                }
                break 'b core::mem::size_of::<&'a u8>();
            }
        }]
    );
    let kept = call_lifetimes(&mut [], &mut generics, &parse_quote!(()), Some(&yielded));
    assert_eq!(kept, [parse_quote!('a)]);
}

#[test]
fn capability_rejects_keyword_derived_method_name() {
    for method in [
        quote!(
            fn poll_type<'v>(
                view: Pin<&mut Self::ReceiverView<'v>>,
                cx: &mut Context<'_>,
            ) -> Poll<()>
            where
                Self: 'v;
        ),
        quote!(
            fn r#poll_type<'v>(
                view: Pin<&mut Self::ReceiverView<'v>>,
                cx: &mut Context<'_>,
            ) -> Poll<()>
            where
                Self: 'v;
        ),
        quote!(
            fn poll_<'v>(view: Pin<&mut Self::ReceiverView<'v>>, cx: &mut Context<'_>) -> Poll<()>
            where
                Self: 'v;
        ),
    ] {
        let error = expand_cap(
            quote!(),
            quote! {
                pub trait Cap: ReceiverFamily {
                    #method
                }
            },
        )
        .unwrap_err();
        assert!(
            error.to_string().contains("not a valid identifier"),
            "unexpected error: {error}"
        );
    }
}

#[test]
fn capability_rejects_keyword_default_module_name() {
    for trait_ident in [quote!(r#Type), quote!(r#Loop)] {
        let error = expand_cap(
            quote!(),
            quote! {
                pub trait #trait_ident: ReceiverFamily {
                    fn poll_step<'v>(
                        view: Pin<&mut Self::ReceiverView<'v>>,
                        cx: &mut Context<'_>,
                    ) -> Poll<()>
                    where
                        Self: 'v;
                }
            },
        )
        .unwrap_err();
        let message = error.to_string();
        assert!(
            message.contains("module = ..."),
            "unexpected error: {message}"
        );
    }
}

#[test]
fn capability_allows_keyword_trait_with_explicit_module() {
    let tokens = expand_cap(
        quote!(module = raw_type),
        quote! {
            pub trait r#Type: ReceiverFamily {
                fn r#poll_step<'v>(
                    view: Pin<&mut Self::ReceiverView<'v>>,
                    cx: &mut Context<'_>,
                ) -> Poll<()>
                where
                    Self: 'v;
            }
        },
    )
    .unwrap();
    let rendered = tokens.to_string();
    assert!(rendered.contains("mod raw_type"));
    assert!(rendered.contains("struct Step"));
}

#[test]
fn call_handles_raw_identifiers_and_rejects_invalid_derived_struct() {
    let tokens = expand_op(
        quote!(sync),
        quote! {
            async fn r#loop<A: ReceiverAccess<Family: Read>>(io: &mut A) -> <A as ReceiverAccess>::Family::Error {
                let _ = io;
                unreachable!()
            }
        },
    )
    .unwrap();
    let rendered = tokens.to_string();
    assert!(rendered.contains("struct Loop"));
    assert!(rendered.contains("trait LoopExt"));
    assert!(rendered.contains("trait LoopHostExt"));
    assert!(rendered.contains("fn loop_unpin"));
    assert!(rendered.contains("fn sync_loop"));
    assert!(rendered.contains("__F :: Error"));
    assert!(rendered.contains("Receivers :: Error"));

    let several = expand_op(
        quote!(sync),
        quote! {
            async fn r#match<A: ReceiverAccess<Family: Read>, B: ReceiverAccess<Family: Read>>(
                first: &mut A,
                second: &mut B,
            ) -> (<A as ReceiverAccess>::Family::Error, B::Family::Error) {
                let _ = (first, second);
                unreachable!()
            }
        },
    )
    .unwrap()
    .to_string();
    assert!(several.contains("struct Match"));
    assert!(several.contains("fn match_unpin"));
    assert!(several.contains("__F0 :: Error"));
    assert!(several.contains("__F1 :: Error"));

    let error = expand_op(
        quote!(),
        quote! {
            async fn _self(io: &mut impl ReceiverAccess<Family: Read>) {
                let _ = io;
            }
        },
    )
    .unwrap_err();
    assert!(error.to_string().contains("not a valid identifier"));
}

#[test]
fn replace_access_family_rewrites_nested_generic_args_and_mentions_strips_raw() {
    let access = format_ident!("A");
    let target = format_ident!("Self");
    let mut output: Type = parse_quote!(A::Family::Out<A::Family::Err>);
    let mut yield_type = None;
    let mut where_clause = None;
    replace_access_family_in_signature(
        &access,
        &target,
        &mut output,
        &mut yield_type,
        &mut where_clause,
    )
    .unwrap();
    assert_eq!(
        quote!(#output).to_string(),
        quote!(Self::Out<Self::Err>).to_string()
    );

    assert!(mentions(quote!(r#A), "A"));
    assert!(mentions(quote!(A), "r#A"));
}

#[test]
fn malformed_first_access_keeps_diagnostic_priority() {
    for (item, expected) in [
        (
            quote!(
                fn run(a: u8) {
                    yield 1;
                }
            ),
            "declare the item type",
        ),
        (
            quote!(
                fn run(a: u8) {}
            ),
            "#[call] applies to async functions",
        ),
        (
            quote!(
                async fn run() {}
            ),
            "the first parameter must be a mutable receiver access",
        ),
        (
            quote!(
                async fn run(a: u8, _: u8, argument_1: u8) {}
            ),
            "`argument_1` names the destructured argument",
        ),
        (
            quote!(
                async fn run(a: u8) {}
            ),
            "the access must be a mutable reference",
        ),
    ] {
        let error = expand_op(quote!(), item).unwrap_err();
        assert!(error.to_string().starts_with(expected), "{error}");
    }
}

#[test]
fn yield_attributes_stay_on_the_emission() {
    let mut block = parse_quote!({
        #[cfg(any())]
        yield 1u8;
    });
    let emitter = call_body(&mut block, &Options::parse2(quote!(yields = u8)).unwrap()).unwrap();
    let expected: Block = parse_quote!({ #[cfg(any())] #emitter.emit(1u8).await; });
    assert_eq!(block, expected);
}

#[test]
fn expansions_document_their_public_surface() {
    // Check the attributes themselves, including trait impl items that
    // missing_docs does not require to repeat the trait's documentation.
    fn documented(name: &Ident, attrs: &[syn::Attribute]) {
        assert!(
            attrs
                .iter()
                .any(|attr| attr.path().is_ident("doc")
                    && matches!(attr.meta, syn::Meta::NameValue(_))),
            "missing documentation for {name}"
        );
    }

    fn check(items: &[syn::Item]) {
        for item in items {
            match item {
                syn::Item::Mod(module) => {
                    documented(&module.ident, &module.attrs);
                    check(&module.content.as_ref().unwrap().1);
                }
                syn::Item::Fn(function) => documented(&function.sig.ident, &function.attrs),
                syn::Item::Struct(ty) => {
                    documented(&ty.ident, &ty.attrs);
                    for field in &ty.fields {
                        documented(field.ident.as_ref().unwrap(), &field.attrs);
                    }
                }
                syn::Item::Trait(interface) => {
                    documented(&interface.ident, &interface.attrs);
                    for member in &interface.items {
                        match member {
                            TraitItem::Fn(f) => documented(&f.sig.ident, &f.attrs),
                            TraitItem::Type(t) => documented(&t.ident, &t.attrs),
                            _ => panic!("unexpected trait member {member:?}"),
                        }
                    }
                }
                syn::Item::Impl(block) => {
                    for member in &block.items {
                        match member {
                            syn::ImplItem::Fn(f) => documented(&f.sig.ident, &f.attrs),
                            syn::ImplItem::Type(t) => documented(&t.ident, &t.attrs),
                            _ => panic!("unexpected impl member {member:?}"),
                        }
                    }
                }
                syn::Item::Use(_) => {}
                _ => panic!("unexpected item {item:?}"),
            }
        }
    }

    let capability = expand_cap(quote!(sync), quote! {
        pub trait Read: ReceiverFamily {
            type Value;
            fn poll_read<'v>(view: Pin<&mut Self::ReceiverView<'v>>, cx: &mut Context<'_>, limit: usize)
                -> Poll<Self::Value> where Self: 'v;
            fn size<'v>(view: Pin<&mut Self::ReceiverView<'v>>) -> usize where Self: 'v;
        }
    }).unwrap();
    let single = expand_op(
        quote!(sync, module = calls),
        quote! {
            pub async fn fetch(io: &mut impl ReceiverAccess, count: usize) {}
        },
    )
    .unwrap();
    let several = expand_op(quote!(sync), quote! {
        pub(crate) async fn copy(a: &mut impl ReceiverAccess, b: &mut impl ReceiverAccess, count: usize) {}
    }).unwrap();
    let mapping = map_io::expand(parse_quote! {
        #[map_io(S)]
        pub struct Frame<S> { io: S }
    })
    .unwrap();
    for expansion in [capability, single, several, mapping] {
        let file: syn::File = syn::parse2(expansion).unwrap();
        assert!(!file.items.is_empty());
        check(&file.items);
    }
}
