//! A heterogeneous sequence with a canonical segmented shape.

mod macros;
mod select;
mod shapes;
#[cfg(test)]
mod tests;

pub use crate::{List, for_list_shapes, list, list_pat};
pub use select::{At, Lookup, Sculpt, Select, Selection, Stop};
pub use shapes::{List0, List1, List2, List3, List4, List5, List6, List7};

mod sealed {
    pub trait List {}
    pub trait FullList {}
}

/// A canonical heterogeneous list.
///
/// Even when the first segment is unknown, a generic caller can prepend a
/// value and produce another canonical list.
///
/// ```
/// use nitori_hetero::list::{List, list};
///
/// fn prepend<L: List, T>(tail: L, value: T) -> L::Prepended<T> {
///     tail.prepend(value)
/// }
///
/// let result: List![u8, bool, &str] = prepend(list![true, "tail"], 3);
/// assert_eq!(result, list![3, true, "tail"]);
/// ```
pub trait List: sealed::List + Sized {
    /// Number of elements, counting both the first segment and its tail.
    const LEN: usize;

    /// Canonical shape with `T` inserted first.
    type Prepended<T>: List;

    /// Inserts a value before all existing elements.
    fn prepend<T>(self, value: T) -> Self::Prepended<T>;
}

/// A full segment followed by full segments, or the empty list.
///
/// This sealed bound restricts the tail of each segment.
///
/// ```compile_fail,E0277
/// use nitori_hetero::list::{List0, List1};
/// let _ = List1(1, List1(2, List0));
/// ```
pub trait FullList: List + sealed::FullList {
    #[doc(hidden)]
    type FirstOr<T>;
    #[doc(hidden)]
    type Shifted<T>: FullList;

    #[doc(hidden)]
    fn shift_append<T>(self, value: T) -> HeadTail<Self::FirstOr<T>, Self::Shifted<T>>;
}

/// A list with a first element.
pub trait NonEmpty: List {
    type Head;
    type Tail: List;

    fn pop_head(self) -> HeadTail<Self::Head, Self::Tail>;
    fn join_head(head: Self::Head, tail: Self::Tail) -> Self;
}

/// The elements of a nonempty list split at its first position.
pub struct HeadTail<H, T> {
    pub head: H,
    pub tail: T,
}

/// Appends one element to the end of a list.
pub trait Append<T>: List {
    type Output: List;

    fn append(self, value: T) -> Self::Output;
}

/// Concatenates two lists in their original order.
///
/// ```
/// use nitori_hetero::list::{Concat, List, list};
///
/// let combined: List![u8, bool, char] = list![1u8, true].concat(list!['x']);
/// assert_eq!(combined, list![1, true, 'x']);
/// ```
pub trait Concat<Rhs: List>: List {
    type Output: List;

    fn concat(self, rhs: Rhs) -> Self::Output;
}

impl<Rhs: List> Concat<Rhs> for List0 {
    type Output = Rhs;

    fn concat(self, rhs: Rhs) -> Rhs {
        rhs
    }
}

impl<L: NonEmpty, Rhs: List> Concat<Rhs> for L
where
    L::Tail: Concat<Rhs>,
{
    type Output = <<L::Tail as Concat<Rhs>>::Output as List>::Prepended<L::Head>;

    fn concat(self, rhs: Rhs) -> Self::Output {
        let HeadTail { head, tail } = self.pop_head();
        tail.concat(rhs).prepend(head)
    }
}

/// Shared references to the list's elements in their original positions.
pub trait ToRef<'a>: List {
    type Output: List;

    fn to_ref(&'a self) -> Self::Output;
}

/// Disjoint mutable references to the list's elements in their original positions.
pub trait ToMut<'a>: List {
    type Output: List;

    fn to_mut(&'a mut self) -> Self::Output;
}

/// Handles one element of a heterogeneous list.
#[cfg(test)]
pub(crate) trait Handle<T> {
    fn handle(&mut self, value: &T);
}

/// Visits every element from first to last with static dispatch.
#[cfg(test)]
pub(crate) trait Visit<V>: List {
    fn visit(&self, visitor: &mut V);
}
