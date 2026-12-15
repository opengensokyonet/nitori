//! `Whole` values: a value that moved bytes marks the resource until it
//! completes, and the resource refuses everyone else meanwhile (`Midway`);
//! one that fails after it moved bytes interrupts the resource for good
//! (`Interrupted`); one that moved nothing leaves it as it was. On a
//! resource as a receiver, as an access, and behind two kinds of lock.
#![feature(impl_trait_in_assoc_type)]
use bytes::{Buf, BufMut, BytesMut};
use core::{
    future::{Future, poll_fn},
    marker::PhantomData,
    num::NonZeroUsize,
    pin::{Pin, pin},
    task::{Context, Poll, Waker},
};
use nitori_call::{
    AccessPlan, Lent, ProvideAccess, Receiver, ReceiverAccess, ReceiverFamily, ViewProjection,
    call, project_access,
};
use nitori_codec::{
    DecodeFrom, DecodeOn, Poison, PoisonError, PoisonState, Whole, prelude::*, whole::TrackedAccess,
};
use nitori_io::{
    AtEnd, AtEndExt, ChunkResult, ChunkSegment, ExactLen, ExactLenExt, Filled, LentBuffer,
    LentOutcome, LentSegment, Min, Read, ReadChunk, ReadChunkExt, ReadResult, ReadSegment, Skip,
    SkipExt, Write, WriteLent, WriteLentResult, WriteResult, WriteSegment,
    adapters::ReadLimit,
    calls::{ReadArrayError, WriteArrayError},
};
use std::{ops::DerefMut, panic::AssertUnwindSafe};

// ---------------------------------------------------------------------------
// The resource

/// Like the payload of a frame: IO and the record of the `Whole` values on
/// it. A receiver when `R` is one, an access when `R` is one.
struct Payload<R> {
    io: R,
    state: PoisonState,
}

impl<R> Payload<R> {
    fn new(io: R) -> Self {
        Self {
            io,
            state: PoisonState::new(),
        }
    }

    /// What the resource would answer a call from outside any value.
    fn seen(&self) -> Seen {
        seen(self.state.check())
    }
}

/// What [`PoisonState::check`] answers, comparable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Seen {
    InLine,
    Midway,
    Interrupted,
}

fn seen(check: Result<(), PoisonError>) -> Seen {
    match check {
        Ok(()) => Seen::InLine,
        Err(PoisonError::Midway) => Seen::Midway,
        Err(PoisonError::Interrupted) => Seen::Interrupted,
    }
}

struct PayloadFamily<F>(PhantomData<fn(F) -> F>);
pin_project_lite::pin_project! {
    struct PayloadView<'v, F> where F: ReceiverFamily, F: 'v {
        #[pin]
        inner: F::ReceiverView<'v>,
        state: &'v mut PoisonState,
    }
}
impl<F: ReceiverFamily> ReceiverFamily for PayloadFamily<F> {
    type ReceiverView<'v>
        = PayloadView<'v, F>
    where
        Self: 'v;
}
struct PayloadProjection;
impl<F: ReceiverFamily> ViewProjection<F> for PayloadProjection {
    type State = PoisonState;
    type Family = PayloadFamily<F>;
    fn project<'v>(view: F::ReceiverView<'v>, state: &'v mut PoisonState) -> PayloadView<'v, F>
    where
        F: 'v,
        Self::Family: 'v,
    {
        PayloadView { inner: view, state }
    }
}
impl<R: Receiver + Unpin> Receiver for Payload<R> {
    type Family = PayloadFamily<R::Family>;
    fn view<'v>(self: Pin<&'v mut Self>) -> PayloadView<'v, R::Family>
    where
        Self::Family: 'v,
    {
        let this = self.get_mut();
        PayloadView {
            inner: Pin::new(&mut this.io).view(),
            state: &mut this.state,
        }
    }
}
impl<A: ReceiverAccess> ProvideAccess for Payload<A> {
    type AccessFamily = PayloadFamily<Lent<A::Family>>;
    type Lentness = A::Lentness;
    fn access_plan<'a>(
        &'a mut self,
    ) -> impl AccessPlan<'a, Family = Self::AccessFamily, Lentness = Self::Lentness> {
        project_access::<_, PayloadProjection>(&mut self.io, &mut self.state)
    }
}
/// The resource gives its own state, as a receiver and as an access.
impl<F: ReceiverFamily> Poison for PayloadFamily<F> {
    fn visit_poison_state<'v, R>(
        view: Pin<&mut PayloadView<'v, F>>,
        visit: impl FnOnce(&mut PoisonState) -> R,
    ) -> R
    where
        Self: 'v,
    {
        visit(view.project().state)
    }
}

#[derive(Debug)]
enum PayloadError<E> {
    Refused(PoisonError),
    Inner(E),
}

/// The refusal a call ended with before it moved a byte, if any.
fn refusal<T, E>(poll: Poll<Result<T, ReadArrayError<PayloadError<E>>>>) -> Option<Seen> {
    match poll {
        Poll::Ready(Err(ReadArrayError::Receiver {
            source: PayloadError::Refused(refusal),
            completed: 0,
        })) => Some(seen(Err(refusal))),
        _ => None,
    }
}

/// What the call gave, if it completed.
fn ok<T, E>(poll: Poll<Result<T, E>>) -> Option<T> {
    match poll {
        Poll::Ready(Ok(value)) => Some(value),
        _ => None,
    }
}

impl<F: Read> Read for PayloadFamily<F> {
    type Error = PayloadError<F::Error>;
    type Metadata = F::Metadata;
    fn poll_read<'v, O: BufMut + ?Sized>(
        host: Pin<&mut PayloadView<'v, F>>,
        cx: &mut Context<'_>,
        out: &mut O,
    ) -> Poll<ReadResult<Self>>
    where
        Self: 'v,
    {
        let this = host.project();
        if let Err(refusal) = this.state.check() {
            return Poll::Ready(Err(PayloadError::Refused(refusal)));
        }
        F::poll_read(this.inner, cx, out).map_err(PayloadError::Inner)
    }
}
impl<F: Write<()>> Write<()> for PayloadFamily<F> {
    type Error = PayloadError<F::Error>;
    type Report = F::Report;
    fn poll_write<'v, I: Buf + ?Sized>(
        host: Pin<&mut PayloadView<'v, F>>,
        cx: &mut Context<'_>,
        input: &mut I,
        options: &(),
    ) -> Poll<WriteResult<Self, ()>>
    where
        Self: 'v,
    {
        let this = host.project();
        if let Err(refusal) = this.state.check() {
            return Poll::Ready(Err(PayloadError::Refused(refusal)));
        }
        F::poll_write(this.inner, cx, input, options).map_err(PayloadError::Inner)
    }
}
impl<F: Skip> Skip for PayloadFamily<F> {
    type Count = F::Count;
    fn poll_skip<'v, M>(
        host: Pin<&mut PayloadView<'v, F>>,
        cx: &mut Context<'_>,
        maximum: M,
    ) -> Poll<Result<Option<F::Count>, PayloadError<F::Error>>>
    where
        Self: 'v,
        M: Min<F::Count, Output = F::Count> + Clone,
    {
        let this = host.project();
        if let Err(refusal) = this.state.check() {
            return Poll::Ready(Err(PayloadError::Refused(refusal)));
        }
        F::poll_skip(this.inner, cx, maximum).map_err(PayloadError::Inner)
    }
}
impl<F: ReadChunk> ReadChunk for PayloadFamily<F> {
    type Chunk = F::Chunk;
    fn poll_read_chunk<'v>(
        host: Pin<&mut PayloadView<'v, F>>,
        cx: &mut Context<'_>,
        maximum: NonZeroUsize,
    ) -> Poll<ChunkResult<Self>>
    where
        Self: 'v,
    {
        let this = host.project();
        if let Err(refusal) = this.state.check() {
            return Poll::Ready(Err(PayloadError::Refused(refusal)));
        }
        F::poll_read_chunk(this.inner, cx, maximum).map_err(PayloadError::Inner)
    }
}
impl<F: WriteLent<()>> WriteLent<()> for PayloadFamily<F> {
    type Buffer<'l> = F::Buffer<'l>;
    fn poll_write_lent<'v, T, A, Fill>(
        host: Pin<&mut PayloadView<'v, F>>,
        cx: &mut Context<'_>,
        wanted: NonZeroUsize,
        fill: Fill,
    ) -> Poll<WriteLentResult<Self, (), T, A>>
    where
        Self: 'v,
        Fill: for<'l> FnOnce(&mut LentBuffer<Self::Buffer<'l>>) -> Result<Filled<T, ()>, A>,
    {
        let this = host.project();
        if let Err(refusal) = this.state.check() {
            return Poll::Ready(Err(PayloadError::Refused(refusal)));
        }
        F::poll_write_lent(this.inner, cx, wanted, fill).map_err(PayloadError::Inner)
    }
}
impl<F: AtEnd> AtEnd for PayloadFamily<F> {
    type RemainderError = PayloadError<F::RemainderError>;
    fn poll_at_end<'v>(
        host: Pin<&mut PayloadView<'v, F>>,
        cx: &mut Context<'_>,
    ) -> Poll<Result<bool, Self::RemainderError>>
    where
        Self: 'v,
    {
        let this = host.project();
        if let Err(refusal) = this.state.check() {
            return Poll::Ready(Err(PayloadError::Refused(refusal)));
        }
        F::poll_at_end(this.inner, cx).map_err(PayloadError::Inner)
    }
}

impl<F: ExactLen> ExactLen for PayloadFamily<F> {
    type Length = F::Length;
    fn poll_remaining_len<'v>(
        host: Pin<&mut PayloadView<'v, F>>,
        cx: &mut Context<'_>,
    ) -> Poll<Result<F::Length, Self::RemainderError>>
    where
        Self: 'v,
    {
        let this = host.project();
        if let Err(refusal) = this.state.check() {
            return Poll::Ready(Err(PayloadError::Refused(refusal)));
        }
        F::poll_remaining_len(this.inner, cx).map_err(PayloadError::Inner)
    }
}

// ---------------------------------------------------------------------------
// The IO under it

/// Gives one byte per read while its budget lasts, then waits once and
/// takes `refill` as its new budget; fails at the end of its data, and
/// panics on reading `!`. Skips without a budget, up to what is left of its
/// data: a zero maximum gives `Some(0)`.
struct Dribble {
    data: &'static [u8],
    budget: usize,
    refill: usize,
}
nitori_call::family_receiver!(impl [] for Dribble);
impl Read for Dribble {
    type Error = ();
    type Metadata = ();
    fn poll_read<'v, O: BufMut + ?Sized>(
        host: Pin<&mut Self::ReceiverView<'v>>,
        _: &mut Context<'_>,
        out: &mut O,
    ) -> Poll<ReadResult<Self>>
    where
        Self: 'v,
    {
        let this = host.get_pin_mut().get_mut();
        if !out.has_remaining_mut() {
            return Poll::Ready(Ok(None));
        }
        let Some((&byte, rest)) = this.data.split_first() else {
            return Poll::Ready(Err(()));
        };
        if this.budget == 0 {
            this.budget = this.refill;
            return Poll::Pending;
        }
        assert_ne!(byte, b'!', "the source panics");
        this.budget -= 1;
        out.put_u8(byte);
        this.data = rest;
        Poll::Ready(Ok(Some(ReadSegment {
            count: NonZeroUsize::MIN,
            metadata: (),
        })))
    }
}
/// A chunk is one byte, as a read is, on the same budget.
impl ReadChunk for Dribble {
    type Chunk = &'static [u8];
    fn poll_read_chunk<'v>(
        host: Pin<&mut Self::ReceiverView<'v>>,
        _: &mut Context<'_>,
        _: NonZeroUsize,
    ) -> Poll<ChunkResult<Self>>
    where
        Self: 'v,
    {
        let this = host.get_pin_mut().get_mut();
        if this.data.is_empty() {
            return Poll::Ready(Err(()));
        }
        if this.budget == 0 {
            this.budget = this.refill;
            return Poll::Pending;
        }
        this.budget -= 1;
        let (chunk, rest) = this.data.split_at(1);
        this.data = rest;
        Poll::Ready(Ok(Some(ChunkSegment {
            chunk,
            metadata: (),
        })))
    }
}
impl Skip for Dribble {
    type Count = usize;
    fn poll_skip<'v, M: Min<usize, Output = usize> + Clone>(
        host: Pin<&mut Self::ReceiverView<'v>>,
        _: &mut Context<'_>,
        maximum: M,
    ) -> Poll<Result<Option<usize>, ()>>
    where
        Self: 'v,
    {
        let this = host.get_pin_mut().get_mut();
        let count = maximum.min(this.data.len());
        this.data = &this.data[count..];
        Poll::Ready(Ok(Some(count)))
    }
}
impl AtEnd for Dribble {
    type RemainderError = !;
    fn poll_at_end<'v>(
        host: Pin<&mut Self::ReceiverView<'v>>,
        _: &mut Context<'_>,
    ) -> Poll<Result<bool, !>>
    where
        Self: 'v,
    {
        Poll::Ready(Ok(host.get_pin_mut().data.is_empty()))
    }
}

impl ExactLen for Dribble {
    type Length = usize;
    fn poll_remaining_len<'v>(
        host: Pin<&mut Self::ReceiverView<'v>>,
        _: &mut Context<'_>,
    ) -> Poll<Result<usize, !>>
    where
        Self: 'v,
    {
        Poll::Ready(Ok(host.get_pin_mut().data.len()))
    }
}

/// Accepts one byte per write while its budget lasts, then fails.
#[derive(Default)]
struct Faulty {
    written: Vec<u8>,
    budget: usize,
}
nitori_call::family_receiver!(impl [] for Faulty);
impl Write<()> for Faulty {
    type Error = ();
    type Report = ();
    fn poll_write<'v, I: Buf + ?Sized>(
        host: Pin<&mut Self::ReceiverView<'v>>,
        _: &mut Context<'_>,
        input: &mut I,
        _: &(),
    ) -> Poll<WriteResult<Self, ()>>
    where
        Self: 'v,
    {
        let this = host.get_pin_mut().get_mut();
        if !input.has_remaining() {
            return Poll::Ready(Ok(None));
        }
        if this.budget == 0 {
            return Poll::Ready(Err(()));
        }
        this.budget -= 1;
        this.written.push(input.get_u8());
        Poll::Ready(Ok(Some(WriteSegment {
            count: NonZeroUsize::MIN,
            report: (),
        })))
    }
}

/// Accepts one byte per write while its budget lasts, then waits.
#[derive(Default)]
struct Trickle {
    written: Vec<u8>,
    budget: usize,
}
nitori_call::family_receiver!(impl [] for Trickle);
impl Write<()> for Trickle {
    type Error = !;
    type Report = ();
    fn poll_write<'v, I: Buf + ?Sized>(
        host: Pin<&mut Self::ReceiverView<'v>>,
        _: &mut Context<'_>,
        input: &mut I,
        _: &(),
    ) -> Poll<WriteResult<Self, ()>>
    where
        Self: 'v,
    {
        let this = host.get_pin_mut().get_mut();
        if !input.has_remaining() {
            return Poll::Ready(Ok(None));
        }
        if this.budget == 0 {
            return Poll::Pending;
        }
        this.budget -= 1;
        this.written.push(input.get_u8());
        Poll::Ready(Ok(Some(WriteSegment {
            count: NonZeroUsize::MIN,
            report: (),
        })))
    }
}

/// A loan is one byte, as a write is, on the same budget.
impl WriteLent<()> for Trickle {
    type Buffer<'l> = &'l mut BytesMut;
    fn poll_write_lent<'v, T, A, Fill>(
        host: Pin<&mut Self::ReceiverView<'v>>,
        _: &mut Context<'_>,
        _: NonZeroUsize,
        fill: Fill,
    ) -> Poll<Result<Option<LentOutcome<(), T, A>>, !>>
    where
        Self: 'v,
        Fill: for<'l> FnOnce(&mut LentBuffer<&'l mut BytesMut>) -> Result<Filled<T, ()>, A>,
    {
        let this = host.get_pin_mut().get_mut();
        if this.budget == 0 {
            return Poll::Pending;
        }
        let mut spare = BytesMut::with_capacity(1);
        let result = {
            let mut lent = LentBuffer::new(&mut spare, NonZeroUsize::MIN).expect("room for one");
            fill(&mut lent)
        };
        let kept = NonZeroUsize::new(spare.len()).filter(|count| *count <= NonZeroUsize::MIN);
        let outcome = match (result, kept) {
            (Ok(Filled { value, options: () }), Some(count)) => {
                this.budget -= 1;
                this.written.extend_from_slice(&spare);
                LentOutcome::Kept(LentSegment {
                    count,
                    report: (),
                    value,
                })
            }
            (Ok(Filled { value, options: () }), None) => LentOutcome::NotKept(value),
            (Err(abandoned), _) => LentOutcome::GaveUp(abandoned),
        };
        Poll::Ready(Ok(Some(outcome)))
    }
}

type Probe = Payload<Dribble>;
fn probe(data: &'static [u8], budget: usize) -> Probe {
    probe_refilled(data, budget, 0)
}
fn probe_refilled(data: &'static [u8], budget: usize, refill: usize) -> Probe {
    Payload::new(Dribble {
        data,
        budget,
        refill,
    })
}

fn poll_once<F: Future>(future: Pin<&mut F>) -> Poll<F::Output> {
    future.poll(&mut Context::from_waker(Waker::noop()))
}

// ---------------------------------------------------------------------------
// Values

type ArrayError<S> = ReadArrayError<<<S as ReceiverAccess>::Family as Read>::Error>;

/// Two whole fields: what lies between them is the structure's own.
#[derive(Debug, PartialEq)]
struct Pair {
    a: Whole<[u8; 2]>,
    b: Whole<[u8; 2]>,
}
impl<'x, S: ReceiverAccess<Family: Read<Metadata = ()> + Poison>> DecodeOn<&'x mut S> for Pair
where
    for<'t> Whole<[u8; 2]>: DecodeFrom<&'t mut S, Error = ArrayError<S>>,
{
    type Error = ArrayError<S>;
    type DecodingOn = impl Future<Output = Result<Self, Self::Error>>;
    fn decode_on(io: &'x mut S) -> Self::DecodingOn {
        async move {
            let a = io.decode::<Whole<[u8; 2]>>().await?;
            let b = io.decode::<Whole<[u8; 2]>>().await?;
            Ok(Pair { a, b })
        }
    }
}

/// Starts a whole value inside, polls it once (it stops after one byte),
/// drops it, and reads one byte of its own.
#[derive(Debug, PartialEq)]
struct Interleaved([u8; 1]);
impl<'x, S: ReceiverAccess<Family: Read<Metadata = ()> + Poison>> DecodeOn<&'x mut S>
    for Interleaved
where
    for<'t> Whole<[u8; 2]>: DecodeFrom<&'t mut S, Error = ArrayError<S>>,
{
    type Error = ArrayError<S>;
    type DecodingOn = impl Future<Output = Result<Self, Self::Error>>;
    fn decode_on(io: &'x mut S) -> Self::DecodingOn {
        async move {
            // Acquire the view first, so that the one poll below reaches the
            // source instead of asking for a view.
            poll_fn(|cx| io.poll_access(cx, |_, _| Poll::Ready(()))).await;
            {
                let mut inner = pin!(Whole::<[u8; 2]>::decode_from(&mut *io));
                poll_fn(|cx| {
                    assert!(inner.as_mut().poll(cx).is_pending(), "stops after a byte");
                    Poll::Ready(())
                })
                .await;
            }
            io.decode::<[u8; 1]>().await.map(Interleaved)
        }
    }
}

/// Skips `N` bytes, then reads one: a value that moves bytes only by
/// skipping them first.
struct SkipThenRead<const N: usize>;
impl<'x, const N: usize, S> DecodeOn<&'x mut S> for SkipThenRead<N>
where
    S: ReceiverAccess<Family: Skip<Count = usize> + Read<Metadata = ()>>,
{
    type Error = ();
    type DecodingOn = impl Future<Output = Result<Self, ()>>;
    fn decode_on(io: &'x mut S) -> Self::DecodingOn {
        async move {
            io.skip(N).await.map_err(|_| ())?;
            io.decode::<[u8; 1]>().await.map_err(|_| ())?;
            Ok(Self)
        }
    }
}

/// Reads one byte, then asks whether the source ended.
#[derive(Debug, PartialEq)]
struct ByteThenEnd {
    byte: [u8; 1],
    ended: bool,
}
impl<'x, S> DecodeOn<&'x mut S> for ByteThenEnd
where
    S: ReceiverAccess<Family: Read<Metadata = ()> + AtEnd>,
{
    type Error = ();
    type DecodingOn = impl Future<Output = Result<Self, ()>>;
    fn decode_on(io: &'x mut S) -> Self::DecodingOn {
        async move {
            let byte = io.decode::<[u8; 1]>().await.map_err(|_| ())?;
            let ended = io.at_end().await.map_err(|_| ())?;
            Ok(Self { byte, ended })
        }
    }
}

/// Reads one byte, then has the state visited by a visitor that panics,
/// and waits for ever.
struct VisitorPanics;
impl<'x, S: ReceiverAccess<Family: Read<Metadata = ()> + Poison>> DecodeOn<&'x mut S>
    for VisitorPanics
{
    type Error = ArrayError<S>;
    type DecodingOn = impl Future<Output = Result<Self, Self::Error>>;
    fn decode_on(io: &'x mut S) -> Self::DecodingOn {
        async move {
            io.decode::<[u8; 1]>().await?;
            poll_fn(|cx| {
                io.poll_access(cx, |access, _| {
                    let view = access.into_pin();
                    let caught = std::panic::catch_unwind(AssertUnwindSafe(|| {
                        S::Family::visit_poison_state(view, |_| panic!("the visitor panics"))
                    }));
                    assert!(caught.is_err());
                    Poll::Ready(())
                })
            })
            .await;
            core::future::pending().await
        }
    }
}

/// Reads a chunk, then waits for ever.
struct ChunkThenWait;
impl<'x, S: ReceiverAccess<Family: ReadChunk<Metadata = ()>>> DecodeOn<&'x mut S>
    for ChunkThenWait
{
    type Error = ();
    type DecodingOn = impl Future<Output = Result<Self, ()>>;
    fn decode_on(io: &'x mut S) -> Self::DecodingOn {
        async move {
            io.read_chunk(NonZeroUsize::MIN).await.map_err(|_| ())?;
            core::future::pending().await
        }
    }
}

/// Reads one byte, then asks how many bytes are left.
#[derive(Debug, PartialEq)]
struct ByteThenLen {
    byte: [u8; 1],
    left: usize,
}
impl<'x, S> DecodeOn<&'x mut S> for ByteThenLen
where
    S: ReceiverAccess<Family: Read<Metadata = ()> + ExactLen<Length = usize>>,
{
    type Error = ();
    type DecodingOn = impl Future<Output = Result<Self, ()>>;
    fn decode_on(io: &'x mut S) -> Self::DecodingOn {
        async move {
            let byte = io.decode::<[u8; 1]>().await.map_err(|_| ())?;
            let left = io.remaining_len().await.map_err(|_| ())?;
            Ok(Self { byte, left })
        }
    }
}

/// What the fill of a loan does.
#[derive(Clone, Copy, Debug)]
enum Loan {
    /// Puts a byte and returns.
    Put,
    /// Returns without putting a byte.
    Nothing,
    /// Puts a byte and gives up.
    GiveUp,
}

/// Lends the sink once, with a fill that does what the loan says, then waits
/// for ever.
struct Lends(Loan);
impl<'x, S: ReceiverAccess<Family: WriteLent<(), Report = ()>>> EncodeOn<&'x mut S> for Lends {
    type Output = ();
    type Error = ();
    type EncodingOn = impl Future<Output = Result<(), ()>>;
    fn encode_on(self, io: &'x mut S) -> Self::EncodingOn {
        async move {
            let fill = self.0;
            poll_fn(|cx| {
                io.poll_access(cx, |access, cx| {
                    S::Family::poll_write_lent(access.into_pin(), cx, NonZeroUsize::MIN, |lent| {
                        match fill {
                            Loan::Put | Loan::GiveUp => lent.buffer().put_u8(b'x'),
                            Loan::Nothing => {}
                        }
                        match fill {
                            Loan::GiveUp => Err(()),
                            Loan::Put | Loan::Nothing => Ok(Filled {
                                value: (),
                                options: (),
                            }),
                        }
                    })
                })
            })
            .await
            .map_err(|_| ())?;
            core::future::pending().await
        }
    }
}

/// Decodes a whole value that fails after it moved bytes, whatever the
/// resource answers, then reads one byte of its own.
#[derive(Debug, PartialEq)]
struct AfterFailedInner([u8; 1]);
impl<'x, S: ReceiverAccess<Family: Read<Metadata = ()> + Poison>> DecodeOn<&'x mut S>
    for AfterFailedInner
where
    for<'t> Whole<[u8; 2]>: DecodeFrom<&'t mut S, Error = ArrayError<S>>,
{
    type Error = ArrayError<S>;
    type DecodingOn = impl Future<Output = Result<Self, Self::Error>>;
    fn decode_on(io: &'x mut S) -> Self::DecodingOn {
        async move {
            let _ = io.decode::<Whole<[u8; 2]>>().await;
            io.decode::<[u8; 1]>().await.map(Self)
        }
    }
}

// ---------------------------------------------------------------------------
// Calls: only the family's bounds beside the access.

#[call]
async fn read_whole<F: Read<Metadata = ()> + Poison>(
    io: &mut impl ReceiverAccess<Family = F>,
) -> Result<Whole<[u8; 2]>, ReadArrayError<F::Error>> {
    Whole::<[u8; 2]>::decode_from(&mut *io).await
}

#[call]
async fn read_whole_byte<F: Read<Metadata = ()> + Poison>(
    io: &mut impl ReceiverAccess<Family = F>,
) -> Result<Whole<[u8; 1]>, ReadArrayError<F::Error>> {
    Whole::<[u8; 1]>::decode_from(&mut *io).await
}

#[call]
async fn read_byte<F: Read<Metadata = ()>>(
    io: &mut impl ReceiverAccess<Family = F>,
) -> Result<[u8; 1], ReadArrayError<F::Error>> {
    io.decode::<[u8; 1]>().await
}

/// Decodes a pair, in a `Whole` if `outer`.
#[call]
async fn read_pair<F: Read<Metadata = ()> + Poison>(
    io: &mut impl ReceiverAccess<Family = F>,
    outer: bool,
) -> bool {
    match outer {
        true => Whole::<Pair>::decode_from(&mut *io).await.is_ok(),
        false => Pair::decode_from(&mut *io).await.is_ok(),
    }
}

#[call]
async fn read_interleaved<F: Read<Metadata = ()> + Poison>(
    io: &mut impl ReceiverAccess<Family = F>,
) -> Result<Whole<Interleaved>, ReadArrayError<F::Error>> {
    Whole::<Interleaved>::decode_from(&mut *io).await
}

/// Decodes a whole value that skips two bytes, or none, then reads one.
#[call]
async fn decode_skip_then_read<F: Skip<Count = usize> + Read<Metadata = ()> + Poison>(
    io: &mut impl ReceiverAccess<Family = F>,
    skipping: bool,
) -> bool {
    match skipping {
        true => Whole::<SkipThenRead<2>>::decode_from(&mut *io)
            .await
            .is_ok(),
        false => Whole::<SkipThenRead<0>>::decode_from(&mut *io)
            .await
            .is_ok(),
    }
}

#[call]
async fn read_byte_then_end<F: Read<Metadata = ()> + AtEnd + Poison>(
    io: &mut impl ReceiverAccess<Family = F>,
) -> Result<Whole<ByteThenEnd>, ()> {
    Whole::<ByteThenEnd>::decode_from(&mut *io).await
}

#[call]
async fn ask_at_end<F: AtEnd>(
    io: &mut impl ReceiverAccess<Family = F>,
) -> Result<bool, F::RemainderError> {
    io.at_end().await
}

#[call]
async fn visit_with_a_panic<F: Read<Metadata = ()> + Poison>(
    io: &mut impl ReceiverAccess<Family = F>,
) -> Result<Whole<VisitorPanics>, ReadArrayError<F::Error>> {
    Whole::<VisitorPanics>::decode_from(&mut *io).await
}

#[call]
async fn read_chunk_then_wait<F: ReadChunk<Metadata = ()> + Poison>(
    io: &mut impl ReceiverAccess<Family = F>,
) -> Result<Whole<ChunkThenWait>, ()> {
    Whole::<ChunkThenWait>::decode_from(&mut *io).await
}

#[call]
async fn read_byte_then_len<F: Read<Metadata = ()> + ExactLen<Length = usize> + Poison>(
    io: &mut impl ReceiverAccess<Family = F>,
) -> Result<Whole<ByteThenLen>, ()> {
    Whole::<ByteThenLen>::decode_from(&mut *io).await
}

#[call]
async fn ask_len<F: ExactLen>(
    io: &mut impl ReceiverAccess<Family = F>,
) -> Result<F::Length, F::RemainderError> {
    io.remaining_len().await
}

#[call]
async fn lend_then_wait<F: WriteLent<(), Report = ()> + Poison>(
    io: &mut impl ReceiverAccess<Family = F>,
    fill: Loan,
) -> Result<(), ()> {
    io.encode(Whole(Lends(fill))).await
}

#[call]
async fn read_after_failed_inner<F: Read<Metadata = ()> + Poison>(
    io: &mut impl ReceiverAccess<Family = F>,
) -> Result<Whole<AfterFailedInner>, ReadArrayError<F::Error>> {
    Whole::<AfterFailedInner>::decode_from(&mut *io).await
}

/// Encodes a whole value of two bytes.
#[call]
async fn write_whole<F: Write<(), Report = ()> + Poison>(
    io: &mut impl ReceiverAccess<Family = F>,
) -> Result<(), WriteArrayError<<F as Write<()>>::Error>> {
    io.encode(Whole(*b"ab")).await
}

#[call]
async fn write_byte<F: Write<(), Report = ()>>(
    io: &mut impl ReceiverAccess<Family = F>,
) -> Result<(), WriteArrayError<<F as Write<()>>::Error>> {
    io.encode(*b"c").await
}

// ---------------------------------------------------------------------------
// A payload as an access over a call's access whose family is not `Poison`

/// Decodes a pair, in a `Whole` if `outer`, on a payload over the call's
/// access; tells whether it decoded and what the payload answers after.
#[call]
async fn pair_on_payload<F: Read<Metadata = (), Error = ()>>(
    io: &mut impl ReceiverAccess<Family = F>,
    outer: bool,
) -> (bool, Seen) {
    let mut payload = Payload::new(&mut *io);
    let decoded = if outer {
        Whole::<Pair>::decode_from(&mut payload).await.is_ok()
    } else {
        Pair::decode_from(&mut payload).await.is_ok()
    };
    (decoded, payload.seen())
}

#[test]
fn on_an_access_a_value_that_fails_after_moving_bytes_interrupts() {
    let mut source = Dribble {
        data: b"abcd",
        budget: 9,
        refill: 0,
    };
    assert_eq!(
        poll_once(pin!(source.pair_on_payload_unpin(false)).as_mut()),
        Poll::Ready((true, Seen::InLine))
    );
    // The source ends inside `b`, after one of its bytes.
    let mut source = Dribble {
        data: b"abc",
        budget: 9,
        refill: 0,
    };
    assert_eq!(
        poll_once(pin!(source.pair_on_payload_unpin(false)).as_mut()),
        Poll::Ready((false, Seen::Interrupted))
    );
    // It ends before `b`'s first byte: between two values.
    let mut source = Dribble {
        data: b"ab",
        budget: 9,
        refill: 0,
    };
    assert_eq!(
        poll_once(pin!(source.pair_on_payload_unpin(false)).as_mut()),
        Poll::Ready((false, Seen::InLine))
    );
    // The same inside an outer `Whole`, which had moved bytes.
    let mut source = Dribble {
        data: b"ab",
        budget: 9,
        refill: 0,
    };
    assert_eq!(
        poll_once(pin!(source.pair_on_payload_unpin(true)).as_mut()),
        Poll::Ready((false, Seen::Interrupted))
    );
}

/// A `Whole` value dropped after its first byte, through a budget on the
/// payload as an access, then the payload used again, in one call.
#[call]
async fn reuse_after_drop<F: Read<Metadata = (), Error = ()>>(
    io: &mut impl ReceiverAccess<Family = F>,
) -> Option<Seen> {
    let mut payload = Payload::new(&mut *io);
    {
        let mut limited = ReadLimit::new(&mut payload, 9usize);
        let mut value = pin!(Whole::<[u8; 2]>::decode_from(&mut limited));
        assert!(poll_once(value.as_mut()).is_pending());
    }
    refusal(Poll::Ready(payload.decode::<[u8; 1]>().await))
}

#[test]
fn an_access_used_after_a_dropped_value_is_refused() {
    let mut source = Dribble {
        data: b"abcd",
        budget: 1,
        refill: 0,
    };
    assert_eq!(
        poll_once(pin!(source.reuse_after_drop_unpin()).as_mut()),
        Poll::Ready(Some(Seen::Midway))
    );
    assert_eq!(source.data, b"bcd");
}

/// A payload as the access of a whole value. Drops the value after one
/// byte, then reads on the payload; gives the read and what the payload
/// answers.
#[call]
async fn dropped_on_payload<F: Read<Metadata = (), Error = ()>>(
    io: &mut impl ReceiverAccess<Family = F>,
) -> (Option<Seen>, Seen) {
    let mut payload = Payload::new(&mut *io);
    {
        let mut value = pin!(Whole::<[u8; 2]>::decode_from(&mut payload));
        poll_fn(|cx| {
            assert!(value.as_mut().poll(cx).is_pending(), "stops after a byte");
            Poll::Ready(())
        })
        .await;
    }
    let read = payload.decode::<[u8; 1]>().await;
    (refusal(Poll::Ready(read)), payload.seen())
}

/// The same payload completing a whole value, then reading on.
#[call]
async fn completed_on_payload<F: Read<Metadata = (), Error = ()>>(
    io: &mut impl ReceiverAccess<Family = F>,
) -> (Option<Whole<[u8; 2]>>, Option<[u8; 1]>, Seen) {
    let mut payload = Payload::new(&mut *io);
    let value = Whole::<[u8; 2]>::decode_from(&mut payload).await;
    let read = payload.decode::<[u8; 1]>().await;
    (
        ok(Poll::Ready(value)),
        ok(Poll::Ready(read)),
        payload.seen(),
    )
}

/// The payload as an access gives its own state: the value marks only it,
/// and the holder's own calls go through it.
#[test]
fn a_payload_as_the_access() {
    let mut source = Dribble {
        data: b"abcd",
        budget: 1,
        refill: 9,
    };
    assert_eq!(
        poll_once(pin!(source.dropped_on_payload_unpin()).as_mut()),
        Poll::Ready((Some(Seen::Midway), Seen::Midway))
    );
    assert_eq!(source.data, b"bcd");
    let mut source = Dribble {
        data: b"abc",
        budget: 9,
        refill: 0,
    };
    assert_eq!(
        poll_once(pin!(source.completed_on_payload_unpin()).as_mut()),
        Poll::Ready((Some(Whole(*b"ab")), Some(*b"c"), Seen::InLine))
    );
}

// ---------------------------------------------------------------------------
// A payload as the receiver of a call

/// Starts a call on a payload reading a pair, with `budget` bytes, drops
/// it after one poll, and tells what the payload answers after. A payload
/// with a value midway refuses the next read.
fn dropped_after(budget: usize, outer: bool) -> Seen {
    let mut payload = probe(b"abcdef", budget);
    {
        let mut call = pin!(payload.read_pair_unpin(outer));
        assert!(poll_once(call.as_mut()).is_pending());
    }
    let seen = payload.seen();
    if seen != Seen::InLine {
        payload.io.budget = 9;
        assert_eq!(
            refusal(poll_once(pin!(payload.read_byte_unpin()).as_mut())),
            Some(seen)
        );
    }
    seen
}

#[test]
fn a_call_dropped_between_polls_leaves_its_value_midway() {
    assert_eq!(dropped_after(0, false), Seen::InLine, "nothing read");
    assert_eq!(dropped_after(1, false), Seen::Midway, "one byte of `a`");
    assert_eq!(
        dropped_after(2, false),
        Seen::InLine,
        "`a` whole, nothing of `b`"
    );
    assert_eq!(
        dropped_after(2, true),
        Seen::Midway,
        "the same in an outer value"
    );
    assert_eq!(dropped_after(3, false), Seen::Midway, "one byte of `b`");
}

#[test]
fn a_call_that_fails_in_a_poll_interrupts() {
    let mut payload = probe(b"abc", 9);
    assert_eq!(
        poll_once(pin!(payload.read_pair_unpin(false)).as_mut()),
        Poll::Ready(false)
    );
    assert_eq!(payload.seen(), Seen::Interrupted);
}

#[test]
fn a_budget_over_a_call_passes_the_visit_on() {
    // The payload is reached through the budget's family.
    let mut limited = ReadLimit::new(probe(b"abcdef", 1), 9usize);
    {
        let mut call = pin!(limited.read_pair_unpin(false));
        assert!(poll_once(call.as_mut()).is_pending());
    }
    assert_eq!(limited.get_ref().seen(), Seen::Midway);
}

/// A whole value through a read limit, polled once and dropped, then a
/// plain read through the same limit.
#[call]
async fn read_whole_limited<F: Read<Metadata = ()> + Poison>(
    io: &mut impl ReceiverAccess<Family = F>,
) -> Result<[u8; 1], ReadArrayError<F::Error>> {
    let mut limited = ReadLimit::new(&mut *io, 9usize);
    {
        let mut value = pin!(Whole::<[u8; 2]>::decode_from(&mut limited));
        poll_fn(|cx| {
            assert!(value.as_mut().poll(cx).is_pending(), "stops after a byte");
            Poll::Ready(())
        })
        .await;
    }
    limited.decode::<[u8; 1]>().await
}

#[test]
fn through_a_read_limit_on_the_access() {
    let mut payload = probe_refilled(b"abcd", 1, 9);
    assert_eq!(
        refusal(poll_once(pin!(payload.read_whole_limited_unpin()).as_mut())),
        Some(Seen::Midway)
    );
    assert_eq!(payload.seen(), Seen::Midway);
    assert_eq!(payload.io.data, b"bcd");
}

#[test]
fn an_encoding_dropped_after_moving_bytes_stays_midway() {
    for (budget, seen) in [(0, Seen::InLine), (1, Seen::Midway)] {
        let mut payload = Payload::new(Trickle {
            budget,
            ..Trickle::default()
        });
        {
            let mut call = pin!(payload.write_whole_unpin());
            assert!(poll_once(call.as_mut()).is_pending());
        }
        assert_eq!(payload.seen(), seen, "budget {budget}");
        if seen == Seen::Midway {
            payload.io.budget = 9;
            assert!(matches!(
                poll_once(pin!(payload.write_byte_unpin()).as_mut()),
                Poll::Ready(Err(WriteArrayError::Receiver {
                    source: PayloadError::Refused(PoisonError::Midway),
                    ..
                }))
            ));
            assert_eq!(payload.io.written, b"a");
        }
    }
    let mut payload = Payload::new(Trickle {
        budget: 9,
        ..Trickle::default()
    });
    assert!(matches!(
        poll_once(pin!(payload.write_whole_unpin()).as_mut()),
        Poll::Ready(Ok(()))
    ));
    assert_eq!(payload.seen(), Seen::InLine);
    assert_eq!(payload.io.written, b"ab");
}

/// Encodes a whole value of two bytes on a payload over a sink that takes
/// `budget` bytes and then fails; tells whether the call failed, what the
/// payload answers after and what was written.
fn encoded_with(budget: usize) -> (bool, Seen, Vec<u8>) {
    let mut payload = Payload::new(Faulty {
        budget,
        ..Faulty::default()
    });
    let Poll::Ready(result) = poll_once(pin!(payload.write_whole_unpin()).as_mut()) else {
        panic!("the sink never waits");
    };
    (result.is_err(), payload.seen(), payload.io.written)
}

#[test]
fn an_encoding_that_fails_after_moving_bytes_interrupts() {
    assert_eq!(
        encoded_with(0),
        (true, Seen::InLine, b"".to_vec()),
        "no byte moved"
    );
    assert_eq!(
        encoded_with(1),
        (true, Seen::Interrupted, b"a".to_vec()),
        "one byte moved"
    );
    assert_eq!(
        encoded_with(2),
        (false, Seen::InLine, b"ab".to_vec()),
        "all moved"
    );
}

#[test]
fn a_call_on_a_generic_payload_is_send() {
    fn check<R: Receiver<Family: Read<Metadata = (), Error: Send>> + Unpin + Send>(
        payload: &mut Payload<R>,
    ) {
        fn is_send<T: Send>(_: &T) {}
        is_send(&payload.read_pair_unpin(true));
    }
    check(&mut probe(b"", 0));
}

/// Decodes a whole value in a call generic over the access.
#[call]
async fn whole_in_a_generic_call<F: Read<Metadata = (), Error = ()> + Poison>(
    io: &mut impl ReceiverAccess<Family = F>,
) -> Result<Whole<[u8; 2]>, ReadArrayError<()>> {
    Whole::<[u8; 2]>::decode_from(&mut *io).await
}

/// Checked for every access, without running.
#[allow(dead_code)]
fn a_whole_value_in_a_generic_call_is_send<A>(io: &mut A)
where
    A: ReceiverAccess<Family: Read<Metadata = (), Error = ()> + Poison> + Send,
{
    fn is_send<T: Send>(_: &T) {}
    is_send(&io.whole_in_a_generic_call());
    is_send(&Whole::<Pair>::decode_from(&mut *io));
}

// The tracked access is named in bounds of generic values.
#[allow(dead_code)]
fn tracked_access_is_nameable<S: ReceiverAccess>(_: &mut TrackedAccess<'_, S>) {}

/// Decodes the skipping value on a payload over `data`; it ends at the end
/// of the data. Tells whether it decoded and what the payload answers.
fn skip_decoded(data: &'static [u8], skipping: bool) -> (bool, Seen) {
    let mut payload = probe(data, 9);
    let decoded = poll_once(pin!(payload.decode_skip_then_read_unpin(skipping)).as_mut());
    let Poll::Ready(decoded) = decoded else {
        panic!("the value neither waits nor ends")
    };
    (decoded, payload.seen())
}

#[test]
fn a_zero_skip_does_not_count_as_moving_bytes() {
    // Skipped zero bytes, then the source ends: nothing moved.
    assert_eq!(skip_decoded(b"", false), (false, Seen::InLine));
    // Skipped two bytes, then the source ends: they moved.
    assert_eq!(skip_decoded(b"ab", true), (false, Seen::Interrupted));
    // A zero skip then a byte: the value decodes and completes.
    assert_eq!(skip_decoded(b"a", false), (true, Seen::InLine));
    assert_eq!(skip_decoded(b"abc", true), (true, Seen::InLine));
}

/// Starts the skipping value on a payload whose reads wait, drops the
/// call after one poll, and tells what the payload answers.
fn skip_dropped(skipping: bool) -> Seen {
    let mut payload = probe(b"abc", 0);
    {
        let mut call = pin!(payload.decode_skip_then_read_unpin(skipping));
        assert!(poll_once(call.as_mut()).is_pending());
    }
    payload.seen()
}

#[test]
fn a_value_dropped_after_a_zero_skip_leaves_the_resource_as_it_was() {
    assert_eq!(skip_dropped(false), Seen::InLine, "skipped zero bytes");
    assert_eq!(skip_dropped(true), Seen::Midway, "skipped two bytes");
}

/// A query of the value's own goes through `track`: the resource serves
/// the holder, and refuses the same query from outside the value.
#[test]
fn the_holder_asks_whether_the_source_ended() {
    let mut payload = probe(b"a", 9);
    assert!(matches!(
        poll_once(pin!(payload.read_byte_then_end_unpin()).as_mut()),
        Poll::Ready(Ok(Whole(ByteThenEnd {
            byte: [b'a'],
            ended: true
        })))
    ));
    assert_eq!(payload.seen(), Seen::InLine);
    // Another value midway: the same query from outside it is refused.
    let mut payload = probe(b"ab", 1);
    {
        let mut call = pin!(payload.read_whole_unpin());
        assert!(poll_once(call.as_mut()).is_pending());
    }
    assert!(matches!(
        poll_once(pin!(payload.ask_at_end_unpin()).as_mut()),
        Poll::Ready(Err(PayloadError::Refused(PoisonError::Midway)))
    ));
}

/// A visitor that panics inside a `Tracked` layer does not leave that
/// layer's identity in the scope for the next value to take.
#[test]
fn the_scope_is_restored_after_a_visitor_panics() {
    let mut payload = probe(b"abcd", 9);
    {
        let mut call = pin!(payload.visit_with_a_panic_unpin());
        assert!(poll_once(call.as_mut()).is_pending());
    }
    assert_eq!(payload.seen(), Seen::Midway);
    assert_eq!(
        refusal(poll_once(pin!(payload.read_whole_byte_unpin()).as_mut())),
        Some(Seen::Midway),
        "a new whole value has an identity of its own"
    );
    assert_eq!(payload.io.data, b"bcd");
}

/// A capability that panics inside a value's call does not leave the call
/// entered as the value's.
#[test]
fn a_call_that_unwinds_exits() {
    let mut payload = probe(b"a!cd", 9);
    {
        let mut call = pin!(payload.read_whole_unpin());
        let unwound = std::panic::catch_unwind(AssertUnwindSafe(|| poll_once(call.as_mut())));
        assert!(unwound.is_err());
    }
    assert_eq!(payload.seen(), Seen::Midway);
    payload.io.data = b"cd";
    assert_eq!(
        refusal(poll_once(pin!(payload.read_byte_unpin()).as_mut())),
        Some(Seen::Midway),
        "a plain call is not the value's"
    );
}

// ---------------------------------------------------------------------------
// The other capabilities: loans, chunks, lengths

/// A loan the sink kept counts as moved bytes; one it did not keep, or one
/// whose fill gave up, does not. The call is dropped after the loan.
#[test]
fn a_loan_moves_bytes_only_when_the_sink_keeps_them() {
    for (loan, seen, written) in [
        (Loan::Put, Seen::Midway, &b"x"[..]),
        (Loan::Nothing, Seen::InLine, b""),
        (Loan::GiveUp, Seen::InLine, b""),
    ] {
        let mut payload = Payload::new(Trickle {
            budget: 9,
            ..Trickle::default()
        });
        {
            let mut call = pin!(payload.lend_then_wait_unpin(loan));
            assert!(poll_once(call.as_mut()).is_pending());
        }
        assert_eq!(payload.seen(), seen, "{loan:?}");
        assert_eq!(payload.io.written, written, "{loan:?}");
    }
}

/// A chunk that was given counts as moved bytes.
#[test]
fn a_chunk_moves_bytes() {
    let mut payload = probe(b"abcd", 9);
    {
        let mut call = pin!(payload.read_chunk_then_wait_unpin());
        assert!(poll_once(call.as_mut()).is_pending());
    }
    assert_eq!(payload.seen(), Seen::Midway);
    assert_eq!(payload.io.data, b"bcd");
    // A chunk that waits moved none.
    let mut payload = probe(b"abcd", 0);
    {
        let mut call = pin!(payload.read_chunk_then_wait_unpin());
        assert!(poll_once(call.as_mut()).is_pending());
    }
    assert_eq!(payload.seen(), Seen::InLine);
}

/// The holder asks how many bytes are left while its value is midway; the
/// same query from outside the value is refused.
#[test]
fn the_holder_asks_how_many_bytes_are_left() {
    let mut payload = probe(b"abc", 9);
    assert_eq!(
        ok(poll_once(pin!(payload.read_byte_then_len_unpin()).as_mut())),
        Some(Whole(ByteThenLen {
            byte: *b"a",
            left: 2
        }))
    );
    assert_eq!(payload.seen(), Seen::InLine);
    // Outside any value, the resource in line answers.
    assert_eq!(
        ok(poll_once(pin!(payload.ask_len_unpin()).as_mut())),
        Some(2)
    );
    // Another value midway: the same query from outside it is refused.
    let mut payload = probe(b"ab", 1);
    {
        let mut call = pin!(payload.read_whole_unpin());
        assert!(poll_once(call.as_mut()).is_pending());
    }
    assert_eq!(payload.seen(), Seen::Midway);
    assert!(matches!(
        poll_once(pin!(payload.ask_len_unpin()).as_mut()),
        Poll::Ready(Err(PayloadError::Refused(PoisonError::Midway)))
    ));
}

/// A whole value inside fails after it moved bytes: the resource is
/// interrupted, and the call of the value around it is refused, saying so.
#[test]
fn after_an_inner_value_failed_the_outer_value_is_refused() {
    let mut payload = probe(b"a", 9);
    assert_eq!(
        refusal(poll_once(
            pin!(payload.read_after_failed_inner_unpin()).as_mut()
        )),
        Some(Seen::Interrupted)
    );
    assert_eq!(payload.seen(), Seen::Interrupted);
}

// ---------------------------------------------------------------------------
// Behind a lock

/// A lock the tests hold from outside a call.
trait Hold {
    type Guard<'a>: DerefMut<Target = Probe>
    where
        Self: 'a;
    fn new_lock(value: Probe) -> Self;
    /// Take it now; it must be free.
    fn hold(&self) -> Self::Guard<'_>;
}
impl Hold for std::sync::Mutex<Probe> {
    type Guard<'a> = std::sync::MutexGuard<'a, Probe>;
    fn new_lock(value: Probe) -> Self {
        Self::new(value)
    }
    fn hold(&self) -> Self::Guard<'_> {
        self.try_lock().expect("the lock is free")
    }
}
impl Hold for futures_util::lock::Mutex<Probe> {
    type Guard<'a> = futures_util::lock::MutexGuard<'a, Probe>;
    fn new_lock(value: Probe) -> Self {
        Self::new(value)
    }
    fn hold(&self) -> Self::Guard<'_> {
        self.try_lock().expect("the lock is free")
    }
}

/// The same on each kind of lock.
macro_rules! lock_tests {
    ($module:ident, $lock:ty) => {
        mod $module {
            use super::*;
            type L = $lock;

            /// Dropped while another holder has the lock: the mark, made
            /// when the byte moved, stays, and both a new whole value and a
            /// plain read are refused.
            #[test]
            fn dropped_while_the_lock_is_held_elsewhere() {
                let lock = L::new_lock(probe(b"abcd", 1));
                let mut a = Box::pin((&lock).read_whole_unpin());
                assert!(poll_once(a.as_mut()).is_pending());
                assert_eq!(lock.hold().seen(), Seen::Midway);
                let holder = lock.hold();
                drop(a);
                drop(holder);
                let mut payload = lock.hold();
                assert_eq!(payload.seen(), Seen::Midway, "the mark stays");
                payload.io.budget = 9;
                drop(payload);
                assert_eq!(
                    refusal(poll_once(pin!((&lock).read_whole_byte_unpin()).as_mut())),
                    Some(Seen::Midway)
                );
                assert_eq!(
                    refusal(poll_once(pin!((&lock).read_byte_unpin()).as_mut())),
                    Some(Seen::Midway)
                );
                assert_eq!(lock.hold().io.data, b"bcd", "nothing more was read");
            }

            /// The holder goes on after others were refused, and completes.
            #[test]
            fn the_holder_goes_on() {
                let lock = L::new_lock(probe(b"abcd", 1));
                let mut a = pin!((&lock).read_whole_unpin());
                assert!(poll_once(a.as_mut()).is_pending());
                lock.hold().io.budget = 9;
                assert_eq!(
                    refusal(poll_once(pin!((&lock).read_byte_unpin()).as_mut())),
                    Some(Seen::Midway),
                    "another call cuts in"
                );
                assert_eq!(
                    refusal(poll_once(pin!((&lock).read_whole_byte_unpin()).as_mut())),
                    Some(Seen::Midway),
                    "another whole value cuts in"
                );
                assert_eq!(ok(poll_once(a.as_mut())), Some(Whole(*b"ab")));
                assert_eq!(lock.hold().seen(), Seen::InLine, "cleared");
                assert_eq!(
                    ok(poll_once(pin!((&lock).read_byte_unpin()).as_mut())),
                    Some(*b"c")
                );
            }

            /// Between two whole fields, in an outer whole value or not.
            #[test]
            fn dropped_between_two_whole_fields() {
                for (outer, seen) in [(true, Seen::Midway), (false, Seen::InLine)] {
                    let lock = L::new_lock(probe(b"abcdef", 2));
                    {
                        let mut call = pin!((&lock).read_pair_unpin(outer));
                        assert!(poll_once(call.as_mut()).is_pending());
                    }
                    let mut payload = lock.hold();
                    assert_eq!(payload.io.data, b"cdef", "`a` whole, nothing of `b`");
                    assert_eq!(payload.seen(), seen, "outer {outer}");
                    payload.io.budget = 9;
                    drop(payload);
                    let read = poll_once(pin!((&lock).read_byte_unpin()).as_mut());
                    match outer {
                        true => assert_eq!(refusal(read), Some(Seen::Midway)),
                        false => assert_eq!(ok(read), Some(*b"c")),
                    }
                }
                // Completed in full, the outer value clears its mark.
                let lock = L::new_lock(probe(b"abcdef", 9));
                assert_eq!(
                    poll_once(pin!((&lock).read_pair_unpin(true)).as_mut()),
                    Poll::Ready(true)
                );
                assert_eq!(lock.hold().seen(), Seen::InLine);
            }

            #[test]
            fn dropped_before_moving_a_byte() {
                let lock = L::new_lock(probe(b"abcd", 0));
                {
                    let mut call = pin!((&lock).read_whole_unpin());
                    assert!(poll_once(call.as_mut()).is_pending());
                }
                assert_eq!(lock.hold().seen(), Seen::InLine);
                lock.hold().io.budget = 9;
                assert_eq!(
                    ok(poll_once(pin!((&lock).read_byte_unpin()).as_mut())),
                    Some(*b"a")
                );
            }

            /// The source ends inside the value, in a poll.
            #[test]
            fn failing_in_a_poll_after_moving_bytes() {
                let lock = L::new_lock(probe(b"a", 9));
                assert!(matches!(
                    poll_once(pin!((&lock).read_whole_unpin()).as_mut()),
                    Poll::Ready(Err(ReadArrayError::Receiver {
                        source: PayloadError::Inner(()),
                        completed: 1
                    }))
                ));
                assert_eq!(lock.hold().seen(), Seen::Interrupted);
                assert_eq!(
                    refusal(poll_once(pin!((&lock).read_byte_unpin()).as_mut())),
                    Some(Seen::Interrupted)
                );
                // Ending before its first byte leaves it as it was.
                let lock = L::new_lock(probe(b"", 9));
                assert!(matches!(
                    poll_once(pin!((&lock).read_whole_unpin()).as_mut()),
                    Poll::Ready(Err(ReadArrayError::Receiver {
                        source: PayloadError::Inner(()),
                        completed: 0
                    }))
                ));
                assert_eq!(lock.hold().seen(), Seen::InLine);
            }

            /// A whole value inside is dropped midway, the outer one goes
            /// on and completes; it finds the inner layer unsettled.
            #[test]
            fn an_inner_value_dropped_and_the_outer_completes() {
                let lock = L::new_lock(probe_refilled(b"abcd", 1, 9));
                assert_eq!(
                    ok(poll_once(pin!((&lock).read_interleaved_unpin()).as_mut())),
                    Some(Whole(Interleaved(*b"b")))
                );
                let payload = lock.hold();
                assert_eq!(payload.io.data, b"cd");
                assert_eq!(payload.seen(), Seen::Interrupted);
                drop(payload);
                assert_eq!(
                    refusal(poll_once(pin!((&lock).read_byte_unpin()).as_mut())),
                    Some(Seen::Interrupted)
                );
            }

            /// Dropped after one poll: what a skip moved.
            #[test]
            fn dropped_after_a_zero_skip() {
                for (skipping, seen) in [(false, Seen::InLine), (true, Seen::Midway)] {
                    let lock = L::new_lock(probe(b"abc", 0));
                    {
                        let mut call = pin!((&lock).decode_skip_then_read_unpin(skipping));
                        assert!(poll_once(call.as_mut()).is_pending());
                    }
                    assert_eq!(lock.hold().seen(), seen, "skipping {skipping}");
                }
            }
        }
    };
}

lock_tests!(std_mutex, std::sync::Mutex<Probe>);
lock_tests!(futures_mutex, futures_util::lock::Mutex<Probe>);

// ---------------------------------------------------------------------------
// A resource that does not call `check`

/// Like [`Payload`], but its capabilities do not call `check`: it keeps the
/// state and refuses no one.
struct Lax<R> {
    io: R,
    state: PoisonState,
}
struct LaxFamily<F>(PhantomData<fn(F) -> F>);
pin_project_lite::pin_project! {
    struct LaxView<'v, F> where F: ReceiverFamily, F: 'v {
        #[pin]
        inner: F::ReceiverView<'v>,
        state: &'v mut PoisonState,
    }
}
impl<F: ReceiverFamily> ReceiverFamily for LaxFamily<F> {
    type ReceiverView<'v>
        = LaxView<'v, F>
    where
        Self: 'v;
}
impl<R: Receiver + Unpin> Receiver for Lax<R> {
    type Family = LaxFamily<R::Family>;
    fn view<'v>(self: Pin<&'v mut Self>) -> LaxView<'v, R::Family>
    where
        Self::Family: 'v,
    {
        let this = self.get_mut();
        LaxView {
            inner: Pin::new(&mut this.io).view(),
            state: &mut this.state,
        }
    }
}
impl<F: ReceiverFamily> Poison for LaxFamily<F> {
    fn visit_poison_state<'v, R>(
        view: Pin<&mut LaxView<'v, F>>,
        visit: impl FnOnce(&mut PoisonState) -> R,
    ) -> R
    where
        Self: 'v,
    {
        visit(view.project().state)
    }
}
impl<F: Read> Read for LaxFamily<F> {
    type Error = F::Error;
    type Metadata = F::Metadata;
    fn poll_read<'v, O: BufMut + ?Sized>(
        host: Pin<&mut LaxView<'v, F>>,
        cx: &mut Context<'_>,
        out: &mut O,
    ) -> Poll<ReadResult<Self>>
    where
        Self: 'v,
    {
        F::poll_read(host.project().inner, cx, out)
    }
}

/// Another value moves bytes while one is midway, on a resource that does
/// not refuse it: no assertion fails, the resource is interrupted, and the
/// value that was midway completes on an interrupted resource.
#[test]
fn a_resource_that_does_not_check_is_interrupted_without_panicking() {
    let lock = std::sync::Mutex::new(Lax {
        io: Dribble {
            data: b"abcdef",
            budget: 1,
            refill: 0,
        },
        state: PoisonState::new(),
    });
    let state = || seen(lock.lock().unwrap().state.check());
    let mut first = pin!((&lock).read_whole_unpin());
    assert!(poll_once(first.as_mut()).is_pending());
    assert_eq!(state(), Seen::Midway);
    lock.lock().unwrap().io.budget = 9;
    assert!(
        ok(poll_once(pin!((&lock).read_whole_byte_unpin()).as_mut())).is_some(),
        "the resource does not refuse the other value"
    );
    assert_eq!(state(), Seen::Interrupted);
    assert!(ok(poll_once(first.as_mut())).is_some());
    assert_eq!(state(), Seen::Interrupted);
}
