//! Iteration with items that can borrow from the iterator.
//!
//! Implement [`LendNext`] on a mutable reference to an iterator. Each
//! call can then lend out part of the iterator for that borrow alone.
//! Use [`FromIter`] when an ordinary [`Iterator`] already supplies the items.
#![no_std]
#![forbid(unsafe_code)]
#![warn(missing_docs)]

/// One step of an iterator that can lend out its own storage.
///
/// Implement this trait for `&'a mut I`. The call consumes the reference,
/// and the item can borrow the iterator for `'a`. A consumer can constrain
/// the items for every such borrow, even when the input itself is borrowed.
///
/// ```
/// use nitori_iter::LendNext;
///
/// struct Pairs<'input> {
///     bytes: &'input [u8],
///     pair: [u8; 2],
/// }
///
/// impl<'a> LendNext for &'a mut Pairs<'_> {
///     type Item = &'a [u8; 2];
///
///     fn lend_next(self) -> Option<Self::Item> {
///         let (pair, rest) = self.bytes.split_first_chunk::<2>()?;
///         self.pair = *pair;
///         self.bytes = rest;
///         Some(&self.pair)
///     }
/// }
///
/// fn byte_count<I>(mut iter: I) -> usize
/// where
///     for<'a> &'a mut I: LendNext<Item: AsRef<[u8]>>,
/// {
///     let mut total = 0;
///     while let Some(pair) = iter.lend_next() {
///         total += pair.as_ref().len();
///     }
///     total
/// }
///
/// let input = [1, 2, 3, 4];
/// assert_eq!(byte_count(Pairs { bytes: &input, pair: [0; 2] }), 4);
/// ```
///
/// A borrow of reusable storage must end before the next step.
///
/// ```compile_fail,E0499
/// use nitori_iter::LendNext;
///
/// struct Counter(u8);
///
/// impl<'a> LendNext for &'a mut Counter {
///     type Item = &'a u8;
///
///     fn lend_next(self) -> Option<Self::Item> {
///         self.0 = self.0.checked_add(1)?;
///         Some(&self.0)
///     }
/// }
///
/// let mut counter = Counter(0);
/// let first = counter.lend_next().unwrap();
/// let second = counter.lend_next().unwrap();
/// assert_ne!(first, second);
/// ```
pub trait LendNext {
    /// The item returned by this step, possibly borrowing the iterator.
    type Item;

    /// Advances once, returning `None` if there is no item at this step.
    fn lend_next(self) -> Option<Self::Item>;
}

/// Adapts an [`Iterator`] to [`LendNext`] without changing its item type.
///
/// Items that borrow the original input can remain live across steps.
/// Each call delegates directly to [`Iterator::next`], including calls
/// after the first `None`.
///
/// ```
/// use nitori_iter::{FromIter, LendNext};
///
/// let input = [10, 20];
/// let mut iter = FromIter(input.iter());
/// let first = iter.lend_next().unwrap();
/// let second = iter.lend_next().unwrap();
/// assert_eq!((*first, *second), (10, 20));
/// ```
pub struct FromIter<I>(pub I);

impl<I: Iterator> LendNext for &mut FromIter<I> {
    type Item = I::Item;

    fn lend_next(self) -> Option<Self::Item> {
        self.0.next()
    }
}
