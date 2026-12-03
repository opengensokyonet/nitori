//! The old named children operation used by the migration bridge.

/// Migration compatibility. Remove at the end of phase 3.
#[doc(hidden)]
#[macro_export]
macro_rules! __migration_children_operation {
    (
        [$q:ty; $vis:vis $ops:ident]
        $name:ident [$plan:ident] [$scope:ident]
            on [$kind:ty] via [$([$parent:ty => $child:ty])*]
            children [$member:ty, $key:ty]
            [$union:ident] { $($branches:tt)* }
        $($tail:tt)*
    ) => {
        $crate::driver::compile_loans!(
            $vis $union [storage <$member as $crate::structure::KindFor<
                $crate::call::PartsOf<$q>
            >>::Data] { $($branches)* }
        );

        struct $plan;

        $crate::__compose_scoped_plan!(@leaf [$q, $kind, $plan]);

        /// Migration compatibility. Remove at the end of phase 3.
        #[doc(hidden)]
        $vis struct $scope<'a> {
            children: $crate::structure::ChildMut<
                'a, <$crate::structure::SlotVec<$key, $member> as $crate::structure::ChildEntry>::Storage,
                $member, $crate::call::PartsOf<$q>,
            >,
        }

        impl $scope<'_> {
            /// The keys of the members in storage order.
            pub fn keys(&self) -> impl Iterator<Item = &$key> {
                self.children.borrow().handles()
                    .filter_map(|handle| self.children.key(handle))
            }

            /// Runs the closure on each member in storage order.
            pub fn for_each_mut(&mut self, mut f: impl FnMut(&$key, $union<'_>)) {
                for (key, node) in self.children.reborrow().iter_mut() {
                    f(key, $union::from_storage(node.data));
                }
            }
        }

        impl $crate::driver::GeneratedProjection for $plan {}

        impl $crate::driver::ScopedProjection<$kind, $plan> for $q {
            type PlanOrigin = $crate::driver::BridgePlan;
            type Loan<'a> = $scope<'a>;

            fn project<'a>(
                $crate::driver::Projection { root, at, context: _ }:
                    $crate::driver::Projection<'a, '_, $q, $kind>,
            ) -> Option<Self::Loan<'a>> {
                let address = $crate::structure::resolve_node(&root, at.route())?;
                let node = root.into_parts();
                $(
                    let step = $crate::driver::operation_step::<$parent, $child, _, _>(node, address, false)?;
                    let node = step.child;
                    let address = step.below;
                )*
                let _: $crate::structure::Address<$kind> = address;
                if address.below_here().is_some() {
                    return None;
                }
                let children = $crate::driver::child_storage::<$kind, $member, _, _>(node);
                Some($scope { children })
            }
        }

        impl $ops<'_> {
            /// Migration compatibility. Remove at the end of phase 3.
            #[doc(hidden)]
            pub fn $name<R>(
                &mut self,
                at: &$crate::structure::KeyAddress<$crate::call::RootOf<$q>, $kind>,
                f: impl for<'a> FnOnce($scope<'a>) -> R,
            ) -> Result<Option<R>, $crate::driver::OperateError> {
                self.driver.run_scoped::<$kind, $plan, R>(at, f)
            }
        }

        $crate::__compose_operations!(@register [$q; $vis $ops; migration] $($tail)*);
    };
}
