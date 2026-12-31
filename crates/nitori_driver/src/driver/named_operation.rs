//! External operations declared in a composition's `scoped` block.

use super::{
    Driver, OperateError, Phase,
    operate::{checked_plan_result, missing_live_plan},
};
use crate::{
    call::{Composition, ContextOf, RootMut, RootOf},
    structure::{KeyAddress, NodeKind},
};

/// The external operations generated for a composition by [`composition!`](crate::composition).
pub trait OperationSet: Composition {
    /// The operations available on this driver.
    type Operations<'a>;

    /// Borrows the driver for using one of its declared operations.
    fn operations(driver: &mut Driver<Self>) -> Self::Operations<'_>;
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
///
/// Limiting the blanket implementation to generated projections lets the
/// driver's failure-path test supply a plan that returns `None` at a live node.
#[doc(hidden)]
pub trait GeneratedProjection {}

/// A static projection generated for a named operation.
#[doc(hidden)]
pub trait ScopedProjection<K: NodeKind, Plan>: Composition {
    /// The borrowed view of the operation's declared inputs.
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

impl<Q: Composition + OperationSet> Driver<Q> {
    /// Accesses this composition's declared external operations by name.
    ///
    /// The operations use the same batch boundary and errors as
    /// [`operate`](Driver::operate). Each returns `Ok(None)` only for an
    /// absent node. A panic in an operation or its closure stops the driver.
    pub fn operate_named(&mut self) -> Q::Operations<'_> {
        Q::operations(self)
    }

    /// Run a callback with the named operations. A panic that crosses the
    /// callback stops the driver even outside an individual operation. The
    /// callback is one entry for [`take_ended`](Driver::take_ended).
    /// Returns [`OperateError::Ended`] or [`OperateError::Panicked`]
    /// without invoking the callback if the driver has stopped. Individual
    /// operations still check for termination during the batch.
    pub fn with_named_operations<R>(
        &mut self,
        f: impl FnOnce(Q::Operations<'_>) -> R,
    ) -> Result<R, OperateError> {
        self.drop_panicked();
        if let Err(error) = self.entry_status() {
            self.drop_untaken();
            return Err(error);
        }
        let mut entry = NamedEntry {
            driver: self,
            armed: true,
        };
        entry.driver.drop_untaken();
        entry.driver.in_named_entry = true;
        let result = f(entry.driver.operate_named());
        entry.armed = false;
        Ok(result)
    }
}

struct NamedEntry<'a, Q: Composition> {
    driver: &'a mut Driver<Q>,
    armed: bool,
}

impl<Q: Composition> Drop for NamedEntry<'_, Q> {
    fn drop(&mut self) {
        self.driver.in_named_entry = false;
        // An operation that panicked through the callback left the core running
        // and has woken the outer waker.
        if self.armed
            && let Phase::Live(core) = &mut self.driver.phase
            && !core.running
        {
            // As after a panic in a lending, the next entry drops the tree, and
            // the outer waker with it.
            core.running = true;
            if let Some(outer) = &core.outer {
                outer.on_unwind();
            }
        }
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
    (
        [$gen:tt; $q:ty; $vis:vis $ops:ident]
        [$([$($declarations:tt)*])*]
    ) => {
        $crate::__compose_operations!(@define_ops $gen [$q; $vis $ops]);
        $(
            $crate::__compose_operations!(
                @register [$gen; $q; $vis $ops]
                $($declarations)*
            );
        )*
    };
    (
        @define_ops
        [[$($g_decl_trail:tt)*] [$($g_decl_lead:tt)*] [$($g_args_lead:tt)*] [$($g_where:tt)*] [$g_end:ty]]
        [$q:ty; $vis:vis $ops:ident]
    ) => {
        /// The named operations declared in this composition's `scoped` block.
        $vis struct $ops<'d $($g_decl_lead)*>
        where $($g_where)*
        {
            driver: &'d mut $crate::driver::Driver<$q>,
        }

        impl<$($g_decl_trail)*> $crate::driver::OperationSet for $q
        where $($g_where)*
        {
            type Operations<'d> = $ops<'d $($g_args_lead)*>;

            fn operations(driver: &mut $crate::driver::Driver<Self>) -> Self::Operations<'_> {
                $ops { driver }
            }
        }
    };
    (@register $target:tt) => {};
    (
        @register [$gen:tt; $q:ty; $vis:vis $ops:ident]
        build $mode:ident [$plan:ident] on [$kind:ty] $body:tt
        $($tail:tt)*
    ) => {
        $crate::__compose_construction_plan!([$gen; $q; $vis] $mode [$plan] on [$kind] $body);
        $crate::__compose_operations!(@register [$gen; $q; $vis $ops] $($tail)*);
    };
    (
        @register [$gen:tt; $q:ty; $vis:vis $ops:ident]
        scoped $($name:ident)? [$plan:ident] $loan:tt on [$kind:ty] $projection:tt
        $($tail:tt)*
    ) => {
        $crate::__compose_scoped_plan!([$gen; $q; $vis] [$plan] $loan on [$kind] $projection);
        $crate::__compose_operations!(@scoped_method [$gen; $q; $ops] [$($name)?] [$kind; $plan]);
        $crate::__compose_operations!(@register [$gen; $q; $vis $ops] $($tail)*);
    };
    (@scoped_method [$gen:tt; $q:ty; $ops:ident] [] [$kind:ty; $plan:ty]) => {};
    (
        @scoped_method
        [[[$($g_decl_trail:tt)*] [$($g_decl_lead:tt)*] [$($g_args_lead:tt)*] [$($g_where:tt)*] [$g_end:ty]]; $q:ty; $ops:ident]
        [$name:ident] [$kind:ty; $plan:ty]
    ) => {
        impl<$($g_decl_trail)*> $ops<'_ $($g_args_lead)*>
        where $($g_where)*
        {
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
        @register [
            [[$($g_decl_trail:tt)*] [$($g_decl_lead:tt)*] [$($g_args_lead:tt)*] [$($g_where:tt)*] [$g_end:ty]];
            $q:ty; $vis:vis $ops:ident
        ]
        lifecycle $when:ident [$runner:ident] [$loan:ident] on [$kind:ty] from_scoped $branches:tt
        $($tail:tt)*
    ) => {
        $crate::__compose_scoped_reactions!(
            [[[$($g_decl_trail)*] [$($g_decl_lead)*] [$($g_args_lead)*] [$($g_where)*] [$g_end]]; $q; $vis]
            [$runner] [$loan] on [$kind]
            point [$crate::__compose_operations!(@lifecycle_point $when [$kind])]
            scope [<$crate::__compose_operations!(@lifecycle_point $when [$kind])
                as $crate::driver::LifecyclePoint<$kind>>::Scope]
            $branches
        );

        impl<$($g_decl_trail)*> $crate::driver::RunLifecycle<
            $q, $kind, $crate::__compose_operations!(@lifecycle_point $when [$kind])
        > for $runner
        where $($g_where)*
        {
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

        $crate::__compose_operations!(
            @register [[[$($g_decl_trail)*] [$($g_decl_lead)*] [$($g_args_lead)*] [$($g_where)*] [$g_end]]; $q; $vis $ops]
            $($tail)*
        );
    };
    (
        @register [
            [[$($g_decl_trail:tt)*] [$($g_decl_lead:tt)*] [$($g_args_lead:tt)*] [$($g_where:tt)*] [$g_end:ty]];
            $q:ty; $vis:vis $ops:ident
        ]
        lifecycle $when:ident [$runner:ident] [$union:ident] on [$kind:ty] from [$source:ty] {
            $(
                [$reaction:ty] $method:ident $branch:ident {
                    $($mode:ident $($field:ident).+ $(as $binding:ident)? : $ty:ty),* $(,)?
                }
            )*
        }
        $($tail:tt)*
    ) => {
        $crate::driver::compile_loans!(
            $vis $union <$($g_decl_trail)*> [$source] where $($g_where)* {
                $($method $branch { $($mode $($field).+ $(as $binding)? : $ty),* })*
            }
        );

        /// Runs the driver-fired reactions in their composition order.
        $vis struct $runner;

        impl<$($g_decl_trail)*> $crate::driver::RunLifecycle<
            $q, $kind, $crate::__compose_operations!(@lifecycle_point $when [$kind])
        > for $runner
        where $($g_where)*
        {
            fn run(
                root: $crate::call::RootMut<'_, $q>,
                at: &$crate::structure::KeyAddress<$crate::call::RootOf<$q>, $kind>,
                context: &mut $crate::call::ContextOf<$q>,
            ) -> Option<()> {
                let source = <$q as $crate::driver::OperationView<$kind>>::view(root, at, context)?;
                let mut loan = $union::from_view(source);
                $(
                    let branch = loan.$method();
                    <$reaction as $crate::react::Reaction<$crate::__compose_operations!(@lifecycle_point $when [$kind])>>::run::<$crate::need::EmptyPos>(
                        $crate::need::LoanValues::into_view($crate::nitori_hetero::list![
                            $($crate::__compose_operations!(@argument [branch] [$($field).+] [$($binding)?])),*
                        ]),
                        (),
                    );
                )*
                Some(())
            }
        }

        $crate::__compose_operations!(
            @register [[[$($g_decl_trail)*] [$($g_decl_lead)*] [$($g_args_lead)*] [$($g_where)*] [$g_end]]; $q; $vis $ops]
            $($tail)*
        );
    };
    (@lifecycle_point started [$kind:ty]) => { $crate::react::NodeStarted<$kind> };
    (@lifecycle_point ending [$kind:ty]) => { $crate::react::NodeEnding<$kind> };
    (
        @register [
            [[$($g_decl_trail:tt)*] [$($g_decl_lead:tt)*] [$($g_args_lead:tt)*] [$($g_where:tt)*] [$g_end:ty]];
            $q:ty; $vis:vis $ops:ident
        ]
        call [$marker:ty] [$union:ident] needs [$base:ty] on [$kind:ty] from [$source:ty] {
            $method:ident $branch:ident { $($mode:ident $($field:ident).+ $(as $binding:ident)? : $ty:ty),* $(,)? }
        }
        $($tail:tt)*
    ) => {
        $crate::driver::compile_loans!(
            $union <$($g_decl_trail)*> [@project $source] where $($g_where)* { $method $branch { $($mode $($field).+ $(as $binding)? : $ty),* } }
        );

        impl<$($g_decl_trail)*> $crate::call::BindLoan<$q, $kind, $base> for $marker
        where $($g_where)*
        {
            fn bind<R>(
                root: $crate::call::RootMut<'_, $q>,
                at: &$crate::structure::KeyAddress<$crate::call::RootOf<$q>, $kind>,
                context: &mut $crate::call::ContextOf<$q>,
                f: impl for<'a> FnOnce($crate::need::View<'a, $base, $crate::need::EmptyPos>) -> R,
            ) -> Option<R> {
                let source = <$q as $crate::driver::OperationView<$kind>>::view(root, at, context)?;
                $crate::__compose_operations!(@loan_kind [$crate::__compose_operations] [
                    [source _branch; $union, $method, $branch] {
                        Some(f($crate::need::LoanValues::into_view($crate::nitori_hetero::list![
                            $($crate::__compose_operations!(@argument [_branch] [$($field).+] [$($binding)?])),*
                        ])))
                    }
                ]; $($mode)*)
            }
        }

        $crate::__compose_operations!(
            @register [[[$($g_decl_trail)*] [$($g_decl_lead)*] [$($g_args_lead)*] [$($g_where)*] [$g_end]]; $q; $vis $ops]
            $($tail)*
        );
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
    (@argument [$branch:ident] [$($path:ident).+] [$binding:ident]) => { $branch.$binding };
    (@argument [$branch:ident] [$parent:ident.$($path:ident).+] []) => {
        $crate::__compose_operations!(@argument [$branch] [$($path).+] [])
    };
    (@argument [$branch:ident] [$field:ident] []) => { $branch.$field };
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
