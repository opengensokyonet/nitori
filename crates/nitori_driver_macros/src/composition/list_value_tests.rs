//! Test constructors for the real `list!` macro's value expansion.

use proc_macro2::TokenStream;
use quote::{format_ident, quote};

pub(crate) enum Layout {
    Empty(&'static str),
    Segment(TokenStream),
}

impl Layout {
    pub(crate) fn tokens(self) -> TokenStream {
        match self {
            Self::Empty(shape) => {
                let shape = format_ident!("{shape}");
                quote!(::nitori_driver::nitori_hetero::list::#shape)
            }
            Self::Segment(tokens) => tokens,
        }
    }
}

// `list!` and `for_list_shapes!` both resolve their constructors at
// `$crate::list`. Here the constructors describe the layout as tokens.
macro_rules! describe_shape {
    (empty $krate:ident::list::$shape:ident) => {
        pub(crate) const $shape: Layout = Layout::Empty(stringify!($shape));
    };
    (segment $krate:ident::list::$shape:ident; $r:ident $tail:ident; $(($ty:ident $value:ident))+) => {
        #[allow(clippy::too_many_arguments, reason = "the signature mirrors the tuple constructor")]
        pub(crate) fn $shape($($value: TokenStream,)+ $tail: Layout) -> Layout {
            let shape = format_ident!(stringify!($shape));
            let items = [$($value),+];
            let tail = $tail.tokens();
            Layout::Segment(quote!(::nitori_driver::nitori_hetero::list::#shape(#(#items,)* #tail)))
        }
    };
}

pub(crate) use shapes::*;

#[allow(non_snake_case, non_upper_case_globals)]
mod shapes {
    use super::*;
    crate::for_list_shapes!(describe_shape);
}
