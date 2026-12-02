//! Plans that borrow the declared fields of a component operation.

#[doc(hidden)]
#[macro_export]
macro_rules! __compose_component_plan {
    (
        [$q:ty; $vis:vis]
        [$plan:ident] owner [$owner:ty] state [$component:ty] on [$kind:ty] {
            |$root:ident, $at:ident, $context:ident| $projection:block
        }
    ) => {
        /// Projects the state and inputs of the component's wake and end operations.
        $vis struct $plan;

        impl $crate::driver::GeneratedProjection for $plan {}

        impl $plan {
            fn project<'a>(
                #[allow(unused_mut)] mut $root: $crate::call::RootMut<'a, $q>,
                $at: &$crate::structure::KeyAddress<$crate::call::RootOf<$q>, $kind>,
                $context: &'a mut $crate::call::ContextOf<$q>,
            ) -> ::core::option::Option<$crate::component::ComponentView<
                'a, $component,
                <$component as $crate::component::Component<
                    $owner, $crate::call::PartsOf<$q>, $kind
                >>::Needs,
                $crate::need::EmptyPos,
            >> $projection
        }

        impl $crate::call::ComponentProjection<$kind, $plan, $owner, $component> for $q {
            $crate::__compose_component_plan!(@types [$q, $kind, $owner, $component]);

            fn project<'a>(
                source: $crate::driver::Projection<'a, '_, $q, $kind>,
            ) -> ::core::option::Option<$crate::__compose_component_plan!(@view 'a, $component)> {
                $plan::project(source.root, source.at, source.context)
            }
        }
    };
    (@types [$q:ty, $kind:ty, $owner:ty, $component:ty]) => {
        type Needs = <$component as $crate::component::Component<
            $owner, $crate::call::PartsOf<$q>, $kind
        >>::Needs;
    };
    (@view $lifetime:lifetime, $component:ty) => {
        $crate::component::ComponentView<
            $lifetime, $component, Self::Needs, $crate::need::EmptyPos
        >
    };
    (
        [$q:ty; $vis:vis]
        [$plan:ident] [$union:ident] owner [$owner:ty] state [$component:ty]
        on [$kind:ty] from [$source:ty] $(output [$output:ident])? {
            $method:ident $branch:ident { mut $state:ident : $state_ty:ty $(,)? }
        }
    ) => {
        $crate::driver::compile_loans!(
            $vis $union [@state $source] { $method $branch { mut $state: $state_ty } }
        );

        /// Borrows the state of the component's wake and end operations.
        $vis struct $plan;

        impl $crate::driver::GeneratedProjection for $plan {}

        impl $crate::call::ComponentProjection<$kind, $plan, $owner, $component> for $q {
            $crate::__compose_component_plan!(@types [$q, $kind, $owner, $component]);

            fn project<'a>(
                source: $crate::driver::Projection<'a, '_, $q, $kind>,
            ) -> ::core::option::Option<$crate::__compose_component_plan!(@view 'a, $component)> {
                #[allow(unused_imports)]
                use $crate::driver::OperationRow as _;
                let state: &'a mut $state_ty = <$source>::__project_components(source)?.$state;
                Some($crate::component::ComponentView {
                    state,
                    needs: $crate::__compose_operations!(@values [$($output)?] []),
                })
            }
        }
    };
    (
        [$q:ty; $vis:vis]
        [$plan:ident] [$union:ident] owner [$owner:ty] state [$component:ty]
        on [$kind:ty] from [$source:ty] $(output [$output:ident])? {
            $method:ident $branch:ident {
                mut $state:ident : $state_ty:ty
                $(, $mode:ident $($field:ident).+ $(as $binding:ident)? : $ty:ty)*
                $(,)?
            }
        }
    ) => {
        $crate::driver::compile_loans!(
            $vis $union [@project $source] {
                $method $branch {
                    mut $state : $state_ty
                    $(, $mode $($field).+ $(as $binding)? : $ty)*
                }
            }
        );

        /// Borrows the state and inputs of the component's wake and end operations.
        $vis struct $plan;

        $crate::__compose_operations!(@loan_kind [$crate::__compose_component_plan] [
            [$q; $kind; $plan; $owner; $component]
            [$union; $method; $branch]
            |fields| $crate::component::ComponentView {
                state: fields.$state,
                needs: $crate::__compose_operations!(
                    @values [$($output)?]
                    [$($crate::__compose_operations!(@argument [fields] [$($field).+] [$($binding)?])),*]
                ),
            }
        ]; $($mode)*);
    };
    (
        @project [
            [$q:ty; $kind:ty; $plan:ident; $owner:ty; $component:ty]
            [$union:ident; $method:ident; $branch:ident]
            |$fields:ident| $view:expr
        ]
    ) => {
        impl $crate::driver::GeneratedProjection for $plan {}

        impl $crate::call::ComponentProjection<$kind, $plan, $owner, $component> for $q {
            $crate::__compose_component_plan!(@types [$q, $kind, $owner, $component]);

            fn project<'a>(
                $crate::driver::Projection { root, at, context }:
                    $crate::driver::Projection<'a, '_, $q, $kind>,
            ) -> ::core::option::Option<$crate::__compose_component_plan!(@view 'a, $component)> {
                let source = <$q as $crate::driver::OperationView<$kind>>::view(root, at, context)?;
                let $fields = $branch::__project_view(source);
                Some($view)
            }
        }
    };
    (
        @with_clone [
            [$q:ty; $kind:ty; $plan:ident; $owner:ty; $component:ty]
            [$union:ident; $method:ident; $branch:ident]
            |$fields:ident| $view:expr
        ]
    ) => {
        impl $crate::call::BindComponent<$q, $kind, $owner, $component> for $plan {
            fn bind<R>(
                root: $crate::call::RootMut<'_, $q>,
                at: &$crate::structure::KeyAddress<$crate::call::RootOf<$q>, $kind>,
                context: &mut $crate::call::ContextOf<$q>,
                f: impl for<'a> FnOnce($crate::component::ComponentView<
                    'a, $component,
                    <$component as $crate::component::Component<
                        $owner, $crate::call::PartsOf<$q>, $kind
                    >>::Needs,
                    $crate::need::EmptyPos,
                >) -> R,
            ) -> Option<R> {
                let source = <$q as $crate::driver::OperationView<$kind>>::view(root, at, context)?;
                $crate::__compose_operations!(@with_clone [
                    [source $fields; $union, $method, $branch] { Some(f($view)) }
                ])
            }
        }
    };
}
