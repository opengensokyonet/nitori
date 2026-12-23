//! A second crate with a point `Changed` and a macro that declares a part
//! reacting to it, both named as in `nitori_driver_lend_fixture`.
use nitori_driver::{id::Numbered, react::ReactionPoint};

#[derive(Numbered)]
pub struct Changed;

impl ReactionPoint for Changed {
    type Payload<'a> = u32;
}

/// Declares the part `$part` with a reaction to this crate's [`Changed`], named
/// through `$crate` as macros name the types of their own crate.
#[macro_export]
macro_rules! observe_changed {
    ($part:ident, $kind:ident, $reaction:ident) => {
        #[derive(::nitori_driver::id::Numbered)]
        struct $part;
        ::nitori_driver::part! {
            impl<L> Part<L> for $part {
                type Args = ();
                components [];
                reactions [$kind: [$crate::Changed => $reaction]];
            }
        }
    };
}
