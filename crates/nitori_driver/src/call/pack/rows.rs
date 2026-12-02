//! References to a generated kind table, in canonical kind order.

use nitori_hetero::list::{FullList, List, List0, List1, List2, List3, List4, List5, List6, List7};

use super::{Composition, Desc, EmptyTable, KindList, KindOps, NoKindPos, TableOf};

/// Operations and references to the matching table fields, by segment.
pub trait PackRows<Q: Composition, Kinds: KindList<Q>> {
    /// The first kind's operations.
    type Head: KindOps<Q, Kinds::Head>;
    /// The rows after the first kind.
    type Tail: PackRows<Q, Kinds::Tail>;
    /// The rows after the first segment.
    type SegmentTail: PackRows<Q, Kinds::SegmentTail>;
    /// Disjoint references borrowed from the named table fields.
    type Refs<'a>: List;

    /// The first kind's reference, or the sentinel for the empty list.
    fn head_ref<'a>(
        refs: Self::Refs<'a>,
        end: &'a mut EmptyTable<Q>,
    ) -> &'a mut TableOf<Q, Kinds::Head, Self::Head>;

    /// All references except the first one.
    fn tail_refs<'a>(refs: Self::Refs<'a>) -> <Self::Tail as PackRows<Q, Kinds::Tail>>::Refs<'a>;

    /// All references after the first segment.
    fn segment_refs<'a>(
        refs: Self::Refs<'a>,
    ) -> <Self::SegmentTail as PackRows<Q, Kinds::SegmentTail>>::Refs<'a>;
}

impl<Q: Composition> PackRows<Q, List0> for List0 {
    type Head = NoKindPos;
    type Tail = Self;
    type SegmentTail = Self;
    type Refs<'a> = List0;

    fn head_ref(_: List0, end: &mut EmptyTable<Q>) -> &mut EmptyTable<Q> {
        end
    }

    fn tail_refs<'a>(_: Self::Refs<'a>) -> <Self::Tail as PackRows<Q, List0>>::Refs<'a> {
        List0
    }

    fn segment_refs<'a>(_: Self::Refs<'a>) -> <Self::SegmentTail as PackRows<Q, List0>>::Refs<'a> {
        List0
    }
}

macro_rules! table_segment {
    ($shape:ident, $short:ident, $tail_index:tt;
        ($head_kind:ident, $head_op:ident) $(, ($kind:ident, $op:ident, $field:ident))*
    ) => {
        impl<
            Q: Composition,
            $head_kind: 'static,
            $head_op,
            $($kind: 'static, $op,)*
            Kinds: FullList + KindList<Q>,
            Ops: FullList,
        > PackRows<Q, $shape<$head_kind, $($kind,)* Kinds>>
            for $shape<$head_op, $($op,)* Ops>
        where
            $shape<$head_kind, $($kind,)* Kinds>: KindList<
                Q, Head = Desc<$head_kind>,
                Tail = table_segment!(@tail_type $short [Kinds] $($kind),*),
                SegmentTail = Kinds,
            >,
            Desc<$head_kind>: super::KindDesc<Q>,
            $head_op: KindOps<Q, Desc<$head_kind>>,
            $(Desc<$kind>: super::KindDesc<Q>, $op: KindOps<Q, Desc<$kind>>,)*
            Ops: for<'a> PackRows<Q, Kinds, Refs<'a>: FullList>,
        {
            type Head = $head_op;
            type Tail = table_segment!(@tail_type $short [Ops] $($op),*);
            type SegmentTail = Ops;
            type Refs<'a> = $shape<
                &'a mut TableOf<Q, Desc<$head_kind>, $head_op>,
                $(&'a mut TableOf<Q, Desc<$kind>, $op>,)*
                <Ops as PackRows<Q, Kinds>>::Refs<'a>,
            >;

            fn head_ref<'a>(
                refs: Self::Refs<'a>, _: &'a mut EmptyTable<Q>,
            ) -> &'a mut TableOf<Q, Desc<$head_kind>, $head_op> {
                refs.0
            }

            fn tail_refs<'a>(refs: Self::Refs<'a>) -> <Self::Tail as PackRows<
                Q, table_segment!(@tail_type $short [Kinds] $($kind),*),
            >>::Refs<'a> {
                let $shape(_, $($field,)* tail) = refs;
                table_segment!(@tail_value $short [tail] $($field),*)
            }

            fn segment_refs<'a>(refs: Self::Refs<'a>) -> <Ops as PackRows<Q, Kinds>>::Refs<'a> {
                refs.$tail_index
            }
        }
    };
    (@tail_type $short:ident [$tail:ty]) => { $tail };
    (@tail_type $short:ident [$tail:ty] $($item:ty),+) => { $short<$($item,)+ $tail> };
    (@tail_value $short:ident [$tail:ident]) => { $tail };
    (@tail_value $short:ident [$tail:ident] $($field:ident),+) => { $short($($field,)+ $tail) };
}
table_segment!(List1, List0, 1; (A, Pa));
table_segment!(List2, List1, 2; (A, Pa), (B, Pb, b));
table_segment!(List3, List2, 3; (A, Pa), (B, Pb, b), (C, Pc, c));
table_segment!(List4, List3, 4; (A, Pa), (B, Pb, b), (C, Pc, c), (D, Pd, d));
table_segment!(List5, List4, 5; (A, Pa), (B, Pb, b), (C, Pc, c), (D, Pd, d), (E, Pe, e));
table_segment!(List6, List5, 6; (A, Pa), (B, Pb, b), (C, Pc, c), (D, Pd, d), (E, Pe, e), (F, Pf, f));
table_segment!(List7, List6, 7; (A, Pa), (B, Pb, b), (C, Pc, c), (D, Pd, d), (E, Pe, e), (F, Pf, f), (G, Pg, g));
