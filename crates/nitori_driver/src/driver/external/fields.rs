//! Resolves simultaneous needs against a row or an ancestor path.

use core::marker::PhantomData;

use nitori_hetero::list::{FullList, List, List0, NonEmpty, for_list_shapes};

use crate::{
    call::{Composition, PartsOf},
    driver::{OperationContext, operation_context},
    id::{False, NumberEq},
    need::{ComponentWaker, EmptyPos, Mut, Need, Pos, Ref, View, WakerOf},
    structure::{KindFor, NodeKind},
};

use super::{Fact, Fact2, Loan, PathRow, PathSlots, Project, RowSlots, Slot, SlotAt};

/// A component that has one registration in the given kind's row.
pub trait LocalField<F: Fact2> {
    /// The composition-local column of the component.
    type Column;
}

/// A component that has one registration on the path from the kind to the root.
#[diagnostic::on_unimplemented(message = "no unique component on the path to the root")]
pub trait VisibleField<F: Fact2> {
    /// The kind that owns the component.
    type Owner: NodeKind;
    /// The composition-local column of the component.
    type Column;
}

pub struct InRow;
pub struct OnPath;

pub trait Slots<Q: Composition, K> {
    type Split<'a>;
}

impl<Q: RowSlots<Fact<K>>, K: KindFor<PartsOf<Q>>> Slots<Q, K> for InRow {
    type Split<'a> = Q::Row<'a>;
}

impl<Q: PathSlots<Fact<K>>, K> Slots<Q, K> for OnPath {
    type Split<'a> = Q::Path<'a>;
}

pub trait Field<Q: Composition, K, T: 'static>: Slots<Q, K> {
    type Column;
    fn waker(split: &mut Self::Split<'_>) -> ComponentWaker;
    fn field<'s, 'a>(split: &'s mut Self::Split<'a>) -> &'s mut Slot<'a, T>;
}

impl<Q, K, T: 'static> Field<Q, K, T> for InRow
where
    Q: LocalField<Fact<(K, T)>> + SlotAt<Fact<(K, <Q as LocalField<Fact<(K, T)>>>::Column, T)>>,
    K: KindFor<PartsOf<Q>>,
{
    type Column = Q::Column;

    fn field<'s, 'a>(split: &'s mut Self::Split<'a>) -> &'s mut Slot<'a, T> {
        Q::slot(split)
    }
    fn waker(split: &mut Self::Split<'_>) -> ComponentWaker {
        Q::waker(split)
    }
}

impl<Q, K, T: 'static> Field<Q, K, T> for OnPath
where
    Q: VisibleField<Fact<(K, T)>>
        + PathRow<Fact<(K, Q::Owner)>>
        + SlotAt<Fact<(Q::Owner, Q::Column, T)>>,
    Q::Owner: KindFor<PartsOf<Q>>,
{
    type Column = Q::Column;

    fn field<'s, 'a>(split: &'s mut Self::Split<'a>) -> &'s mut Slot<'a, T> {
        Q::slot(Q::row(split))
    }
    fn waker(split: &mut Self::Split<'_>) -> ComponentWaker {
        Q::waker(Q::row(split))
    }
}

// Each expression records the columns it uses. A shared/shared pair is fine,
// while a pair involving an exclusive use must name different columns.
pub struct NoColumns;
pub struct Uses<Column, Mode>(PhantomData<(Column, Mode)>);
pub struct Both<Head, Tail>(PhantomData<(Head, Tail)>);
pub struct Shared;
pub struct Exclusive;

#[diagnostic::on_unimplemented(
    message = "overlapping exclusive borrow of a component in an external loan"
)]
pub trait DifferentColumns {}

impl DifferentColumns for False {}

pub trait Allows<Column, Mode> {}

impl<Column, Mode> Allows<Column, Mode> for NoColumns {}
impl<A, B> Allows<A, Shared> for Uses<B, Shared> {}
impl<A: NumberEq<B, Out: DifferentColumns>, B> Allows<A, Exclusive> for Uses<B, Shared> {}
impl<A: NumberEq<B, Out: DifferentColumns>, B, Mode> Allows<A, Mode> for Uses<B, Exclusive> {}
impl<C, Mode, Head: Allows<C, Mode>, Tail: Allows<C, Mode>> Allows<C, Mode> for Both<Head, Tail> {}

pub trait Compatible<Other> {}

impl<Other> Compatible<Other> for NoColumns {}
impl<C, Mode, Other: Allows<C, Mode>> Compatible<Other> for Uses<C, Mode> {}
impl<Other, Head: Compatible<Other>, Tail: Compatible<Other>> Compatible<Other>
    for Both<Head, Tail>
{
}

#[diagnostic::on_unimplemented(
    message = "this need form is not yet supported in a list of simultaneous external loans"
)]
pub trait Simultaneous<Q: Composition, K, S: Slots<Q, K>>: Need {
    type Position: Pos;
    type Columns;
    fn borrow<'a>(
        split: &mut S::Split<'a>,
        context: &OperationContext<'a, Q>,
    ) -> View<'a, Self, Self::Position>;
}

macro_rules! field_needs {
    ($(($need:ident, $mode:ident, $borrow:ident)),+ $(,)?) => {$(
        impl<Q: Composition, K, S: Field<Q, K, T>, T: 'static> Simultaneous<Q, K, S> for $need<T> {
            type Position = EmptyPos;
            type Columns = Uses<S::Column, $mode>;

            fn borrow<'a>(split: &mut S::Split<'a>, _: &OperationContext<'a, Q>) -> View<'a, Self, EmptyPos> {
                S::field(split).$borrow()
            }
        }

        impl<Q: PathSlots<Fact<K>>, K: NodeKind, T: 'static> Project<Q, K> for $need<T>
        where
            Self: Simultaneous<Q, K, OnPath, Position = EmptyPos>,
        {
            type Position = EmptyPos;

            fn project(loan: Loan<'_, Q>) -> View<'_, Self, EmptyPos> {
                borrow_path::<Q, K, Self>(loan)
            }
        }
    )+};
}

field_needs!((Mut, Exclusive, take), (Ref, Shared, share));

impl<Q: Composition, K, S: Field<Q, K, T>, T: 'static> Simultaneous<Q, K, S> for WakerOf<T> {
    type Position = EmptyPos;
    type Columns = NoColumns;

    fn borrow<'a>(split: &mut S::Split<'a>, _: &OperationContext<'a, Q>) -> ComponentWaker {
        S::waker(split)
    }
}

impl<Q: PathSlots<Fact<K>>, K: NodeKind, T: 'static> Project<Q, K> for WakerOf<T>
where
    Q: VisibleField<Fact<(K, T)>>,
    Self: Simultaneous<Q, K, OnPath, Position = EmptyPos>,
{
    type Position = EmptyPos;
    fn project(loan: Loan<'_, Q>) -> View<'_, Self, EmptyPos> {
        borrow_path::<Q, K, Self>(loan)
    }
}

impl<Q: Composition, K, S: Slots<Q, K>> Simultaneous<Q, K, S> for List0 {
    type Position = EmptyPos;
    type Columns = NoColumns;

    fn borrow<'a>(_: &mut S::Split<'a>, _: &OperationContext<'a, Q>) -> List0 {
        List0
    }
}

impl<Q: Composition, K: NodeKind> Project<Q, K> for List0 {
    type Position = EmptyPos;

    fn project(_: Loan<'_, Q>) -> List0 {
        List0
    }
}

pub struct ListPosition<H, T>(PhantomData<(H, T)>);

impl<H: Pos, T: Pos> Pos for ListPosition<H, T> {
    type Head = H;
    type Tail = T;
}

pub type FieldPosition<Q, K, S, N> = <N as Simultaneous<Q, K, S>>::Position;
pub trait JoinView<H, T> {
    fn join(head: H, tail: T) -> Self;
}

impl<H, T: List, V: NonEmpty<Head = H, Tail = T>> JoinView<H, T> for V {
    fn join(head: H, tail: T) -> Self {
        V::join_head(head, tail)
    }
}

type Head<L> = <L as NonEmpty>::Head;
type Tail<L> = <L as NonEmpty>::Tail;
type ListPos<Q, K, S, L> =
    ListPosition<FieldPosition<Q, K, S, Head<L>>, FieldPosition<Q, K, S, Tail<L>>>;

macro_rules! simultaneous_lists {
    (empty $empty:path) => {};
    (segment $krate:ident::list::$shape:ident; $tail:ident $unused:ident;
        $(($item:ident $value:ident))+
    ) => {
        impl<Q: Composition, K, S: Slots<Q, K>, $($item,)+ $tail: FullList>
            Simultaneous<Q, K, S> for $krate::list::$shape<$($item,)+ $tail>
        where
            Self: Need + NonEmpty,
            Head<Self>: Simultaneous<Q, K, S,
                Columns: Compatible<<Tail<Self> as Simultaneous<Q, K, S>>::Columns>>,
            Tail<Self>: Simultaneous<Q, K, S>,
            for<'a> View<'a, Self, ListPos<Q, K, S, Self>>: JoinView<
                View<'a, Head<Self>, FieldPosition<Q, K, S, Head<Self>>>,
                View<'a, Tail<Self>, FieldPosition<Q, K, S, Tail<Self>>>,
            >,
        {
            type Position = ListPos<Q, K, S, Self>;
            type Columns = Both<
                <Head<Self> as Simultaneous<Q, K, S>>::Columns,
                <Tail<Self> as Simultaneous<Q, K, S>>::Columns,
            >;

            fn borrow<'a>(split: &mut S::Split<'a>, context: &OperationContext<'a, Q>)
                -> View<'a, Self, Self::Position>
            {
                let head = Head::<Self>::borrow(split, context);
                let tail = Tail::<Self>::borrow(split, context);
                JoinView::join(head, tail)
            }
        }

        impl<Q: PathSlots<Fact<K>>, K: NodeKind, $($item,)+ $tail: FullList> Project<Q, K>
            for $krate::list::$shape<$($item,)+ $tail>
        where
            Self: Simultaneous<Q, K, OnPath>,
        {
            type Position = FieldPosition<Q, K, OnPath, Self>;

            fn project(loan: Loan<'_, Q>) -> View<'_, Self, Self::Position> {
                borrow_path::<Q, K, Self>(loan)
            }
        }
    };
}

for_list_shapes!(simultaneous_lists);

fn borrow_path<Q: PathSlots<Fact<K>>, K, N: Simultaneous<Q, K, OnPath>>(
    loan: Loan<'_, Q>,
) -> View<'_, N, N::Position> {
    let mut split = Q::split_path(loan.root, loan.address);
    let context = operation_context::<Q>(loan.context);
    N::borrow(&mut split, &context)
}
