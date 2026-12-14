//! Sources read one segment at a time.
use crate::{CallSlot, Operation, ReceiverFamily, ReceiverSlot, Start};
use core::{
    pin::Pin,
    task::{Context, Poll, ready},
};

/// A family whose capability operations work inside one segment at a time,
/// such as the payload of one frame: a read reaches EOF at the end of the
/// segment, and an operation run on the view first moves the source into the
/// next segment, or records that the source has ended.
///
/// The family answers from its state, without polling or reading, whether
/// that operation is due before the next capability operation, and gives it;
/// the operation changes the state through the view and reports only whether
/// it succeeded. A caller keeps the running operation in a [`CallSlot`] that
/// outlives its views, so an operation cut short by dropping a view continues
/// with the next one, and calls [`poll_ready`](Self::poll_ready) before each
/// capability operation.
///
/// An operation that fails records the failure in the family's state through
/// the view, so that later capability operations report it; `poll_ready`
/// only hands the error on.
pub trait Segmented: ReceiverFamily {
    /// The operation that moves the source into its next segment.
    type NextSegment: Operation<Self, Output = Result<(), Self::NextSegmentError>>
        + for<'s> Start<'s, ReceiverSlot<'s, Self>>;
    /// Why the source could not move into its next segment.
    type NextSegmentError;

    /// The operation due before the next capability operation, when the
    /// current segment is used up, or `None` when none is. It neither polls
    /// nor reads or writes bytes: it answers from the view's state. A state
    /// that no such operation will change, such as an end or a failure that
    /// was recorded, answers `None`, and the capability operation then
    /// reports it.
    fn next_segment<'v>(view: Pin<&Self::ReceiverView<'v>>) -> Option<Self::NextSegment>
    where
        Self: 'v;

    /// Run the operations due before a capability operation: ask
    /// [`next_segment`](Self::next_segment), and while it gives one, run it
    /// in `slot` to completion and ask again. An operation already running
    /// in `slot` continues first. `Ready(Ok(()))` means none is due and the
    /// capability operation can proceed. A failed operation's error is
    /// returned as it is.
    ///
    /// Families do not override this method. A family whose operations
    /// always leave another one due makes it loop without returning.
    fn poll_ready<'v>(
        mut slot: Pin<&mut CallSlot<Self, Self::NextSegment>>,
        mut view: Pin<&mut Self::ReceiverView<'v>>,
        cx: &mut Context<'_>,
    ) -> Poll<Result<(), Self::NextSegmentError>>
    where
        Self: 'v,
    {
        while let Some(result) = ready!(slot.as_mut().poll_with(
            view.as_mut(),
            cx,
            Self::next_segment
        )) {
            result?;
        }
        Poll::Ready(Ok(()))
    }
}
