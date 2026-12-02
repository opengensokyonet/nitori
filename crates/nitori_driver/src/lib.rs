#![no_std]
#![feature(associated_type_defaults)]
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
pub mod component;
pub mod driver;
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
pub use nitori_driver_macros::{export_needs, part};

#[doc(hidden)]
pub use nitori_driver_macros::{
    __composition_finish, __composition_parts, __migration_bind_loan, __migration_export_shares,
    __migration_lend,
};

#[doc(hidden)]
#[macro_export]
macro_rules! __collect_declarations {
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
