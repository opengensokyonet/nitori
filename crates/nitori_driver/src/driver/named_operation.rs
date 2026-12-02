//! Composition-specific external operations declared by the parts.

use core::marker::PhantomData;

use super::{
    Driver, OperateError,
    operate::{checked_plan_result, missing_live_plan},
};
use crate::{
    call::{Composition, ContextOf, RootMut, RootOf},
    need::{Need, Pos},
    structure::{KeyAddress, NodeKind},
};

/// The external operations generated for a composition.
#[doc(hidden)]
pub trait OperationSet: Composition {
    /// The operations available on this driver.
    type Operations<'a>;

    /// Borrows the driver for using one of its declared operations.
    fn operations(driver: &mut Driver<Self>) -> Self::Operations<'_>;
}

/// The selected local field and the peer fields under the same key.
pub struct MatchedPeers<'a, Local, Peer> {
    /// The shared local field.
    pub local: &'a Local,
    /// The peer fields of the declared kind, in tree order.
    pub peers: alloc::vec::Vec<&'a mut Peer>,
}

/// Empty storage for the generated list of borrowed peer fields.
#[doc(hidden)]
pub fn peer_fields<T>() -> alloc::vec::Vec<T> {
    alloc::vec::Vec::new()
}

/// The inputs of one generated projection.
#[doc(hidden)]
pub struct Projection<'a, 'route, Q: Composition, K: NodeKind> {
    /// The live node tree.
    pub root: RootMut<'a, Q>,
    /// The address from which the operation starts.
    pub at: &'route KeyAddress<RootOf<Q>, K>,
    /// The clock and pending wakes and requests of the current driver batch.
    pub context: &'a mut ContextOf<Q>,
}

/// Marks a projection declared by the composition macro.
#[doc(hidden)]
pub trait GeneratedProjection {}

/// A static projection generated for a named operation.
#[doc(hidden)]
pub trait ScopedProjection<K: NodeKind, Plan>: Composition {
    /// The concrete view of the operation's fields or phases.
    type Loan<'a>;

    /// Selects the inputs without running the caller. Only a missing anchor gives `None`.
    fn project<'a>(source: Projection<'a, '_, Self, K>) -> Option<Self::Loan<'a>>;
}

/// A named operation with a view borrowed directly from generated storage.
#[doc(hidden)]
pub trait ScopedOperation<Q: Composition, K: NodeKind> {
    /// The operation's short view.
    type View<'a>;

    /// Lends at the selected address. Returns `None` only if the anchor node
    /// is absent. Optional fields or members belong in the view.
    fn lend<R>(
        root: RootMut<'_, Q>,
        at: &KeyAddress<RootOf<Q>, K>,
        context: &mut ContextOf<Q>,
        f: impl for<'a> FnOnce(Self::View<'a>) -> R,
    ) -> Option<R>;
}

// Index by the composition and require a generated marker so a hand-written
// binding can implement ScopedOperation directly, including for generic Q.
impl<Q, K, P> ScopedOperation<Q, K> for P
where
    Q: ScopedProjection<K, P>,
    K: NodeKind,
    P: GeneratedProjection,
{
    type View<'a> = Q::Loan<'a>;

    fn lend<R>(
        mut root: RootMut<'_, Q>,
        at: &KeyAddress<RootOf<Q>, K>,
        context: &mut ContextOf<Q>,
        f: impl for<'a> FnOnce(Self::View<'a>) -> R,
    ) -> Option<R> {
        let result = Q::project(Projection {
            root: root.reborrow(),
            at,
            context,
        })
        .map(f);
        checked_plan_result::<Q, K, P, _>(&root, at, result, "scoped operation")
    }
}

/// The view of a declared operation when it is used by a call.
#[allow(clippy::type_complexity)]
pub struct ScopedNeed<Q, K, P>(PhantomData<fn() -> (Q, K, P)>);

impl<Q: Composition, K: NodeKind, P: ScopedOperation<Q, K> + 'static> Need for ScopedNeed<Q, K, P> {
    type View<'a, Position: Pos> = P::View<'a>;
}

impl<Q: Composition, K: NodeKind, P: ScopedOperation<Q, K> + 'static>
    crate::call::BindLoan<Q, K, ScopedNeed<Q, K, P>> for P
{
    fn bind<R>(
        root: RootMut<'_, Q>,
        at: &KeyAddress<RootOf<Q>, K>,
        context: &mut ContextOf<Q>,
        f: impl for<'a> FnOnce(P::View<'a>) -> R,
    ) -> Option<R> {
        P::lend(root, at, context, f)
    }
}

impl<Q: Composition + OperationSet> Driver<Q> {
    /// Accesses this composition's declared external operations by name.
    ///
    /// The operations use the same batch boundary and errors as
    /// [`operate`](Driver::operate). Each returns `Ok(None)` only for an
    /// absent node. A panic in an operation or its closure stops the driver.
    pub fn operate_named(&mut self) -> Q::Operations<'_> {
        Q::operations(self)
    }
}

impl<Q: Composition> Driver<Q> {
    /// Runs a compiled operation with the driver's ordinary batch boundary.
    #[doc(hidden)]
    pub fn run_scoped<K: NodeKind, P: ScopedOperation<Q, K>, R>(
        &mut self,
        at: &KeyAddress<RootOf<Q>, K>,
        f: impl for<'a> FnOnce(P::View<'a>) -> R,
    ) -> Result<Option<R>, OperateError> {
        self.operate_at(at, |core| {
            core.read_clock();
            P::lend(core.root.view_root_mut(), at, &mut core.cx, f)
                .unwrap_or_else(|| missing_live_plan::<K, P>("named operation"))
        })
    }
}

#[macro_export]
#[doc(hidden)]
macro_rules! __compose_operations {
    ([$q:ty; $vis:vis $ops:ident] [$([$($declarations:tt)*])*]) => {
        /// The operations declared by the parts of this composition.
        $vis struct $ops<'d> {
            driver: &'d mut $crate::driver::Driver<$q>,
        }

        impl $crate::driver::OperationSet for $q {
            type Operations<'d> = $ops<'d>;

            fn operations(driver: &mut $crate::driver::Driver<Self>) -> Self::Operations<'_> {
                $ops { driver }
            }
        }

        $($crate::__compose_operations!(@register [$q; $vis $ops] $($declarations)*);)*
    };
    (@register $target:tt) => {};
    (
        @register [$q:ty; $vis:vis $ops:ident]
        reaction [$runner:ident] [$loan:ident] point [$point:ty] on [$kind:ty]
        from [$source:ty] migration_reaction [$reaction:ty] {
            |$view:ident, $payload:ident| $body:block
        }
        $($tail:tt)*
    ) => {
        /// Migration compatibility. Remove at the end of phase 3.
        #[doc(hidden)]
        $vis struct $loan<'a> {
            view: <$q as $crate::driver::OperationView<$kind>>::View<'a>,
        }
        impl<'a> $loan<'a> {
            /// Supplies the view already borrowed by the enclosing operation.
            pub fn from_view(view: <$q as $crate::driver::OperationView<$kind>>::View<'a>) -> Self {
                Self { view }
            }
        }

        /// Migration compatibility. Remove at the end of phase 3.
        #[doc(hidden)]
        $vis struct $runner;

        impl $crate::driver::ReactionPlan for $runner {
            type Point = $point;
            type Loan<'a> = $loan<'a>;

            fn run(loan: &mut Self::Loan<'_>, $payload: <$point as $crate::react::Point>::Payload<'_>) {
                $crate::driver::check_reactions::<$q, $kind, $point, $crate::nitori_hetero::List![$reaction]>();
                let $view = &mut loan.view;
                $body
            }
        }

        $crate::__compose_operations!(@register [$q; $vis $ops] $($tail)*);
    };

    (
        @register [$q:ty; $vis:vis $ops:ident]
        call [$marker:ty] needs [$base:ty] on [$kind:ty] {
            |$root:ident, $at:ident, $context:ident, $f:ident| $body:block
        }
        $($tail:tt)*
    ) => {
        $crate::__migration_bind_loan! {
            impl for $q; [$kind] [$marker] [$base]
            { |$root, $at, $context, $f| $body }
        }

        $crate::__compose_operations!(@register [$q; $vis $ops] $($tail)*);
    };

    (
        @register [$q:ty; $vis:vis $ops:ident]
        build $mode:ident [$plan:ident] on [$kind:ty] $body:tt
        $($tail:tt)*
    ) => {
        $crate::__compose_construction_plan!([$q; $vis] $mode [$plan] on [$kind] $body);
        $crate::__compose_operations!(@register [$q; $vis $ops] $($tail)*);
    };
    (
        @register [$q:ty; $vis:vis $ops:ident]
        component [$plan:ident] owner [$owner:ty] state [$component:ty]
        on [$kind:ty] $body:tt
        $($tail:tt)*
    ) => {
        $crate::__compose_component_plan!([$q; $vis] [$plan] owner [$owner] state [$component]
            on [$kind] $body);
        $crate::__compose_operations!(@register [$q; $vis $ops] $($tail)*);
    };
    (
        @register [$q:ty; $vis:vis $ops:ident]
        component [$plan:ident] [$union:ident] owner [$owner:ty] state [$component:ty]
        on [$kind:ty] from [$source:ty] $(output [$output:ident])? { $($branch:tt)* }
        $($tail:tt)*
    ) => {
        $crate::__compose_component_plan!(
            [$q; $vis] [$plan] [$union] owner [$owner] state [$component]
            on [$kind] from [$source] $(output [$output])? { $($branch)* }
        );
        $crate::__compose_operations!(@register [$q; $vis $ops] $($tail)*);
    };
    (@register $target:tt handler $($declaration:tt)+) => {
        $crate::__compose_operations!(@register $target call $($declaration)+);
    };
    (
        @register [$q:ty; $vis:vis $ops:ident]
        scoped $($name:ident)? [$plan:ident] $loan:tt on [$kind:ty] $projection:tt
        $($tail:tt)*
    ) => {
        $crate::__compose_scoped_plan!([$q; $vis] [$plan] $loan on [$kind] $projection);
        $crate::__compose_operations!(@scoped_method [$q; $ops] [$($name)?] [$kind; $plan]);
        $crate::__compose_operations!(@register [$q; $vis $ops] $($tail)*);
    };
    (@scoped_method [$q:ty; $ops:ident] [] [$kind:ty; $plan:ty]) => {};
    (@scoped_method [$q:ty; $ops:ident] [$name:ident] [$kind:ty; $plan:ty]) => {
        impl $ops<'_> {
            #[doc = concat!("Runs the declared `", stringify!($name), "` operation.")]
            pub fn $name<R>(
                &mut self,
                at: &$crate::structure::KeyAddress<$crate::call::RootOf<$q>, $kind>,
                f: impl for<'a> FnOnce(
                    <$plan as $crate::driver::ScopedOperation<$q, $kind>>::View<'a>
                ) -> R,
            ) -> Result<Option<R>, $crate::driver::OperateError> {
                self.driver.run_scoped::<$kind, $plan, R>(at, f)
            }
        }
    };
    (
        @register [$q:ty; $vis:vis $ops:ident]
        peers [$plan:ident] on [$kind:ty] root [$root:ty]
            stores [$($stores:tt)*]
            local [$local_store:ident; $local:ident: $local_ty:ty]
            peer [$peer_store:ident; $group:ty => $peer:ty; $peer_field:ident: $peer_ty:ty]
            point [$point:ty] reactions [$($reaction:ty),* $(,)?]
        $($tail:tt)*
    ) => {
        /// The declared operation that borrows a field and its matched peers.
        $vis struct $plan;

        $crate::__compose_scoped_plan!(@leaf [$q, $kind, $plan]);

        impl $crate::driver::GeneratedProjection for $plan {}

        impl $crate::driver::ScopedProjection<$kind, $plan> for $q {
            type Loan<'a> = $crate::driver::MatchedPeers<'a, $local_ty, $peer_ty>;

            fn project<'a>(
                $crate::driver::Projection { root, at, context: _ }:
                    $crate::driver::Projection<'a, '_, $q, $kind>,
            ) -> Option<Self::Loan<'a>> {
                $crate::driver::check_reactions::<
                    $q, $kind, $point, $crate::nitori_hetero::List![$($reaction),*]
                >();
                let address = $crate::structure::resolve_node(&root, at.route())?;
                let (position, below) = $crate::driver::child_address::<$root, $kind, _>(&address)?;
                if below.below_here().is_some() {
                    return None;
                }

                let $crate::__compose_operations!(@stores [$($stores)*]) = root.into_parts().children.into_mut();
                let local_store = $local_store.into_read();
                let link = local_store.key(position)?;
                let selected = local_store.get(position)?;
                let local = &selected.data.$local;

                let mut peers = $crate::driver::peer_fields();
                for (_, group) in $peer_store.iter_mut() {
                    let members = $crate::driver::child_storage::<$group, $peer, _, _>(group);
                    if let Some(node) = members.find(link).and_then(|handle| members.get_mut(handle))
                    {
                        peers.push(&mut node.data.$peer_field);
                    }
                }
                Some($crate::driver::MatchedPeers { local, peers })
            }
        }

        $crate::__compose_operations!(@register [$q; $vis $ops] $($tail)*);
    };
    (@stores [$($stores:tt)*]) => {
        $crate::nitori_hetero::list_pat![$($stores)*]
    };
    (
        @register [$q:ty; $vis:vis $ops:ident]
        children $name:ident [$plan:ident] [$scope:ident]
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

        /// The members borrowed one at a time by this declared operation.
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
            #[doc = concat!("Runs the declared `", stringify!($name), "` operation.")]
            pub fn $name<R>(
                &mut self,
                at: &$crate::structure::KeyAddress<$crate::call::RootOf<$q>, $kind>,
                f: impl for<'a> FnOnce($scope<'a>) -> R,
            ) -> Result<Option<R>, $crate::driver::OperateError> {
                self.driver.run_scoped::<$kind, $plan, R>(at, f)
            }
        }

        $crate::__compose_operations!(@register [$q; $vis $ops] $($tail)*);
    };
    (
        @register [$q:ty; $vis:vis $ops:ident]
        call [$marker:ty] [$union:ident] needs [$base:ty] on [$kind:ty] from_root $(output [$output:ident])? {
            $method:ident $branch:ident { $($mode:ident $field:ident : $ty:ty),* $(,)? }
        }
        $($tail:tt)*
    ) => {
        $crate::__compose_scoped_plan!(@leaf [$q, $kind, $marker]);

        impl $crate::call::BindLoan<$q, $kind, $base> for $marker {
            fn bind<R>(
                root: $crate::call::RootMut<'_, $q>,
                at: &$crate::structure::KeyAddress<$crate::call::RootOf<$q>, $kind>,
                context: &mut $crate::call::ContextOf<$q>,
                f: impl for<'a> FnOnce($crate::need::View<'a, $base, $crate::need::EmptyPos>) -> R,
            ) -> Option<R> {
                $crate::driver::compile_loans!(
                    $union [] { $method $branch { $($mode $field : $ty),* } }
                );

                let _: &$crate::structure::KeyAddress<$kind, $kind> = at;
                let context = $crate::driver::root_context::<$q>(context);
                let data = root.into_data();
                let mut union = $union::from_fields($(
                    $crate::__compose_operations!(@root_arg [data context] $mode $field)
                ),*);
                let $branch { $($field,)* .. } = union.$method();
                Some(f($crate::__compose_operations!(@values [$($output)?] [$($field),*])))
            }
        }

        $crate::__compose_operations!(@register [$q; $vis $ops] $($tail)*);
    };
    (@root_arg [$data:ident $context:ident] ref clock) => { $context.clock };
    (@root_arg [$data:ident $context:ident] copy wakes) => { $context.wakes };
    (@root_arg [$data:ident $context:ident] copy requests) => { $context.requests };
    (@root_arg [$data:ident $context:ident] clone wakes) => { &$context.wakes };
    (@root_arg [$data:ident $context:ident] clone requests) => { &$context.requests };
    (@root_arg [$data:ident $context:ident] clone $field:ident) => { &$data.$field };
    (@root_arg [$data:ident $context:ident] ref $field:ident) => { &$data.$field };
    (@root_arg [$data:ident $context:ident] mut $field:ident) => { &mut $data.$field };
    (
        @register $target:tt
        lifecycle $when:ident [$runner:ident] [$loan:ident] on [$kind:ty] from_scoped
        shares { $($shares:tt)* }
        $($tail:tt)*
    ) => {
        $crate::__compose_operations!(
            @collect_reactions $target
            [lifecycle $when [$runner] [$loan] on [$kind] from_scoped] [$($tail)*] [];
            $($shares)*
        );
    };
    (
        @register [$q:ty; $vis:vis $ops:ident]
        lifecycle $when:ident [$runner:ident] [$loan:ident] on [$kind:ty] from_scoped $branches:tt
        $($tail:tt)*
    ) => {
        $crate::__compose_scoped_reactions!(
            [$q; $vis] [$runner] [$loan] on [$kind]
            point [$crate::__compose_operations!(@lifecycle_point $when [$kind])]
            scope [<$crate::__compose_operations!(@lifecycle_point $when [$kind])
                as $crate::driver::LifecyclePoint<$kind>>::Scope]
            $branches
        );

        impl $crate::driver::RunLifecycle<
            $q, $kind, $crate::__compose_operations!(@lifecycle_point $when [$kind])
        > for $runner {
            fn run(
                root: $crate::call::RootMut<'_, $q>,
                at: &$crate::structure::KeyAddress<$crate::call::RootOf<$q>, $kind>,
                context: &mut $crate::call::ContextOf<$q>,
            ) -> ::core::option::Option<()> {
                let mut firing = <$q as $crate::driver::ScopedProjection<$kind, $runner>>::project(
                    $crate::driver::Projection { root, at, context },
                )?;
                firing.fire(())
            }
        }

        $crate::__compose_operations!(@register [$q; $vis $ops] $($tail)*);
    };
    (
        @register $target:tt
        reaction [$runner:ident] [$loan:ident] point [$point:ty] on [$kind:ty] from_scoped
        shares { $($shares:tt)* }
        $($tail:tt)*
    ) => {
        $crate::__compose_operations!(
            @collect_reactions $target
            [reaction [$runner] [$loan] point [$point] on [$kind] from_scoped] [$($tail)*] [];
            $($shares)*
        );
    };
    (
        @register [$q:ty; $vis:vis $ops:ident]
        reaction [$runner:ident] [$loan:ident] point [$point:ty] on [$kind:ty] from_scoped $branches:tt
        $($tail:tt)*
    ) => {
        $crate::__compose_scoped_reactions!(
            [$q; $vis] [$runner] [$loan] on [$kind]
            point [$point] scope [$crate::react::WithLendPoint] $branches
        );

        $crate::__compose_operations!(@register [$q; $vis $ops] $($tail)*);
    };
    (
        @register $target:tt
        lifecycle $when:ident [$runner:ident] [$union:ident] on [$kind:ty] from [$source:ty]
        shares { $($shares:tt)* }
        $($tail:tt)*
    ) => {
        $crate::__compose_operations!(
            @collect_reactions $target
            [lifecycle $when [$runner] [$union] on [$kind] from [$source]] [$($tail)*] [];
            $($shares)*
        );
    };
    (
        @register [$q:ty; $vis:vis $ops:ident]
        lifecycle $when:ident [$runner:ident] [$union:ident] on [$kind:ty] from [$source:ty] {
            $(
                [$reaction:ty] $method:ident $branch:ident $(output [$branch_output:ident])? {
                    $($mode:ident $($field:ident).+ $(as $binding:ident)? : $ty:ty),* $(,)?
                }
            )*
        }
        $($tail:tt)*
    ) => {
        $crate::__compose_operations!(
            @lifecycle_loan $when [$vis $union] [$source] {
                $($method $branch { $($mode $($field).+ $(as $binding)? : $ty),* })*
            }
        );

        /// Runs the driver-fired reactions in their composition order.
        $vis struct $runner;

        impl $crate::driver::RunLifecycle<
            $q, $kind, $crate::__compose_operations!(@lifecycle_point $when [$kind])
        > for $runner {
            fn run(
                root: $crate::call::RootMut<'_, $q>,
                at: &$crate::structure::KeyAddress<$crate::call::RootOf<$q>, $kind>,
                context: &mut $crate::call::ContextOf<$q>,
            ) -> Option<()> {
                type Point = $crate::__compose_operations!(@lifecycle_point $when [$kind]);
                $crate::driver::check_lifecycle::<
                    $q, $kind, Point, $crate::nitori_hetero::List![$($reaction),*]
                >();
                let source = <$q as $crate::driver::OperationView<$kind>>::view(root, at, context)?;
                let mut loan = $union::from_view(source);
                $(
                    let branch = loan.$method();
                    <$reaction as $crate::react::Reaction<Point>>::run::<$crate::need::EmptyPos>(
                        $crate::__compose_operations!(@values [$($branch_output)?] [$($crate::__compose_operations!(@argument [branch] [$($field).+] [$($binding)?])),*]),
                        (),
                    );
                )*
                Some(())
            }
        }

        $crate::__compose_operations!(@register [$q; $vis $ops] $($tail)*);
    };
    (@lifecycle_point started [$kind:ty]) => { $crate::react::NodeStarted<$kind> };
    (@lifecycle_point ending [$kind:ty]) => { $crate::react::NodeEnding<$kind> };
    (@lifecycle_loan $point:ident [$vis:vis $union:ident] [$source:ty] $branches:tt) => {
        $crate::driver::compile_loans!($vis $union [$source] $branches);
    };
    (
        @register $target:tt
        reaction [$runner:ident] [$union:ident] point [$point:ty] on [$kind:ty] from [$source:ty]
        shares { $($shares:tt)* }
        $($tail:tt)*
    ) => {
        $crate::__compose_operations!(
            @collect_reactions $target
            [reaction [$runner] [$union] point [$point] on [$kind] from [$source]] [$($tail)*] [];
            $($shares)*
        );
    };
    (
        @register [$q:ty; $vis:vis $ops:ident]
        reaction [$runner:ident] [$union:ident] point [$point:ty] on [$kind:ty] from [$source:ty] {
            $(
                [$reaction:ty] $method:ident $branch:ident $(output [$branch_output:ident])? {
                    $($mode:ident $($field:ident).+ $(as $binding:ident)? : $ty:ty),* $(,)?
                }
            )*
        }
        $($tail:tt)*
    ) => {
        $crate::driver::compile_loans!(
            $vis $union [$source] {
                $($method $branch { $($mode $($field).+ $(as $binding)? : $ty),* })*
            }
        );

        /// Runs the declared reactions in their composition order.
        $vis struct $runner;

        impl $crate::driver::ReactionPlan for $runner {
            type Point = $point;
            type Loan<'a> = $union<'a>;

            fn run(loan: &mut Self::Loan<'_>, payload: <$point as $crate::react::Point>::Payload<'_>) {
                $crate::driver::check_reactions::<$q, $kind, $point, $crate::nitori_hetero::List![$($reaction),*]>();
                $(
                    let branch = loan.$method();
                    <$reaction as $crate::react::Reaction<$point>>::run::<$crate::need::EmptyPos>(
                        $crate::__compose_operations!(@values [$($branch_output)?] [$($crate::__compose_operations!(@argument [branch] [$($field).+] [$($binding)?])),*]),
                        payload,
                    );
                )*
            }
        }

        $crate::__compose_operations!(@register [$q; $vis $ops] $($tail)*);
    };
    (
        @collect_reactions $target:tt $plan:tt $tail:tt $branches:tt;
        [$($share:ident)::+]($($args:tt)*) $(, $($remaining:tt)*)?
    ) => {
        $($share)::+! {
            reactions [$crate::__compose_operations]
            (@accept_reactions $target $plan $tail $branches [$($($remaining)*)?])
            ($($args)*)
        }
    };
    (
        @accept_reactions $target:tt $plan:tt $tail:tt [$($branches:tt)*] [$($remaining:tt)*]
        => [$($added:tt)*]
    ) => {
        $crate::__compose_operations!(
            @collect_reactions $target $plan $tail [$($branches)* $($added)*];
            $($remaining)*
        );
    };
    (
        @collect_reactions $target:tt [$($plan:tt)*] [$($tail:tt)*] [$($branches:tt)*];
    ) => {
        $crate::__compose_operations!(@register $target $($plan)* { $($branches)* } $($tail)*);
    };
    (
        @register [$q:ty; $vis:vis $ops:ident]
        call [$marker:ty] [$union:ident] needs [$base:ty] on [$kind:ty] from [$source:ty] $(output [$output:ident])? {
            $method:ident $branch:ident { $($mode:ident $($field:ident).+ $(as $binding:ident)? : $ty:ty),* $(,)? }
        }
        $($tail:tt)*
    ) => {
        $crate::driver::compile_loans!(
            $union [@project $source] { $method $branch { $($mode $($field).+ $(as $binding)? : $ty),* } }
        );

        $crate::__compose_scoped_plan!(@leaf [$q, $kind, $marker]);

        impl $crate::call::BindLoan<$q, $kind, $base> for $marker {
            fn bind<R>(
                root: $crate::call::RootMut<'_, $q>,
                at: &$crate::structure::KeyAddress<$crate::call::RootOf<$q>, $kind>,
                context: &mut $crate::call::ContextOf<$q>,
                f: impl for<'a> FnOnce($crate::need::View<'a, $base, $crate::need::EmptyPos>) -> R,
            ) -> Option<R> {
                let source = <$q as $crate::driver::OperationView<$kind>>::view(root, at, context)?;
                $crate::__compose_operations!(@loan_kind [$crate::__compose_operations] [
                    [source _branch; $union, $method, $branch] {
                        Some(f($crate::__compose_operations!(
                            @values [$($output)?]
                            [$($crate::__compose_operations!(@argument [_branch] [$($field).+] [$($binding)?])),*]
                        )))
                    }
                ]; $($mode)*)
            }
        }

        $crate::__compose_operations!(@register [$q; $vis $ops] $($tail)*);
    };
    (@loan_kind [$($callback:tt)+] $body:tt;) => { $($callback)+! { @project $body } };
    (@loan_kind [$($callback:tt)+] $body:tt; clone $($tail:ident)*) => {
        $($callback)+! { @with_clone $body }
    };
    (@loan_kind $callback:tt $body:tt; $mode:ident $($tail:ident)*) => {
        $crate::__compose_operations! { @loan_kind $callback $body; $($tail)* }
    };
    (@project [[$source:ident $fields:ident; $union:ident, $method:ident, $branch:ident] $body:block]) => {{
        let $fields = $branch::__project_view($source);
        $body
    }};
    (@with_clone [[$source:ident $fields:ident; $union:ident, $method:ident, $branch:ident] $body:block]) => {{
        // The source values of explicit clone loans live until the callback returns.
        let mut loan = $union::from_view($source);
        let $fields = loan.$method();
        $body
    }};
    (@values [] [$($value:expr),*]) => {
        $crate::need::LoanValues::into_view($crate::nitori_hetero::list![$($value),*])
    };
    (@values [list] [$($value:expr),*]) => {
        $crate::nitori_hetero::list![$($value),*]
    };
    (@values [scalar] [$value:expr]) => { $value };
    (@values [scalar] [$($value:expr),*]) => {
        ::core::compile_error!("a scalar output requires exactly one named input")
    };
    (@argument [$branch:ident] [$($path:ident).+] [$binding:ident]) => { $branch.$binding };
    (@argument [$branch:ident] [$parent:ident.$($path:ident).+] []) => {
        $crate::__compose_operations!(@argument [$branch] [$($path).+] [])
    };
    (@argument [$branch:ident] [$field:ident] []) => { $branch.$field };
    (
        @register [$q:ty; $vis:vis $ops:ident]
        direct $name:ident [$union:ident] on [$kind:ty] from [$source:ty] {
            $($branches:tt)*
        }
        $($tail:tt)*
    ) => {
        $crate::driver::compile_loans!($vis $union [$source] { $($branches)* });

        impl $ops<'_> {
            #[doc = concat!("Runs the declared `", stringify!($name), "` operation.")]
            pub fn $name<O>(
                &mut self,
                at: &$crate::structure::KeyAddress<$crate::call::RootOf<$q>, $kind>,
                f: impl for<'a> FnOnce($union<'a>) -> O,
            ) -> Result<Option<O>, $crate::driver::OperateError> {
                self.driver.operate(at, |view| f($union::from_view(view)))
            }
        }

        $crate::__compose_operations!(@register [$q; $vis $ops] $($tail)*);
    };

}

#[macro_export]
#[doc(hidden)]
macro_rules! __collect_operations {
    (
        @collect $target:tt $declarations:tt;
        [$($share:ident)::+]($($args:tt)*) $(, $($remaining:tt)*)?
    ) => {
        $($share)::+! {
            operations
            [$crate::__collect_operations]
            (@accept $target $declarations [$($($remaining)*)?])
            ($($args)*)
        }
    };
    (
        @accept $target:tt [$($declarations:tt)*] [$($remaining:tt)*]
        => [$($added:tt)*]
    ) => {
        $crate::__collect_operations!(
            @collect $target [$($declarations)* [$($added)*]]; $($remaining)*
        );
    };
    (@collect $target:tt $declarations:tt;) => {
        $crate::__compose_operations!($target $declarations);
    };
}
