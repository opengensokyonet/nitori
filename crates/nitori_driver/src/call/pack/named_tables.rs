//! The fields and request dispatch of a composition's named kind tables.

use super::{KindDesc, KindList, KindOps, NoKind, NoKindPos, PackList, TableOf};
use crate::{
    call::{Composition, RootOf},
    driver::{Core, context::RequestList},
    request::{NodeRequest, UndeliveredReason},
    structure::resolve_ident,
};

/// The unreachable sentinel after a pack's final table.
pub type EmptyTable<Q> = TableOf<Q, NoKind, NoKindPos>;

/// Dispatches requests through the named kind tables of a composition.
pub trait HandleRequests<Q: Composition, L: KindList<Q>>: PackList<Q, L> {
    /// Takes the first queued request for the selected kind. If a reason is
    /// supplied, report the request as undelivered without looking up the node.
    #[allow(private_interfaces)]
    fn handle_first(
        core: &mut Core<Q>,
        kind: usize,
        tables: impl FnOnce(&mut Q::Tables) -> &mut Self::Tables,
        undelivered: Option<UndeliveredReason>,
    );
}

/// Delivers one request to the kind chosen by the generated dispatcher.
pub fn handle_named_request<Q, D, O>(
    core: &mut Core<Q>,
    table: impl FnOnce(&mut Q::Tables) -> &mut TableOf<Q, D, O>,
    request: impl FnOnce(&mut Q::RequestBoxes) -> &mut RequestList<NodeRequest<RootOf<Q>, D::Kind>>,
    undelivered: Option<UndeliveredReason>,
) where
    Q: Composition,
    D: KindDesc<Q>,
    O: KindOps<Q, D>,
{
    let Some((_, request)) = request(&mut core.cx.requests).pop() else {
        return;
    };
    if let Some(reason) = undelivered {
        O::undelivered(request, reason);
        return;
    }
    let route = request.at.route();
    let Some(ident) = resolve_ident(&core.root, route).filter(|&ident| core.nodes.has_ident(ident))
    else {
        let reason = if core.ended_routes.contains(route) {
            UndeliveredReason::EndedThisBatch
        } else {
            UndeliveredReason::NoNode
        };
        O::undelivered(request, reason);
        return;
    };
    // The node is live and every live node has an entry in its kind table.
    let fk = table(&mut core.tables)
        .clone_key(ident.number)
        .expect("a live node has an entry in its kind table");
    O::handle(core, ident.number, fk, request.request);
}

#[doc(hidden)]
#[macro_export]
macro_rules! __compose_kind_tables {
    (
        gen [[$($g_decl_trail:tt)*] [$($g_decl_lead:tt)*] [$($g_args_lead:tt)*] [$($g_where:tt)*] [$g_end:ty]];
        $q:ty; root [$root_plan:ty]; $vis:vis $pack:ident, $tables:ident {
            $first:ident: $head:ty
                [$head_start:ty, $head_end:ty]
                handler [$head_handler:ty]
                components [$($head_component:ty),* $(,)?]
            $(, $field:ident: $kind:ty
                [$start:ty, $end:ty]
                handler [$handler:ty]
                components [$($component:ty),* $(,)?]
                build [$builder:ty]
            )* $(,)?
        }
    ) => {
        /// One table for each of the kinds of this composition.
        #[allow(non_camel_case_types)]
        $vis struct $tables<$first, $($field,)* End> {
            $first: $first,
            $($field: $field,)*
            end: End,
        }

        $crate::__compose_kind_tables!(
            @request_storage [[$($g_decl_trail)*] [$($g_decl_lead)*] [$($g_where)*] [$g_end]] [$tables $head];
            [$first: $head] $([$field: $kind])*
        );

        /// Positions proved for the kinds of this composition.
        $vis struct $pack<P>(::core::marker::PhantomData<fn() -> P>);

        impl $pack<()> {
            #[allow(non_camel_case_types, clippy::too_many_arguments)]
            fn __from_kinds<$($g_decl_trail)* $first, $($field),*>(
                _: ::core::marker::PhantomData<$q>,
                _: ::core::marker::PhantomData<$first>,
                $(_: ::core::marker::PhantomData<$field>,)*
            ) -> ::core::marker::PhantomData<(
                $pack<$crate::nitori_hetero::List![$first $(, $field)*]>,
                $crate::__compose_kind_tables!(@table_type [$q; $tables]; [$first: $head] $([$field: $kind])*),
            )>
            where
                $($g_where)*
                $first: $crate::call::__pack::KindOps<$q, $crate::call::__pack::Desc<$head>>,
                $($field: $crate::call::__pack::KindOps<$q, $crate::call::__pack::Desc<$kind>>,)*
            {
                ::core::marker::PhantomData
            }
        }

        macro_rules! $pack {
            (@requests) => {
                $crate::__compose_kind_tables!(@request_type [$tables $head, $g_end]; [$first: $head] $([$field: $kind])*)
            };
            () => {{
                $crate::call::__pack::check_composition::<$q>();
                $pack::__from_kinds(
                    ::core::marker::PhantomData::<$q>,
                    $crate::__compose_kind_tables!(@proof $q; [$head] [$head_start, $head_end]
                        [$head_handler] [$($head_component),*] [$root_plan]),
                    $($crate::__compose_kind_tables!(@proof $q; [$kind] [$start, $end]
                        [$handler] [$($component),*] [$builder]),)*
                )
            }};
        }

        #[allow(non_camel_case_types)]
        impl<$($g_decl_trail)* $first, $($field),*> $crate::call::__pack::PackList<
            $q, $crate::nitori_hetero::List![$head $(, $kind)*]
        > for $pack<$crate::nitori_hetero::List![$first $(, $field)*]>
        where
            $($g_where)*
            $first: $crate::call::__pack::KindOps<$q, $crate::call::__pack::Desc<$head>>,
            $($field: $crate::call::__pack::KindOps<$q, $crate::call::__pack::Desc<$kind>>,)*
        {
            type Rows = $crate::nitori_hetero::List![$first $(, $field)*];
            type Tables = $crate::__compose_kind_tables!(@table_type
                [$q; $tables]; [$first: $head] $([$field: $kind])*
            );
            fn tables() -> Self::Tables {
                $tables {
                    $first: ::core::default::Default::default(),
                    $($field: ::core::default::Default::default(),)*
                    end: ::core::default::Default::default(),
                }
            }

            fn table_refs(tables: &mut Self::Tables) -> (
                <Self::Rows as $crate::call::__pack::PackRows<$q, $crate::nitori_hetero::List![$head $(, $kind)*]>>::Refs<'_>,
                &mut $crate::call::__pack::EmptyTable<$q>,
            ) {
                ($crate::nitori_hetero::list![&mut tables.$first $(, &mut tables.$field)*], &mut tables.end)
            }

            fn visit<V: $crate::call::__pack::KindVisit<$q>>(
                tables: &mut Self::Tables,
                kind: usize,
                visitor: V,
            ) -> Option<V::Out> {
                #[allow(non_camel_case_types)]
                enum Ordinal { $first, $($field),* }
                match kind {
                    n if n == Ordinal::$first as usize =>
                        Some(visitor.visit::<$crate::call::__pack::Desc<$head>, $first>(&mut tables.$first)),
                    $(n if n == Ordinal::$field as usize =>
                        Some(visitor.visit::<$crate::call::__pack::Desc<$kind>, $field>(&mut tables.$field)),)*
                    _ => None,
                }
            }

        }

        #[allow(non_camel_case_types)]
        impl<$($g_decl_trail)* $first, $($field),*> $crate::call::__pack::HandleRequests<
            $q, $crate::nitori_hetero::List![$head $(, $kind)*]
        > for $pack<$crate::nitori_hetero::List![$first $(, $field)*]>
        where
            $($g_where)*
            $first: $crate::call::__pack::KindOps<$q, $crate::call::__pack::Desc<$head>>,
            $($field: $crate::call::__pack::KindOps<$q, $crate::call::__pack::Desc<$kind>>,)*
        {
            fn handle_first(
                core: &mut $crate::call::__pack::Core<$q>,
                kind: usize,
                tables: impl FnOnce(&mut <$q as $crate::call::Composition>::Tables) -> &mut Self::Tables,
                undelivered: Option<$crate::request::UndeliveredReason>,
            ) {
                $crate::__compose_kind_tables!(@requests [core kind tables undelivered] [$q]
                    [$first: $head] $([$field: $kind])*
                );
            }
        }
    };
    (@table_type [$q:ty; $tables:ident]; $([$field:ident: $kind:ty])+) => {
        $tables<
            $($crate::call::__pack::TableOf<$q, $crate::call::__pack::Desc<$kind>, $field>,)*
            $crate::call::__pack::EmptyTable<$q>,
        >
    };
    (
        @proof $q:ty; [$kind:ty] [$start:ty, $end:ty]
        [$handler:ty] [$($component:ty),*] [$builder:ty]
    ) => {
        $crate::call::__pack::prove_declared_kind::<
            $q, $kind, $start, $end, _,
            $crate::call::Declared<$handler>,
            $crate::nitori_hetero::List![$($component),*],
            $crate::call::Declared<$builder>,
        >()
    };
    (@requests [$core:ident $index:ident $tables:ident $undelivered:ident] [$q:ty]
        $([$field:ident: $kind:ty])+
    ) => {{
        #[allow(non_camel_case_types)]
        enum Ordinal { $($field),+ }
        match $index {
            $(n if n == Ordinal::$field as usize =>
                $crate::call::__pack::handle_named_request::<
                    $q, $crate::call::__pack::Desc<$kind>, $field,
                >(
                    $core,
                    |all| &mut $tables(all).$field,
                    |requests| &mut requests.$field,
                    $undelivered,
                ),)+
            _ => {},
        }
    }};
    (@request_type [$tables:ident $root:ty, $g_end:ty]; $([$field:ident: $kind:ty])+) => {
        $tables<
            $($crate::call::__pack::RequestList<$crate::request::NodeRequest<$root, $kind>>,)*
            $g_end,
        >
    };
    (@request_storage [[$($g_decl_trail:tt)*] [$($g_decl_lead:tt)*] [$($g_where:tt)*] [$g_end:ty]] [$tables:ident $root:ty]; [$first:ident: $first_kind:ty] $([$field:ident: $kind:ty])*) => {
        impl<$($g_decl_trail)*> $crate::call::__pack::RootRequestStorage<$root> for
            $crate::__compose_kind_tables!(@request_type [$tables $root, $g_end]; [$first: $first_kind] $([$field: $kind])*)
        where $($g_where)*
        {
            fn root_box(&mut self) -> &mut $crate::call::__pack::RequestList<$crate::request::NodeRequest<$root, $root>> {
                &mut self.$first
            }
        }

        $crate::__compose_kind_tables!(
            @request_body [[$($g_decl_trail)*] [$($g_decl_lead)*] [$($g_where)*] [$g_end]] [$tables $root];
            [$first: $first_kind] $([$field: $kind])*
        );
    };
    (@request_body [[$($g_decl_trail:tt)*] [$($g_decl_lead:tt)*] [$($g_where:tt)*] [$g_end:ty]] [$tables:ident $root:ty]; $([$field:ident: $kind:ty])+) => {
        impl<$($g_decl_trail)*> $crate::call::__pack::RequestStorage<$root> for
            $crate::__compose_kind_tables!(@request_type [$tables $root, $g_end]; $([$field: $kind])+)
        where $($g_where)*
        {
            type Loans<'a> = $crate::__compose_kind_tables!(@loans ['a $tables $root, $g_end]; $([$field: $kind])+);

            fn empty() -> Self {
                Self { $($field: ::core::default::Default::default(),)* end: ::core::default::Default::default() }
            }

            fn borrow_requests<'a>(&'a mut self, order: &'a ::core::cell::Cell<u64>) -> Self::Loans<'a> {
                $tables { $($field: self.$field.lend(order),)* end: ::core::default::Default::default() }
            }
        }

        impl<$($g_decl_trail)*> $crate::call::__pack::RequestQueues<$root> for
            $crate::__compose_kind_tables!(@request_type [$tables $root, $g_end]; $([$field: $kind])+)
        where $($g_where)*
        {
            fn enqueue_all(&mut self, kind: usize, out: &mut $crate::call::__pack::QueueOrder) {
                #[allow(non_camel_case_types)]
                enum Ordinal { $($field),+ }
                $(self.$field.enqueue_at(kind + Ordinal::$field as usize, out);)*
            }

            fn first(&self, kind: usize) -> Option<(u64, &$crate::structure::KeyRoute<$root>)> {
                #[allow(non_camel_case_types)]
                enum Ordinal { $($field),+ }
                match kind {
                    $(n if n == Ordinal::$field as usize =>
                        self.$field.first_at(),)*
                    _ => None,
                }
            }

        }

        $crate::__compose_kind_tables!(
            @request_access [[$($g_decl_lead)*] [$($g_where)*] [$g_end]] [$tables $root] [$([$field: $kind])+];
            $([$field: $kind])+
        );
    };
    (@loans [$loan:lifetime $tables:ident $root:ty, $g_end:ty]; $([$field:ident: $kind:ty])+) => {
        $tables<
            $($crate::need::RequestBox<$loan, $crate::request::NodeRequest<$root, $kind>>,)*
            $g_end,
        >
    };
    (@loans [$loan:lifetime $tables:ident $root:ty, $g_end:ty]; [$([$field:ident: $kind:ty])+]) => {
        $crate::__compose_kind_tables!(@loans [$loan $tables $root, $g_end]; $([$field: $kind])+)
    };
    (@request_access $gen:tt [$tables:ident $root:ty] $all:tt; $([$field:ident: $kind:ty])+) => {
        $(
            $crate::__compose_kind_tables!(@request_access_one $gen [$tables $root] $all [$field: $kind]);
        )+
    };
    (@request_access_one [[$($g_decl_lead:tt)*] [$($g_where:tt)*] [$g_end:ty]] [$tables:ident $root:ty] $all:tt [$field:ident: $kind:ty]) => {
        impl<'a $($g_decl_lead)*> $crate::call::__pack::RequestAt<'a, $root, $kind, ()> for
            $crate::__compose_kind_tables!(@loans ['a $tables $root, $g_end]; $all)
        where $($g_where)*
        {
            fn request_at(&self) -> $crate::need::RequestBox<'a, $crate::request::NodeRequest<$root, $kind>> {
                self.$field
            }
        }
    };

}
