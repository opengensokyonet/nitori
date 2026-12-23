//! The fields and request dispatch of a composition's kind tables.

use core::marker::PhantomData;

use nitori_hetero::list::{FullList, List0, List1, List2, List3, List4, List5, List6, List7};

use super::{
    Desc, KindDesc, KindList, KindOps, KindVisit, NoKind, NoKindPos, PackList, PackRows, TableOf,
};
use crate::{
    call::{Composition, RootOf, kinds::RequestListAt},
    driver::{Core, context::RequestList},
    request::{NodeRequest, UndeliveredReason},
    structure::{NodeKind, resolve_ident},
};

/// The unreachable sentinel after a pack's final table.
pub type EmptyTable<Q> = TableOf<Q, NoKind, NoKindPos>;

/// Dispatches requests through the kind tables of a composition.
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

/// The tables of the rows `Self` of the kinds `L`, in kind order, and what
/// the driver does through them by the number of a kind.
pub trait PackTables<Q: Composition, L: KindList<Q>>: PackRows<Q, L> {
    /// One table for each kind, in kind order.
    type Owned: 'static;
    /// Every table, empty.
    fn empty() -> Self::Owned;
    /// Borrows each table.
    fn borrow(owned: &mut Self::Owned) -> Self::Refs<'_>;
    /// Run `v` on the kind `kind`, counted from the first.
    fn visit<V: KindVisit<Q>>(owned: &mut Self::Owned, kind: usize, v: V) -> Option<V::Out>;
    /// The ended nodes of every table, moved into tables of their own.
    fn take_ended(owned: &mut Self::Owned) -> Self::Owned;
    /// Takes the first queued request for the kind `kind`, counted from the
    /// first, as [`HandleRequests::handle_first`] does.
    #[allow(private_interfaces)]
    fn handle_first(
        core: &mut Core<Q>,
        kind: usize,
        tables: impl FnOnce(&mut Q::Tables) -> &mut Self::Owned,
        undelivered: Option<UndeliveredReason>,
    );
}

impl<Q: Composition> PackTables<Q, List0> for List0 {
    type Owned = List0;
    fn empty() -> List0 {
        List0
    }
    fn borrow(_: &mut List0) -> List0 {
        List0
    }
    fn visit<V: KindVisit<Q>>(_: &mut List0, _: usize, _: V) -> Option<V::Out> {
        None
    }
    fn take_ended(_: &mut List0) -> List0 {
        List0
    }
    #[allow(private_interfaces)]
    fn handle_first(
        _: &mut Core<Q>,
        _: usize,
        _: impl FnOnce(&mut Q::Tables) -> &mut List0,
        _: Option<UndeliveredReason>,
    ) {
    }
}

macro_rules! tables_segment {
    ($shape:ident, $width:tt; $(($kind:ident, $op:ident, $field:ident, $index:tt)),+) => {
        impl<
            Q: Composition,
            $($kind: NodeKind + 'static, $op,)+
            Kinds: FullList + KindList<Q>,
            Ops: FullList + PackTables<Q, Kinds, Owned: FullList>,
        > PackTables<Q, $shape<$($kind,)+ Kinds>> for $shape<$($op,)+ Ops>
        where
            $(Desc<$kind>: KindDesc<Q, Kind = $kind>,
              $op: KindOps<Q, Desc<$kind>>,
              Q::RequestBoxes: RequestListAt<RootOf<Q>, $kind>,)+
            Ops: for<'a> PackRows<Q, Kinds, Refs<'a>: FullList>,
        {
            type Owned = $shape<$(TableOf<Q, Desc<$kind>, $op>,)+ Ops::Owned>;
            fn empty() -> Self::Owned {
                $shape($(tables_segment!(@default $field),)+ Ops::empty())
            }
            fn borrow(owned: &mut Self::Owned) -> Self::Refs<'_> {
                let $shape($($field,)+ rest) = owned;
                $shape($($field,)+ Ops::borrow(rest))
            }
            fn visit<V: KindVisit<Q>>(owned: &mut Self::Owned, kind: usize, v: V) -> Option<V::Out> {
                match kind {
                    $($index => Some(v.visit::<Desc<$kind>, $op>(&mut owned.$index)),)+
                    n => Ops::visit(&mut owned.$width, n - $width, v),
                }
            }
            fn take_ended(owned: &mut Self::Owned) -> Self::Owned {
                $shape($(owned.$index.take_ended(),)+ Ops::take_ended(&mut owned.$width))
            }
            #[allow(private_interfaces)]
            fn handle_first(
                core: &mut Core<Q>,
                kind: usize,
                tables: impl FnOnce(&mut Q::Tables) -> &mut Self::Owned,
                undelivered: Option<UndeliveredReason>,
            ) {
                match kind {
                    $($index => handle_kind_request::<Q, Desc<$kind>, $op>(
                        core,
                        move |all| &mut tables(all).$index,
                        |requests| {
                            <Q::RequestBoxes as RequestListAt<RootOf<Q>, $kind>>::request_list(requests)
                        },
                        undelivered,
                    ),)+
                    n => Ops::handle_first(core, n - $width, move |all| &mut tables(all).$width, undelivered),
                }
            }
        }
    };
    (@default $field:ident) => { ::core::default::Default::default() };
}
tables_segment!(List1, 1; (A, Pa, a, 0));
tables_segment!(List2, 2; (A, Pa, a, 0), (B, Pb, b, 1));
tables_segment!(List3, 3; (A, Pa, a, 0), (B, Pb, b, 1), (C, Pc, c, 2));
tables_segment!(List4, 4; (A, Pa, a, 0), (B, Pb, b, 1), (C, Pc, c, 2), (D, Pd, d, 3));
tables_segment!(List5, 5; (A, Pa, a, 0), (B, Pb, b, 1), (C, Pc, c, 2), (D, Pd, d, 3), (E, Pe, e, 4));
tables_segment!(List6, 6; (A, Pa, a, 0), (B, Pb, b, 1), (C, Pc, c, 2), (D, Pd, d, 3), (E, Pe, e, 4), (F, Pf, f, 5));
tables_segment!(List7, 7; (A, Pa, a, 0), (B, Pb, b, 1), (C, Pc, c, 2), (D, Pd, d, 3), (E, Pe, e, 4), (F, Pf, f, 5), (G, Pg, g, 6));

/// The pack of a composition: its rows `Rows`, one for each kind, the
/// tables kept in kind order. One generic impl serves every composition.
pub struct ListPack<Rows>(PhantomData<fn() -> Rows>);

impl<Q: Composition, L: KindList<Q>, Rows: PackTables<Q, L>> PackList<Q, L> for ListPack<Rows> {
    type Rows = Rows;
    type Tables = (Rows::Owned, EmptyTable<Q>);
    fn tables() -> Self::Tables {
        (Rows::empty(), ::core::default::Default::default())
    }
    fn table_refs(tables: &mut Self::Tables) -> (Rows::Refs<'_>, &mut EmptyTable<Q>) {
        let (owned, end) = tables;
        (Rows::borrow(owned), end)
    }
    fn visit<V: KindVisit<Q>>(tables: &mut Self::Tables, kind: usize, v: V) -> Option<V::Out> {
        Rows::visit(&mut tables.0, kind, v)
    }
    fn take_ended(tables: &mut Self::Tables) -> Self::Tables {
        (
            Rows::take_ended(&mut tables.0),
            ::core::default::Default::default(),
        )
    }
}

impl<Q: Composition, L: KindList<Q>, Rows: PackTables<Q, L>> HandleRequests<Q, L>
    for ListPack<Rows>
{
    #[allow(private_interfaces)]
    fn handle_first(
        core: &mut Core<Q>,
        kind: usize,
        tables: impl FnOnce(&mut Q::Tables) -> &mut Self::Tables,
        undelivered: Option<UndeliveredReason>,
    ) {
        Rows::handle_first(core, kind, move |all| &mut tables(all).0, undelivered);
    }
}

/// The pack `P` of `Q` with its tables: only to define
/// [`Composition::Pack`] and [`Composition::Tables`] at once.
pub fn pack_tables<Q: Composition, P: PackList<Q, crate::call::KindsOf<Q>>>(
    _: PhantomData<P>,
) -> PhantomData<(P, P::Tables)> {
    PhantomData
}

/// Delivers one request to the kind chosen by the dispatcher.
pub fn handle_kind_request<Q, D, O>(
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
    let fk = table(&mut core.tables.kinds)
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
        /// One request list for each of the kinds of this composition.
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

        /// The namespace of the pack constructor of this composition; the
        /// pack itself is the type `ListPack` the constructor returns.
        $vis struct $pack;

        impl $pack {
            #[allow(non_camel_case_types, clippy::too_many_arguments)]
            fn __from_kinds<$($g_decl_trail)* $first, $($field),*>(
                _: ::core::marker::PhantomData<$q>,
                _: ::core::marker::PhantomData<$first>,
                $(_: ::core::marker::PhantomData<$field>,)*
            ) -> ::core::marker::PhantomData<
                $crate::call::__pack::ListPack<$crate::nitori_hetero::List![$first $(, $field)*]>,
            >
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
                $crate::call::__pack::pack_tables::<$q, _>($pack::__from_kinds(
                    ::core::marker::PhantomData::<$q>,
                    $crate::__compose_kind_tables!(@proof $q; [$head] [$head_start, $head_end]
                        [$head_handler] [$($head_component),*] [$root_plan]),
                    $($crate::__compose_kind_tables!(@proof $q; [$kind] [$start, $end]
                        [$handler] [$($component),*] [$builder]),)*
                ))
            }};
        }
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
    (@request_type [$tables:ident $root:ty, $g_end:ty]; $([$field:ident: $kind:ty])+) => {
        $tables<
            $($crate::call::__pack::RequestList<$crate::request::NodeRequest<$root, $kind>>,)*
            $g_end,
        >
    };
    (@request_type [$tables:ident $root:ty, $g_end:ty]; [$([$field:ident: $kind:ty])+]) => {
        $crate::__compose_kind_tables!(@request_type [$tables $root, $g_end]; $([$field: $kind])+)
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
        // The lifetime only keeps the leading comma of `$g_decl_lead` valid.
        impl<'__r $($g_decl_lead)*> $crate::call::__pack::RequestListAt<$root, $kind> for
            $crate::__compose_kind_tables!(@request_type [$tables $root, $g_end]; $all)
        where $($g_where)*
        {
            fn request_list(&mut self) -> &mut $crate::call::__pack::RequestList<$crate::request::NodeRequest<$root, $kind>> {
                &mut self.$field
            }
        }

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
