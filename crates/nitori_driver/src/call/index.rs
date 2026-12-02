//! Segment positions in a composition's generated kind tables.

use nitori_hetero::position::{In, Next};

use super::{
    Composition, KindsOf,
    pack::{EmptyTable, KindDesc, KindList, KindOps, PackList, PackRows, TableOf},
};

/// A position in the canonical list of a composition's kinds.
pub trait PackIndex: 'static {
    /// Where this position lies in the original kind order.
    fn number<Q: Composition, L: KindList<Q>>() -> usize;
    /// The kind at this position.
    type Desc<Q: Composition, L: KindList<Q>>: KindDesc<Q>;
    /// The kind's declared operations.
    type Ops<Q: Composition, L: KindList<Q>, P: PackRows<Q, L>>: KindOps<Q, Self::Desc<Q, L>>;
    /// Selects the node table at this position.
    #[allow(clippy::type_complexity)]
    fn table<'a, Q: Composition, L: KindList<Q>, P: PackRows<Q, L>>(
        refs: P::Refs<'a>,
        end: &'a mut EmptyTable<Q>,
    ) -> &'a mut TableOf<Q, Self::Desc<Q, L>, Self::Ops<Q, L, P>>;
}

impl PackIndex for In<0> {
    fn number<Q: Composition, L: KindList<Q>>() -> usize {
        0
    }
    type Desc<Q: Composition, L: KindList<Q>> = L::Head;
    type Ops<Q: Composition, L: KindList<Q>, P: PackRows<Q, L>> = P::Head;

    fn table<'a, Q: Composition, L: KindList<Q>, P: PackRows<Q, L>>(
        refs: P::Refs<'a>,
        end: &'a mut EmptyTable<Q>,
    ) -> &'a mut TableOf<Q, L::Head, P::Head> {
        P::head_ref(refs, end)
    }
}

macro_rules! in_segment {
    ($slot:literal, $previous:literal) => {
        impl PackIndex for In<$slot> {
            fn number<Q: Composition, L: KindList<Q>>() -> usize {
                $slot
            }
            type Desc<Q: Composition, L: KindList<Q>> =
                <In<$previous> as PackIndex>::Desc<Q, L::Tail>;
            type Ops<Q: Composition, L: KindList<Q>, P: PackRows<Q, L>> =
                <In<$previous> as PackIndex>::Ops<Q, L::Tail, P::Tail>;

            fn table<'a, Q: Composition, L: KindList<Q>, P: PackRows<Q, L>>(
                refs: P::Refs<'a>,
                end: &'a mut EmptyTable<Q>,
            ) -> &'a mut TableOf<Q, Self::Desc<Q, L>, Self::Ops<Q, L, P>> {
                In::<$previous>::table::<Q, L::Tail, P::Tail>(P::tail_refs(refs), end)
            }
        }
    };
}
in_segment!(1, 0);
in_segment!(2, 1);
in_segment!(3, 2);
in_segment!(4, 3);
in_segment!(5, 4);
in_segment!(6, 5);

impl<I: PackIndex> PackIndex for Next<I> {
    fn number<Q: Composition, L: KindList<Q>>() -> usize {
        L::WIDTH + I::number::<Q, L::SegmentTail>()
    }
    type Desc<Q: Composition, L: KindList<Q>> = I::Desc<Q, L::SegmentTail>;
    type Ops<Q: Composition, L: KindList<Q>, P: PackRows<Q, L>> =
        I::Ops<Q, L::SegmentTail, P::SegmentTail>;

    fn table<'a, Q: Composition, L: KindList<Q>, P: PackRows<Q, L>>(
        refs: P::Refs<'a>,
        end: &'a mut EmptyTable<Q>,
    ) -> &'a mut TableOf<Q, Self::Desc<Q, L>, Self::Ops<Q, L, P>> {
        I::table::<Q, L::SegmentTail, P::SegmentTail>(P::segment_refs(refs), end)
    }
}

/// The rows of a composition in kind order.
pub type RowsOf<Q> = <<Q as Composition>::Pack as PackList<Q, KindsOf<Q>>>::Rows;
/// The kind at the position `I`.
pub type IxDesc<Q, I> = <I as PackIndex>::Desc<Q, KindsOf<Q>>;
/// The operations at the position `I`.
pub type IxOps<Q, I> = <I as PackIndex>::Ops<Q, KindsOf<Q>, RowsOf<Q>>;
/// The full key of nodes of this kind.
pub type IxFk<Q, I> = <IxDesc<Q, I> as KindDesc<Q>>::Fk;
/// What a node starts from.
pub type IxStart<Q, I> = <<IxDesc<Q, I> as KindDesc<Q>>::Kind as crate::structure::NodeKind>::Start;
/// Why a node ends.
pub type IxEndReason<Q, I> =
    <<IxDesc<Q, I> as KindDesc<Q>>::Kind as crate::structure::NodeKind>::EndReason;

/// The table of the kind at `I` among `Q`'s tables.
#[allow(clippy::type_complexity)]
pub(crate) fn ix_table<Q: Composition, I: PackIndex>(
    tables: &mut <Q::Pack as PackList<Q, KindsOf<Q>>>::Tables,
) -> &mut TableOf<Q, IxDesc<Q, I>, IxOps<Q, I>> {
    let (refs, end) = Q::Pack::table_refs(tables);
    I::table::<Q, KindsOf<Q>, RowsOf<Q>>(refs, end)
}
