use core::marker::PhantomData;
use core::mem;

use super::{List, List0, NonEmpty};

/// Looks up the element at a position.
#[diagnostic::on_unimplemented(
    message = "there is no element at position `{I}` in this list",
    label = "the requested position lies outside this list"
)]
pub trait At<I>: List {
    /// The type at position `I`.
    type Item;

    /// Borrow the element at `I`.
    fn at(&self) -> &Self::Item;
    /// Borrow the element at `I` mutably.
    fn at_mut(&mut self) -> &mut Self::Item;
    /// Consume the list and return the element at `I`.
    #[cfg(test)]
    fn into_at(self) -> Self::Item;
}

/// Looks up an element by type, using a position to disambiguate duplicate types.
///
/// ```compile_fail,E0277
/// use nitori_hetero::list::{Lookup, list};
/// let _ = Lookup::<u16, _>::get(&list![false, 'a']);
/// ```
#[diagnostic::on_unimplemented(
    message = "cannot select a value of type `{T}` from this list",
    label = "no element matches the requested type and position"
)]
pub trait Lookup<T, I>: List {
    /// Borrow the selected value of type `T`.
    fn get(&self) -> &T;
    /// Borrow the selected value of type `T` mutably.
    fn get_mut(&mut self) -> &mut T;

    /// Store `value` and return the previous element.
    fn replace(&mut self, value: T) -> T {
        mem::replace(self.get_mut(), value)
    }
}

/// Replaces one element with a value of a possibly different type.
#[cfg(test)]
#[diagnostic::on_unimplemented(
    message = "cannot replace a value of type `{T}` in this list",
    label = "no element matches the requested type and position"
)]
pub(crate) trait Retype<T, I, U>: List {
    type Output: List;

    fn retype(self, value: U) -> Self::Output;
}

// Sculpt::Rest projects through this trait. Keep it public inside this
// private module so the projection can be used from other crates.
/// Removes the element at the inferred or specified position.
///
/// Remaining elements stay in their original order and form a canonical list.
#[diagnostic::on_unimplemented(
    message = "cannot remove a value of type `{T}` from this list",
    label = "no element matches the requested type and position"
)]
pub trait Pluck<T, I>: List {
    /// The list left after removal.
    type Rest: List;

    /// Separate the chosen element from the rest of the list.
    fn pluck(self) -> Removed<T, Self::Rest>;
}

/// An element and the list left after removing it.
pub struct Removed<T, R> {
    /// The removed element.
    pub value: T,
    /// The remaining list.
    pub rest: R,
}

/// A selection position and the positions for the rest of the selection.
///
/// Each position refers to the list remaining at that step.
pub struct Select<I, Tail>(PhantomData<(I, Tail)>);

/// End of a selection plan.
pub struct Stop;

/// Selects elements into a list in the requested order, keeping unselected
/// elements in their original order.
///
/// ```
/// use nitori_hetero::list::{List, Sculpt, Selection, list};
///
/// let Selection { selected, rest }: Selection<List![char, u8], _> =
///     list![1u8, true, 'x'].sculpt();
/// assert_eq!(selected, list!['x', 1]);
/// assert_eq!(rest, list![true]);
/// ```
///
/// A selection cannot take the same element twice, even if it is `Copy`.
///
/// ```compile_fail,E0277
/// use nitori_hetero::list::{List, Sculpt, Selection, list};
/// let _: Selection<List![u8, u8], _> = list![1u8].sculpt();
/// ```
///
/// Requiring an empty remainder ensures that every element was selected.
///
/// ```compile_fail,E0308
/// use nitori_hetero::list::{List, List0, Sculpt, Selection, list};
/// let selection: Selection<List![u8], _> = list![1u8, true].sculpt();
/// let _: List0 = selection.rest;
/// ```
pub trait Sculpt<Target: List, Plan>: List {
    /// The list of unselected elements.
    type Rest: List;

    /// Partition the list according to the selection plan.
    fn sculpt(self) -> Selection<Target, Self::Rest>;
}

/// The selected elements and the elements left over.
pub struct Selection<T, R> {
    /// The requested elements in target order.
    pub selected: T,
    /// The unselected elements in their original order.
    pub rest: R,
}

impl<L: List> Sculpt<List0, Stop> for L {
    type Rest = L;

    fn sculpt(self) -> Selection<List0, L> {
        Selection {
            selected: List0,
            rest: self,
        }
    }
}

impl<L, Target, I, Tail> Sculpt<Target, Select<I, Tail>> for L
where
    Target: NonEmpty,
    L: Pluck<Target::Head, I>,
    L::Rest: Sculpt<Target::Tail, Tail>,
{
    type Rest = <L::Rest as Sculpt<Target::Tail, Tail>>::Rest;

    fn sculpt(self) -> Selection<Target, Self::Rest> {
        let Removed { value, rest } = self.pluck();
        let Selection { selected, rest } = rest.sculpt();
        Selection {
            selected: Target::join_head(value, selected),
            rest,
        }
    }
}
