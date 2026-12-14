//! A source of segments `[kind][length][payload]` that waits once before
//! each byte and before EOF. Its reads, chunk reads, skips and end queries
//! stay inside the current segment's payload of kind 0. Moving into the next
//! segment reads the next head, skipping the payloads of other kinds; kind 0xff is refused.
#![allow(dead_code)]
use bytes::{BufMut, Bytes};
use core::{
    future::{Future, poll_fn},
    num::NonZeroUsize,
    pin::{Pin, pin},
    task::{Context, Poll, Waker, ready},
};
use nitori_call::{
    BorrowedReceiver, Emitter, Operation, ReceiverAccess, ReceiverFamily, ReceiverSlot, Segmented,
    Start, family_receiver,
};
use nitori_io::{AtEnd, ChunkResult, ChunkSegment, Read, ReadChunk, ReadResult, ReadSegment, Skip};

/// The kind of the segments that carry the stream's bytes.
pub const DATA: u8 = 0;
/// A kind that moving into the next segment refuses.
pub const REFUSED: u8 = 0xff;

/// Why the stream cannot be read further.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StreamError {
    /// The source ended inside a payload of kind 0.
    Truncated,
    /// Moving into the next segment failed.
    Head(HeadError),
}

/// Why moving into the next segment failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeadError {
    /// The source ended inside a head or a skipped payload.
    Truncated,
    /// The head has the refused kind.
    Refused,
}

impl From<HeadError> for StreamError {
    fn from(error: HeadError) -> Self {
        Self::Head(error)
    }
}

/// Where the source is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Position {
    /// Inside the payload of a segment of kind 0, with this much left of it.
    Inside { remaining: usize },
    /// After the last segment.
    Ended,
    /// Failed for good.
    Failed(StreamError),
}

#[derive(Debug)]
pub struct Frames<'d> {
    pub bytes: &'d [u8],
    waiting: bool,
    pub position: Position,
}

family_receiver!(impl ['d] for Frames<'d>);

impl<'d> Frames<'d> {
    pub fn new(bytes: &'d [u8]) -> Self {
        Self {
            bytes,
            waiting: false,
            position: Position::Inside { remaining: 0 },
        }
    }

    /// Wait once, then let one step through.
    fn poll_paced(&mut self, cx: &mut Context<'_>) -> Poll<()> {
        if self.waiting {
            self.waiting = false;
            Poll::Ready(())
        } else {
            self.waiting = true;
            cx.waker().wake_by_ref();
            Poll::Pending
        }
    }

    /// The next byte, or `None` at EOF.
    fn poll_byte(&mut self, cx: &mut Context<'_>) -> Poll<Option<u8>> {
        ready!(self.poll_paced(cx));
        let (&byte, rest) = match self.bytes.split_first() {
            Some(split) => split,
            None => return Poll::Ready(None),
        };
        self.bytes = rest;
        Poll::Ready(Some(byte))
    }

    fn fail(&mut self, error: StreamError) -> StreamError {
        self.position = Position::Failed(error);
        error
    }

    /// The payload left in the current segment, or the answer when there is
    /// none.
    fn remaining(&self) -> Result<usize, Result<(), StreamError>> {
        match self.position {
            Position::Failed(error) => Err(Err(error)),
            Position::Ended | Position::Inside { remaining: 0 } => Err(Ok(())),
            Position::Inside { remaining } => Ok(remaining),
        }
    }

    /// Wait, then take up to `maximum` payload bytes that have arrived.
    fn poll_take(
        &mut self,
        cx: &mut Context<'_>,
        remaining: usize,
        maximum: usize,
    ) -> Poll<Result<&'d [u8], StreamError>> {
        ready!(self.poll_paced(cx));
        if self.bytes.is_empty() {
            return Poll::Ready(Err(self.fail(StreamError::Truncated)));
        }
        let count = Ord::min(Ord::min(maximum, remaining), self.bytes.len());
        let (taken, rest) = self.bytes.split_at(count);
        self.bytes = rest;
        self.position = Position::Inside {
            remaining: remaining - count,
        };
        Poll::Ready(Ok(taken))
    }
}

fn source<'a, 'd>(host: Pin<&'a mut BorrowedReceiver<'_, Frames<'d>>>) -> &'a mut Frames<'d> {
    host.get_pin_mut().get_mut()
}

/// One byte per read.
impl Read for Frames<'_> {
    type Error = StreamError;
    type Metadata = ();

    fn poll_read<'v, O: BufMut + ?Sized>(
        host: Pin<&mut Self::ReceiverView<'v>>,
        cx: &mut Context<'_>,
        destination: &mut O,
    ) -> Poll<ReadResult<Self>>
    where
        Self: 'v,
    {
        let this = source(host);
        let remaining = match this.remaining() {
            Ok(remaining) => remaining,
            Err(answer) => return Poll::Ready(answer.map(|()| None)),
        };
        if destination.remaining_mut() == 0 {
            return Poll::Ready(Ok(None));
        }
        let taken = ready!(this.poll_take(cx, remaining, 1))?;
        destination.put_slice(taken);
        Poll::Ready(Ok(NonZeroUsize::new(taken.len()).map(|count| {
            ReadSegment {
                count,
                metadata: (),
            }
        })))
    }
}

/// At most two bytes per chunk.
impl ReadChunk for Frames<'_> {
    type Chunk = Bytes;

    fn poll_read_chunk<'v>(
        host: Pin<&mut Self::ReceiverView<'v>>,
        cx: &mut Context<'_>,
        maximum: NonZeroUsize,
    ) -> Poll<ChunkResult<Self>>
    where
        Self: 'v,
    {
        let this = source(host);
        let remaining = match this.remaining() {
            Ok(remaining) => remaining,
            Err(answer) => return Poll::Ready(answer.map(|()| None)),
        };
        let taken = ready!(this.poll_take(cx, remaining, Ord::min(maximum.get(), 2)))?;
        Poll::Ready(Ok(Some(ChunkSegment {
            chunk: Bytes::copy_from_slice(taken),
            metadata: (),
        })))
    }
}

/// Skips what has arrived of the current payload.
impl Skip for Frames<'_> {
    type Count = usize;

    fn poll_skip<'v, M>(
        host: Pin<&mut Self::ReceiverView<'v>>,
        cx: &mut Context<'_>,
        maximum: M,
    ) -> Poll<Result<Option<usize>, StreamError>>
    where
        Self: 'v,
        M: nitori_io::Min<usize, Output = usize> + Clone,
    {
        let this = source(host);
        let remaining = match this.remaining() {
            Ok(remaining) => remaining,
            Err(answer) => return Poll::Ready(answer.map(|()| None)),
        };
        let wanted = nitori_io::Min::min(maximum, remaining);
        if wanted == 0 {
            return Poll::Ready(Ok(Some(0)));
        }
        let taken = ready!(this.poll_take(cx, remaining, wanted))?;
        Poll::Ready(Ok(Some(taken.len())))
    }
}

/// The end of the current payload.
impl AtEnd for Frames<'_> {
    type RemainderError = StreamError;

    fn poll_at_end<'v>(
        host: Pin<&mut Self::ReceiverView<'v>>,
        cx: &mut Context<'_>,
    ) -> Poll<Result<bool, StreamError>>
    where
        Self: 'v,
    {
        let this = source(host);
        if let Err(answer) = this.remaining() {
            return Poll::Ready(answer.map(|()| true));
        }
        ready!(this.poll_paced(cx));
        if this.bytes.is_empty() {
            return Poll::Ready(Err(this.fail(StreamError::Truncated)));
        }
        Poll::Ready(Ok(false))
    }
}

impl Segmented for Frames<'_> {
    type NextSegment = NextData;
    type NextSegmentError = HeadError;

    fn next_segment<'v>(view: Pin<&Self::ReceiverView<'v>>) -> Option<NextData>
    where
        Self: 'v,
    {
        let position = view.get_ref().0.position;
        (position == Position::Inside { remaining: 0 }).then_some(NextData)
    }
}

/// Read the next head, skipping the segments of other kinds, and record
/// where the source is.
#[derive(Debug)]
pub struct NextData;

impl<'d> Operation<Frames<'d>> for NextData {
    type Output = Result<(), HeadError>;
    type Yield = !;
}

impl<'s, 'd> Start<'s, ReceiverSlot<'s, Frames<'d>>> for NextData {
    type Fut = impl Future<Output = Result<(), HeadError>>;

    fn start(self, mut io: ReceiverSlot<'s, Frames<'d>>, _: Emitter<'s, !>) -> Self::Fut {
        async move {
            loop {
                let Some(kind) = next_byte(&mut io).await else {
                    record(&mut io, Position::Ended).await;
                    return Ok(());
                };
                let Some(length) = next_byte(&mut io).await else {
                    return refuse(&mut io, HeadError::Truncated).await;
                };
                match kind {
                    DATA => {
                        let remaining = usize::from(length);
                        record(&mut io, Position::Inside { remaining }).await;
                        return Ok(());
                    }
                    REFUSED => return refuse(&mut io, HeadError::Refused).await,
                    _ => {
                        for _ in 0..length {
                            if next_byte(&mut io).await.is_none() {
                                return refuse(&mut io, HeadError::Truncated).await;
                            }
                        }
                    }
                }
            }
        }
    }
}

/// What moving into the next segment does on the source through its view.
trait Raw: ReceiverFamily {
    /// The next byte, or `None` at EOF.
    fn poll_byte<'v>(
        host: Pin<&mut Self::ReceiverView<'v>>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<u8>>
    where
        Self: 'v;
    /// Record where the source is.
    fn record<'v>(host: Pin<&mut Self::ReceiverView<'v>>, position: Position)
    where
        Self: 'v;
}

impl Raw for Frames<'_> {
    fn poll_byte<'v>(
        host: Pin<&mut Self::ReceiverView<'v>>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<u8>>
    where
        Self: 'v,
    {
        source(host).poll_byte(cx)
    }

    fn record<'v>(host: Pin<&mut Self::ReceiverView<'v>>, position: Position)
    where
        Self: 'v,
    {
        source(host).position = position;
    }
}

async fn next_byte<A: ReceiverAccess<Family: Raw>>(io: &mut A) -> Option<u8> {
    poll_fn(|cx| io.poll_access(cx, |access, cx| A::Family::poll_byte(access.into_pin(), cx))).await
}

async fn record<A: ReceiverAccess<Family: Raw>>(io: &mut A, position: Position) {
    poll_fn(|cx| {
        io.poll_access(cx, |access, _| {
            A::Family::record(access.into_pin(), position);
            Poll::Ready(())
        })
    })
    .await;
}

async fn refuse<A: ReceiverAccess<Family: Raw>>(
    io: &mut A,
    error: HeadError,
) -> Result<(), HeadError> {
    record(io, Position::Failed(error.into())).await;
    Err(error)
}

/// Poll `future` to completion with a waker that does nothing, and count the
/// polls that returned `Pending`.
pub fn run<T>(future: impl Future<Output = T>) -> (T, usize) {
    let mut future = pin!(future);
    let mut cx = Context::from_waker(Waker::noop());
    for pending in 0..100_000 {
        if let Poll::Ready(value) = future.as_mut().poll(&mut cx) {
            return (value, pending);
        }
    }
    panic!("the future did not finish")
}

/// Poll `future` once.
pub fn poll_once<F: Future>(future: Pin<&mut F>) -> Poll<F::Output> {
    future.poll(&mut Context::from_waker(Waker::noop()))
}
