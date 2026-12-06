//! Constructors selected by the composition for a new node.

use crate::{
    call::{Composition, ContextOf, PartsOf, RootMut, RootOf},
    component::ArgsOf,
    structure::{KeyAddress, KindFor, NodeKind},
};

/// Builds the root from its initial state and the parts' arguments.
#[doc(hidden)]
pub trait BuildRoot<Q: Composition> {
    /// Builds the root before its driver is created.
    fn construct(
        start: &mut <RootOf<Q> as NodeKind>::Start,
        args: &ArgsOf<PartsOf<Q>>,
    ) -> <RootOf<Q> as KindFor<PartsOf<Q>>>::Data;
}

/// Builds a child using its key and the ancestors that already exist.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "the kind `{K}` needs a declared child constructor under `{Q}`",
    note = "export a `build child` plan and select it with `build [Plan]` in kind_tables"
)]
pub trait BuildChild<Q: Composition, K: KindFor<PartsOf<Q>>> {
    /// Builds the row that will be placed at `at`. Only a missing parent gives `None`.
    fn construct(
        root: RootMut<'_, Q>,
        at: &KeyAddress<RootOf<Q>, K>,
        start: &mut K::Start,
        args: &ArgsOf<PartsOf<Q>>,
        context: &mut ContextOf<Q>,
    ) -> Option<K::Data>;
}

#[doc(hidden)]
#[macro_export]
macro_rules! __compose_construction_plan {
    (
        [[[$($g_decl_trail:tt)*] [$($g_decl_lead:tt)*] [$($g_args_lead:tt)*] [$($g_where:tt)*] [$g_end:ty]]; $q:ty; $vis:vis]
        root [$plan:ident] on [$kind:ty] {
            |$start:ident, $args:ident| $body:block
        }
    ) => {
        /// Constructs the declared root row.
        $vis struct $plan;

        impl<$($g_decl_trail)*> $crate::driver::BuildRoot<$q> for $plan
        where $($g_where)*
        {
            fn construct(
                $start: &mut <$kind as $crate::structure::NodeKind>::Start,
                $args: &$crate::component::ArgsOf<$crate::call::PartsOf<$q>>,
            ) -> <$kind as $crate::structure::KindFor<$crate::call::PartsOf<$q>>>::Data $body
        }
    };
    (
        [[[$($g_decl_trail:tt)*] [$($g_decl_lead:tt)*] [$($g_args_lead:tt)*] [$($g_where:tt)*] [$g_end:ty]]; $q:ty; $vis:vis]
        child [$plan:ident] on [$kind:ty] {
            |$root:ident, $at:ident, $start:ident, $args:ident, $context:ident| $body:block
        }
    ) => {
        /// Constructs the declared child row.
        $vis struct $plan;

        impl<$($g_decl_trail)*> $crate::driver::BuildChild<$q, $kind> for $plan
        where $($g_where)*
        {
            fn construct(
                #[allow(unused_mut)] mut $root: $crate::call::RootMut<'_, $q>,
                $at: &$crate::structure::KeyAddress<$crate::call::RootOf<$q>, $kind>,
                $start: &mut <$kind as $crate::structure::NodeKind>::Start,
                $args: &$crate::component::ArgsOf<$crate::call::PartsOf<$q>>,
                $context: &mut $crate::call::ContextOf<$q>,
            ) -> Option<<$kind as $crate::structure::KindFor<$crate::call::PartsOf<$q>>>::Data> $body
        }
    };
}
