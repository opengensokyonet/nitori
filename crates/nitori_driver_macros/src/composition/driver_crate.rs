//! Preserve the driver path supplied to the hidden composition entry point.

use std::cell::RefCell;

use proc_macro2::{Span, TokenStream};
use quote::{ToTokens, quote_spanned};

thread_local! {
    static DRIVER: RefCell<Option<TokenStream>> = const { RefCell::new(None) };
}

/// Set the path for code generated during a single expansion.
pub(super) fn with_driver<T>(driver: Option<TokenStream>, expand: impl FnOnce() -> T) -> T {
    struct Restore<'a> {
        path: &'a RefCell<Option<TokenStream>>,
        previous: Option<TokenStream>,
    }

    impl Drop for Restore<'_> {
        fn drop(&mut self) {
            self.path.replace(self.previous.take());
        }
    }

    DRIVER.with(|path| {
        let _restore = Restore {
            path,
            previous: path.replace(driver),
        };
        expand()
    })
}

pub(super) struct DriverPath(Span);

pub(super) struct DriverCrate;

impl DriverCrate {
    pub(super) fn is_overridden() -> bool {
        DRIVER.with_borrow(Option::is_some)
    }
}

impl ToTokens for DriverCrate {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        DriverPath(Span::call_site()).to_tokens(tokens);
    }
}

impl DriverPath {
    pub(super) fn at(span: Span) -> Self {
        Self(span)
    }
}

impl ToTokens for DriverPath {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        DRIVER.with_borrow(|path| {
            if let Some(path) = path {
                tokens.extend(path.clone());
            } else {
                let span = self.0;
                tokens.extend(quote_spanned!(span=> ::nitori_driver));
            }
        });
    }
}
