//! Combine the metadata of successful reads and received items.
use crate::{ChunkSegment, Combine, Read, ReadChunk, ReadSegment, ReceiveItem, Skip, Value};
use core::{
    borrow::BorrowMut,
    fmt,
    marker::PhantomData,
    num::NonZeroUsize,
    pin::Pin,
    task::{Context, Poll, ready},
};
use nitori_call::{
    AccessPlan, Lent, ProvideAccess, Receiver, ReceiverAccess, ReceiverFamily, ViewProjection,
    project_access,
};

type ReadPoll<E, M> = Poll<Result<Option<ReadSegment<M>>, E>>;
type ChunkPoll<C, E, M> = Poll<Result<Option<ChunkSegment<C, M>>, E>>;
type ItemPoll<T, E, M> = Poll<Result<Option<Value<T, M>>, E>>;

/// The inner IO and the accumulated metadata returned by [`MergedMetadata::into_parts`].
#[derive(Debug)]
pub struct MergedMetadataParts<IO, B> {
    /// The wrapped IO.
    pub io: IO,
    /// The stored value or borrow of the accumulated metadata.
    pub merged: B,
}

pin_project_lite::pin_project! {
    /// A source that combines the metadata from successful reads and received
    /// items and reports `()`.
    ///
    /// Read, chunk and item metadata are combined in order with [`Combine`]. Skips
    /// and remainder queries pass through without updating the accumulated metadata.
    /// The accumulated metadata persists between calls on a wrapped receiver.
    pub struct MergedMetadata<IO, M, B = M> {
        #[pin]
        io: IO,
        merged: B,
        metadata: PhantomData<fn() -> M>,
    }
}

impl<IO, M> MergedMetadata<IO, M> {
    /// Wrap `io` with an owned accumulator. Start with its `Default` value
    /// to accumulate only the metadata read through this wrapper.
    pub const fn new(io: IO, merged: M) -> Self {
        Self {
            io,
            merged,
            metadata: PhantomData,
        }
    }
}

impl<'m, IO, M> MergedMetadata<IO, M, &'m mut M> {
    /// Wrap `io`, combining metadata into the caller's accumulator.
    pub const fn borrowing(io: IO, merged: &'m mut M) -> Self {
        Self {
            io,
            merged,
            metadata: PhantomData,
        }
    }
}

impl<IO, M, B> MergedMetadata<IO, M, B> {
    /// Borrow the inner IO.
    pub const fn get_ref(&self) -> &IO {
        &self.io
    }

    /// Borrow the inner IO mutably.
    pub fn get_mut(&mut self) -> &mut IO {
        &mut self.io
    }

    /// Borrow the pinned inner IO.
    pub fn get_pin_mut(self: Pin<&mut Self>) -> Pin<&mut IO> {
        self.project().io
    }

    /// Borrow the accumulated metadata.
    pub const fn merged(&self) -> &B {
        &self.merged
    }

    /// Return the inner IO and the accumulated metadata.
    pub fn into_parts(self) -> MergedMetadataParts<IO, B> {
        MergedMetadataParts {
            io: self.io,
            merged: self.merged,
        }
    }
    fn poll_read_with<O: ?Sized, E>(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        output: &mut O,
        read: impl FnOnce(Pin<&mut IO>, &mut Context<'_>, &mut O) -> ReadPoll<E, M>,
    ) -> ReadPoll<E, ()>
    where
        B: BorrowMut<M>,
        M: Combine,
    {
        let this = self.project();
        let segment = ready!(read(this.io, cx, output))?;
        Poll::Ready(Ok(segment.map(|ReadSegment { count, metadata }| {
            merge(this.merged.borrow_mut(), metadata);
            ReadSegment {
                count,
                metadata: (),
            }
        })))
    }
    fn poll_read_chunk_with<C, E>(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        maximum: NonZeroUsize,
        read: impl FnOnce(Pin<&mut IO>, &mut Context<'_>, NonZeroUsize) -> ChunkPoll<C, E, M>,
    ) -> ChunkPoll<C, E, ()>
    where
        B: BorrowMut<M>,
        M: Combine,
    {
        let this = self.project();
        let segment = ready!(read(this.io, cx, maximum))?;
        Poll::Ready(Ok(segment.map(|ChunkSegment { chunk, metadata }| {
            merge(this.merged.borrow_mut(), metadata);
            ChunkSegment {
                chunk,
                metadata: (),
            }
        })))
    }
    fn poll_receive_item_with<T, E>(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        receive: impl FnOnce(Pin<&mut IO>, &mut Context<'_>) -> ItemPoll<T, E, M>,
    ) -> ItemPoll<T, E, ()>
    where
        B: BorrowMut<M>,
        M: Combine,
    {
        let this = self.project();
        let item = ready!(receive(this.io, cx))?;
        Poll::Ready(Ok(item.map(|Value { value, metadata }| {
            merge(this.merged.borrow_mut(), metadata);
            Value {
                value,
                metadata: (),
            }
        })))
    }
}

impl<IO, M, B: fmt::Debug> fmt::Debug for MergedMetadata<IO, M, B> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MergedMetadata")
            .field("merged", &self.merged)
            .finish_non_exhaustive()
    }
}

fn merge<M: Combine>(into: &mut M, next: M) {
    *into = core::mem::take(into).combine(next);
}

/// The family of a view of `F` that accumulates metadata of type `M`.
pub struct Merging<F, M>(PhantomData<fn(F) -> F>, PhantomData<M>);

impl<F: ReceiverFamily, M> ReceiverFamily for Merging<F, M> {
    type ReceiverView<'v>
        = MergedMetadata<F::ReceiverView<'v>, M, &'v mut M>
    where
        Self: 'v;
}

struct MergeView<M>(PhantomData<M>);

impl<F: ReceiverFamily, M> ViewProjection<F> for MergeView<M> {
    type State = M;
    type Family = Merging<F, M>;
    fn project<'v>(
        view: F::ReceiverView<'v>,
        state: &'v mut Self::State,
    ) -> <Self::Family as ReceiverFamily>::ReceiverView<'v>
    where
        F: 'v,
        Self::Family: 'v,
    {
        MergedMetadata::borrowing(view, state)
    }
}

impl<R: Receiver, M, B: BorrowMut<M>> Receiver for MergedMetadata<R, M, B> {
    type Family = Merging<R::Family, M>;
    fn view<'v>(self: Pin<&'v mut Self>) -> <Self::Family as ReceiverFamily>::ReceiverView<'v>
    where
        Self::Family: 'v,
    {
        let this = self.project();
        <MergeView<M> as ViewProjection<R::Family>>::project(
            this.io.view(),
            this.merged.borrow_mut(),
        )
    }
}

impl<A: ReceiverAccess, M, B: BorrowMut<M>> ProvideAccess for MergedMetadata<A, M, B> {
    type AccessFamily = Merging<Lent<A::Family>, M>;
    type Lentness = <A as ProvideAccess>::Lentness;
    fn access_plan<'a>(
        &'a mut self,
    ) -> impl AccessPlan<'a, Family = Self::AccessFamily, Lentness = Self::Lentness> {
        project_access::<_, MergeView<M>>(&mut self.io, self.merged.borrow_mut())
    }
}

crate::declare_capabilities!(for [F, M] Merging<F, M>, inner F {
    Read: with(poll_read_with) Metadata = () where [F: Read<Metadata = M>, M: Combine],
    ReadChunk: with(poll_read_chunk_with) where [F: ReadChunk<Metadata = M>, M: Combine],
    Skip: pass where [F: Skip<Metadata = M>, M: Combine],
    AtEnd: pass,
    ExactLen: pass,
    Write: pass,
    WriteLent: pass,
    Flush: pass,
    ReceiveItem: with(poll_receive_item_with) Metadata = ()
        where [F: ReceiveItem<Metadata = M>, M: Combine],
    SendItem: pass,
});
