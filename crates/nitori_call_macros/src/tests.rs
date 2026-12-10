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
