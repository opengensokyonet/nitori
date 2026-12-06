//! Static field projections for operations that use several branches of the tree.
//!
//! A reaction firing cannot require itself again through a short-loan branch.
//!
//! ```compile_fail
//! #![feature(impl_trait_in_assoc_type)]
//! use nitori_driver::{
//!     __private::calls::StillClock,
//!     component::Part,
//!     composition, export_needs,
//!     id::Numbered,
//!     need::{Fire, Pos, SequentialNeeds, View},
//!     nitori_hetero::{List, list::List0},
//!     part,
//!     react::{Reaction, ReactionPoint},
//!     structure::NodeKind,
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
//! #[export_needs]
//! impl Reaction<Changed> for Observe {
//!     type Needs = SequentialNeeds<List![Fire<Changed>]>;
//!     fn run<P: Pos>(_: View<'_, Self::Needs, P>, _: ()) {}
//! }
//!
//! #[derive(Numbered)]
//! struct Observer;
//! part! {
//!     impl<L> Part<L> for Observer {
//!         type Args = ();
//!         components [];
//!         reactions [Root: [Changed => Observe]];
//!     }
//! }
//!
//! composition! {
//!     impl for Q: Root, StillClock, u8;
//!     parts [Observer];
//!     views { RootView for Root; }
//!     scoped { notify [Notify] on [Root] needs [Fire<Changed>]; }
//! }
//! ```

#[doc(hidden)]
#[macro_export]
macro_rules! __compose_scoped_plan {
    (
        [[[$($g_decl_trail:tt)*] [$($g_decl_lead:tt)*] [$($g_args_lead:tt)*] [$($g_where:tt)*] [$g_end:ty]]; $composition:ty; $visibility:vis]
        [$plan:ident] [$loan:ty] on [$kind:ty] {
            |$root:ident, $at:ident, $context:ident| $projection:block
        }
    ) => {
        /// Borrows the fields selected by the declared tree projection.
        $visibility struct $plan;

        impl $crate::driver::GeneratedProjection for $plan {}

        impl $plan {
            fn project<'a $($g_decl_lead)*>(
                #[allow(unused_mut)] mut $root: $crate::call::RootMut<'a, $composition>,
                $at: &$crate::structure::KeyAddress<$crate::call::RootOf<$composition>, $kind>,
                $context: &'a mut $crate::call::ContextOf<$composition>,
            ) -> ::core::option::Option<$loan>
            where $($g_where)*
            $projection
        }

        impl<$($g_decl_trail)*> $crate::driver::ScopedProjection<$kind, $plan> for $composition
        where $($g_where)*
        {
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
        [[[$($g_decl_trail:tt)*] [$($g_decl_lead:tt)*] [$($g_args_lead:tt)*] [$($g_where:tt)*] [$g_end:ty]]; $q:ty; $vis:vis]
        [$runner:ident] [$loan:ident] on [$kind:ty]
        point [$point:ty] scope [$scope:ty] {
            $([$reaction:ty] with [$binding:ty])*
        }
    ) => {
        /// Runs reactions whose loans are bound separately.
        $vis struct $runner;

        /// A firing at the selected node during one driver operation.
        $vis struct $loan<'a $($g_decl_lead)*>
        where $($g_where)*
        {
            root: $crate::call::RootMut<'a, $q>,
            at: $crate::structure::KeyAddress<$crate::call::RootOf<$q>, $kind>,
            context: &'a mut $crate::call::ContextOf<$q>,
        }

        impl<$($g_decl_trail)*> $loan<'_ $($g_args_lead)*>
        where $($g_where)*
        {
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
                            <$binding as $crate::call::BindLoan<
                                $q, $kind, <$reaction as $crate::react::Reaction<$point>>::Needs
                            >>::Position
                        >(view, payload),
                    );
                    $crate::driver::expect_live_plan::<$kind, $binding, _>(result, "scoped reaction");
                )*
                Some(())
            }
        }

        impl $crate::driver::GeneratedProjection for $runner {}

        impl<$($g_decl_trail)*> $crate::driver::ScopedProjection<$kind, $runner> for $q
        where $($g_where)*
        {
            type Loan<'a> = $loan<'a $($g_args_lead)*>;

            fn project<'a>(
                $crate::driver::Projection { root, at, context }: $crate::driver::Projection<'a, '_, $q, $kind>,
            ) -> ::core::option::Option<Self::Loan<'a>> {
                $crate::structure::resolve_node(&root, at.route())?;
                Some($loan { root, at: at.clone(), context })
            }
        }
    };
}
