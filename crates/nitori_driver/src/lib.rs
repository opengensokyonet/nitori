#![no_std]
#![feature(allow_internal_unstable, associated_type_defaults, freeze)]
#![allow(
    internal_features,
    reason = "composition macros define opaque associated types"
)]
#![cfg_attr(test, feature(impl_trait_in_assoc_type), recursion_limit = "256")]
#![forbid(unsafe_code)]
#![doc = include_str!("../README.md")]
#![warn(missing_docs)]

extern crate alloc;
extern crate self as nitori_driver;

/// The segmented types used by the driver and its generated code.
pub use nitori_hetero;

pub mod call;
pub mod capability;
pub mod clock;
pub mod component;
pub mod driver;
pub mod host;
pub mod id;
pub mod need;
pub mod react;
pub mod request;
pub mod structure;
#[cfg(test)]
mod test_fixtures;

/// What the examples of the documentation prove needs with. Not for use;
/// nothing here is stable.
#[doc(hidden)]
pub mod __private;

#[doc = include_str!("composition_diagnostics.md")]
pub use nitori_driver_macros::composition;
pub use nitori_driver_macros::{export_needs, part, reexport_declarations};

#[doc(hidden)]
pub use nitori_driver_macros::{
    __composition_finish, __composition_parts, __composition_with_driver,
};

#[doc(hidden)]
#[macro_export]
macro_rules! __collect_declarations {
    (@chunk $step:ident [[$($callback:tt)+] $($remaining:tt)*] [$($answers:tt)*]) => {
        $($callback)+! {
            [$crate::__collect_declarations]
            [@chunk_next $step [$($remaining)*] [$($answers)*]]
        }
    };
    (@chunk_next $step:ident [] [$($answers:tt)*] $answer:tt) => {
        macro_rules! $step {
            ($next:tt $state:tt $before:tt) => {
                $crate::__collect_declarations! { @concat $next $state $before [$($answers)* $answer] }
            };
        }
    };
    (@chunk_next $step:ident $remaining:tt [$($answers:tt)*] $answer:tt) => {
        $crate::__collect_declarations! { @chunk $step $remaining [$($answers)* $answer] }
    };
    (@join $step:ident [$child:ident $($remaining:tt)*] [$($answers:tt)*]) => {
        $child! {
            [$crate::__collect_declarations]
            [@join $step [$($remaining)*]]
            [$($answers)*]
        }
    };
    (@join $step:ident [] [$($answers:tt)*]) => {
        macro_rules! $step {
            ($next:tt $state:tt $before:tt) => {
                $crate::__collect_declarations! { @concat $next $state $before [$($answers)*] }
            };
        }
    };
    (@concat [$($next:tt)+] [$($state:tt)*] [$($before:tt)*] [$($added:tt)*]) => {
        $($next)+! { $($state)* [$($before)* $($added)*] }
    };
    (@finish [$($finish:tt)+] [$($input:tt)*] [$child:ident $($remaining:tt)*] [$($answers:tt)*]) => {
        $child! {
            [$crate::__collect_declarations]
            [@finish [$($finish)+] [$($input)*] [$($remaining)*]]
            [$($answers)*]
        }
    };
    (@finish [$($finish:tt)+] [$($input:tt)*] [] [$($answers:tt)*]) => {
        $($finish)+! { $($input)* [$($answers)*] }
    };
    (
        [$($finish:tt)+] [$($input:tt)*] [$($answers:tt)*];
        [$($callback:tt)+] $($remaining:tt)*
    ) => {
        $($callback)+! {
            [$crate::__collect_declarations]
            [@accept [$($finish)+] [$($input)*] [$($answers)*] [$($remaining)*]]
        }
    };
    (
        @accept [$($finish:tt)+] [$($input:tt)*] [$($answers:tt)*] [$($remaining:tt)*]
        $answer:tt
    ) => {
        $crate::__collect_declarations! { [$($finish)+] [$($input)*] [$($answers)* $answer]; $($remaining)* }
    };
    ([$($finish:tt)+] [$($input:tt)*] [$($answers:tt)*];) => {
        $($finish)+! { $($input)* [$($answers)*] }
    };
}
