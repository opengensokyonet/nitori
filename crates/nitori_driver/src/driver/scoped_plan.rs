//! Static field projections for operations that use several branches of the tree.
//!
//! A scoped phase and a reaction binding cannot depend on one another.
//!
//! ```compile_fail,E0391
//! #![feature(impl_trait_in_assoc_type)]
//! use nitori_driver::{
//!     __private::calls::StillClock,
//!     component::Part,
//!     __migration_composition,
//!     driver::ScopedNeed,
//!     id::Numbered,
//!     need::{Pos, View},
//!     nitori_hetero::{List, list::List0},
//!     react::{Reaction, ReactionPoint, ReactsTo},
//!     structure::{NodeKind, Share},
//! };
//!
//! #[derive(Numbered)]
//! struct Root;
//! impl NodeKind for Root { type Children = List0; }
//! struct Q;
//!
//! #[derive(Numbered)]
//! struct Changed;
//! impl ReactionPoint for Changed { type Payload<'a> = (); }
//!
//! struct Observe;
//! impl Reaction<Changed> for Observe {
//!     type Needs = ScopedNeed<Q, Root, Notify>;
//!     fn run<P: Pos>(_: View<'_, Self::Needs, P>, _: ()) {}
//! }
//!
//! #[derive(Numbered)]
//! struct Observer;
//! impl<L> Part<L> for Observer {
//!     type Args = ();
//!     type Shares = List![Share<Root, List0, List0, List![ReactsTo<Changed, Observe>]>];
//! }
//!
//! macro_rules! observer {
//!     ([$($callback:tt)+] ($($state:tt)*) ()) => {
//!         $($callback)+! { $($state)* => [] }
//!     };
//!     (operations [$($callback:tt)+] ($($state:tt)*) ()) => {
//!         $($callback)+! { $($state)* => [
//!             build root [BuildRoot] on [Root] {
//!                 |_start, _args| { RootStorage::from_fields() }
//!             }
//!             scoped [Notify] [NotifyLoan<'a>] on [Root] {
//!                 phases { fire => [FireChanged] }
//!             }
//!             reaction [FireChanged] [ChangedLoan] point [Changed] on [Root] from_scoped {
//!                 [Observe] with [Notify]
//!             }
//!         ] }
//!     };
//! }
//!
//! __migration_composition! {
//!     impl for Q: Root, List![Observer], StillClock, u8;
//!     root_view RootView, RootWakers from RootStorage { [observer]() }
//!     operations Ops { [observer]() }
//!     component_rows Rows { RootStorage for [Root] { [observer]() } }
//!     kind_tables Pack, Tables { root: Root [(), ()] }
//!     root_build [BuildRoot]
//! }
//! ```

use crate::{call::Composition, structure::NodeKind};

/// The depth of a plan's declared dependencies at this composition and kind.
#[doc(hidden)]
pub trait PlanDepth<Q: Composition, K: NodeKind> {
    /// Zero for a leaf, otherwise one more than its deepest dependency.
    const DEPTH: usize;
}

#[doc(hidden)]
#[macro_export]
macro_rules! __compose_scoped_plan {
    (
        [$composition:ty; $visibility:vis]
        [$plan:ident] [$loan:ident<$lifetime:lifetime>] on [$kind:ty] {
            phases { $($name:ident => [$phase:ty] $(needs [$needs:ty])?),+ $(,)? }
        }
    ) => {
        /// Runs the short loans declared for this operation.
        $visibility struct $plan;

        $crate::__compose_scoped_plan!(@depth [$composition, $kind, $plan] [$($phase),+]);

        /// Borrows the selected node for a sequence of declared loans.
        $visibility struct $loan<$lifetime> {
            root: $crate::call::RootMut<$lifetime, $composition>,
            at: $crate::structure::KeyAddress<$crate::call::RootOf<$composition>, $kind>,
            context: &$lifetime mut $crate::call::ContextOf<$composition>,
        }

        impl $loan<'_> {
            $(
                #[doc = concat!("Runs the `", stringify!($name), "` phase with a short loan.")]
                ///
                /// The enclosing loan selected a live node, so the phase always
                /// lends; a plan that cannot is a declaration error and panics.
                pub fn $name<R>(
                    &mut self,
                    f: impl for<'phase> FnOnce(
                        $crate::__compose_scoped_plan!(
                            @view [$composition, $kind, $phase, 'phase] $([$needs])?
                        ),
                    ) -> R,
                ) -> R {
                    $crate::__compose_scoped_plan!(
                        @lend [$composition, $kind, $phase] [self, f] $([$needs])?
                    )
                }
            )+
        }

        impl $crate::driver::GeneratedProjection for $plan {}

        impl $crate::driver::ScopedProjection<$kind, $plan> for $composition {
            type Loan<'a> = $loan<'a>;

            fn project<'a>(
                $crate::driver::Projection { root, at, context }: $crate::driver::Projection<'a, '_, $composition, $kind>,
            ) -> ::core::option::Option<Self::Loan<'a>> {
                $crate::structure::resolve_node(&root, at.route())?;
                Some($loan { root, at: at.clone(), context })
            }
        }
    };
    (@leaf [$q:ty, $kind:ty, $plan:ty]) => {
        impl $crate::driver::PlanDepth<$q, $kind> for $plan {
            const DEPTH: usize = 0;
        }
    };
    (@depth [$q:ty, $kind:ty, $plan:ty] [$($child:ty),*]) => {
        impl $crate::driver::PlanDepth<$q, $kind> for $plan {
            const DEPTH: usize = {
                let deepest = 0;
                $(
                    let depth = <$child as $crate::driver::PlanDepth<$q, $kind>>::DEPTH;
                    let deepest = if depth > deepest { depth } else { deepest };
                )*
                deepest + 1
            };
        }

        const _: usize = <$plan as $crate::driver::PlanDepth<$q, $kind>>::DEPTH;
    };
    (@view [$q:ty, $kind:ty, $phase:ty, $lifetime:lifetime]) => {
        <$phase as $crate::driver::ScopedOperation<$q, $kind>>::View<$lifetime>
    };
    (@view [$q:ty, $kind:ty, $phase:ty, $lifetime:lifetime] [$needs:ty]) => {
        $crate::need::View<$lifetime, $needs, $crate::need::EmptyPos>
    };
    (@lend [$q:ty, $kind:ty, $phase:ty] [$this:ident, $f:ident]) => {{
        let result = <$phase as $crate::driver::ScopedOperation<$q, $kind>>::lend(
            $this.root.reborrow(), &$this.at, $this.context, $f,
        );
        // The enclosing loan selected this node before it lent any phase.
        $crate::driver::expect_live_plan::<$kind, $phase, _>(result, "scoped phase")
    }};
    (@lend [$q:ty, $kind:ty, $phase:ty] [$this:ident, $f:ident] [$needs:ty]) => {{
        let result = <$phase as $crate::call::BindLoan<$q, $kind, $needs>>::bind(
            $this.root.reborrow(), &$this.at, $this.context, $f,
        );
        // The enclosing loan selected this node before it lent any phase.
        $crate::driver::expect_live_plan::<$kind, $phase, _>(result, "scoped phase")
    }};
    (
        [$composition:ty; $visibility:vis]
        [$plan:ident] [$loan:ty] on [$kind:ty] {
            |$root:ident, $at:ident, $context:ident| $projection:block
        }
    ) => {
        /// Borrows the fields selected by the declared tree projection.
        $visibility struct $plan;

        $crate::__compose_scoped_plan!(@leaf [$composition, $kind, $plan]);

        impl $crate::driver::GeneratedProjection for $plan {}

        impl $plan {
            fn project<'a>(
                #[allow(unused_mut)] mut $root: $crate::call::RootMut<'a, $composition>,
                $at: &$crate::structure::KeyAddress<$crate::call::RootOf<$composition>, $kind>,
                $context: &'a mut $crate::call::ContextOf<$composition>,
            ) -> ::core::option::Option<$loan> $projection
        }

        impl $crate::driver::ScopedProjection<$kind, $plan> for $composition {
            type Loan<'a> = $loan;

            fn project<'a>(
                source: $crate::driver::Projection<'a, '_, $composition, $kind>,
            ) -> ::core::option::Option<Self::Loan<'a>> {
                $plan::project(source.root, source.at, source.context)
            }
        }
    };
}

// A scoped firing holds the operation, then borrows each reaction's inputs
// for the duration of that reaction. It can borrow the same field again
// when the preceding reaction has returned.
#[doc(hidden)]
#[macro_export]
macro_rules! __compose_scoped_reactions {
    (
        [$q:ty; $vis:vis] [$runner:ident] [$loan:ident] on [$kind:ty]
        point [$point:ty] scope [$scope:ty] {
            $([$reaction:ty] with [$binding:ty])*
        }
    ) => {
        /// Runs reactions whose loans are bound separately.
        $vis struct $runner;

        impl $crate::driver::FiresReaction for $runner {
            type Point = $point;
        }

        $crate::__compose_scoped_plan!(@depth [$q, $kind, $runner] [$($binding),*]);

        /// A firing at the selected node during one driver operation.
        $vis struct $loan<'a> {
            root: $crate::call::RootMut<'a, $q>,
            at: $crate::structure::KeyAddress<$crate::call::RootOf<$q>, $kind>,
            context: &'a mut $crate::call::ContextOf<$q>,
        }

        impl $loan<'_> {
            /// Runs every declared reaction in order.
            ///
            /// The containing loan has already selected a live anchor. A
            /// binding that fails to lend its inputs is a plan defect and
            /// panics. Reactions represent optional inputs in their views.
            pub fn fire(
                &mut self,
                payload: <$point as $crate::react::Point>::Payload<'_>,
            ) -> ::core::option::Option<()> {
                $crate::driver::check_reaction_order::<
                    $q, $kind, $point, $scope, $crate::nitori_hetero::List![$($reaction),*]
                >();
                $(
                    let result = <$binding as $crate::call::BindLoan<
                        $q, $kind, <$reaction as $crate::react::Reaction<$point>>::Needs
                    >>::bind(
                        self.root.reborrow(),
                        &self.at,
                        self.context,
                        |view| <$reaction as $crate::react::Reaction<$point>>::run::<
                            $crate::need::EmptyPos
                        >(view, payload),
                    );
                    $crate::driver::expect_live_plan::<$kind, $binding, _>(result, "scoped reaction");
                )*
                Some(())
            }
        }

        impl $crate::driver::GeneratedProjection for $runner {}

        impl $crate::driver::ScopedProjection<$kind, $runner> for $q {
            type Loan<'a> = $loan<'a>;

            fn project<'a>(
                $crate::driver::Projection { root, at, context }: $crate::driver::Projection<'a, '_, $q, $kind>,
            ) -> ::core::option::Option<Self::Loan<'a>> {
                $crate::structure::resolve_node(&root, at.route())?;
                Some($loan { root, at: at.clone(), context })
            }
        }
    };
}
