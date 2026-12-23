//! A second crate with the points and macros that `nitori_driver_lend_fixture`
//! has under the same names.
use nitori_driver::{
    id::Numbered,
    react::{Deferred, ReactionPoint},
};

#[derive(Numbered)]
pub struct Changed;

impl ReactionPoint for Changed {
    type Payload<'a> = u32;
}

/// Declares the part `$part` with a reaction to this crate's [`Changed`], named
/// through `$crate` as macros name the types of their own crate.
#[macro_export]
macro_rules! observe_changed {
    ($part:ident, $kind:ident, $reaction:ident $(if $guard:ty)?) => {
        #[derive(::nitori_driver::id::Numbered)]
        struct $part;
        ::nitori_driver::part! {
            impl<L> Part<L> for $part {
                type Args = ();
                components [];
                reactions [$kind: [$crate::Changed => $reaction $(if $guard)?]];
            }
        }
    };
}

#[derive(Numbered)]
pub struct Recount;

impl ReactionPoint for Recount {
    type Payload<'a> = ();
    type Timing = Deferred;
}

/// Invokes `$callback` with this crate's deferred point [`Recount`], named
/// through `$crate`, after `$tokens`.
#[macro_export]
macro_rules! with_recount {
    ($callback:ident! { $($tokens:tt)* }) => {
        $callback! { $($tokens)* [$crate::Recount] }
    };
}
