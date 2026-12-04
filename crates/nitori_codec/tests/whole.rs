//! `Whole` values: a value that stops midway after it moved bytes poisons
//! the resource, through the access it borrowed, in a call or between
//! polls; one that moved nothing leaves it as it was.
#![feature(impl_trait_in_assoc_type)]
use bytes::BufMut;
use core::{
    future::Future,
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
    DecodeFrom, DecodeOn, Poison, PoisonAccess, Whole, prelude::*, whole::TrackedAccess,
};
use nitori_io::{
    Read, ReadResult, ReadSegment, Write, WriteResult, WriteSegment,
    adapters::ReadLimit,
    calls::{ReadArrayError, WriteArrayError},
};

/// Whether a payload was poisoned.
#[derive(Debug, Default, PartialEq)]
struct PayloadState {
    poisoned: bool,
}

/// Like the payload of a frame: IO and a state of its own. An access when
/// `R` is one, a receiver when `R` is one.
struct Payload<R> {
    io: R,
    state: PayloadState,
}

struct PayloadFamily<F>(PhantomData<fn(F) -> F>);
pin_project_lite::pin_project! {
    struct PayloadView<'v, F> where F: ReceiverFamily, F: 'v {
        #[pin]
        inner: F::ReceiverView<'v>,
        state: &'v mut PayloadState,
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
    type State = PayloadState;
    type Family = PayloadFamily<F>;
    fn project<'v>(view: F::ReceiverView<'v>, state: &'v mut PayloadState) -> PayloadView<'v, F>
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
/// As an access, the payload takes the verdict into its state.
impl<A: ReceiverAccess> PoisonAccess for Payload<A> {
    fn poison(&mut self) {
        self.state.poisoned = true;
    }
}
/// Through a view, as for a call on the payload.
impl<F: ReceiverFamily> Poison for PayloadFamily<F> {
    fn poison<'v>(view: Pin<&mut PayloadView<'v, F>>)
    where
        Self: 'v,
    {
        view.project().state.poisoned = true;
    }
}

#[derive(Debug, PartialEq)]
enum PayloadError<E> {
    Poisoned,
    Inner(E),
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
        if this.state.poisoned {
            return Poll::Ready(Err(PayloadError::Poisoned));
        }
        F::poll_read(this.inner, cx, out).map_err(PayloadError::Inner)
    }
}
impl<F: Write<()>> Write<()> for PayloadFamily<F> {
    type Error = PayloadError<F::Error>;
    type Report = F::Report;
    fn poll_write<'v, I: bytes::Buf + ?Sized>(
        host: Pin<&mut PayloadView<'v, F>>,
        cx: &mut Context<'_>,
        input: &mut I,
        options: &(),
    ) -> Poll<WriteResult<Self, ()>>
    where
        Self: 'v,
    {
        let this = host.project();
        if this.state.poisoned {
            return Poll::Ready(Err(PayloadError::Poisoned));
        }
        F::poll_write(this.inner, cx, input, options).map_err(PayloadError::Inner)
    }
}

/// Gives one byte per read while its budget lasts, then waits; fails at
/// the end of its data.
struct Dribble {
    data: &'static [u8],
    budget: usize,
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
            return Poll::Pending;
        }
        this.budget -= 1;
        out.put_u8(byte);
        this.data = rest;
        Poll::Ready(Ok(Some(ReadSegment {
            count: NonZeroUsize::MIN,
            metadata: (),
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
    fn poll_write<'v, I: bytes::Buf + ?Sized>(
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

/// Two whole fields: what lies between them is the structure's own.
#[derive(Debug, PartialEq)]
struct Pair {
    a: Whole<[u8; 2]>,
    b: Whole<[u8; 2]>,
}
type PairError<S> = ReadArrayError<<<S as ReceiverAccess>::Family as Read>::Error>;
impl<S: ReceiverAccess<Family: Read<Metadata = ()>> + PoisonAccess> DecodeOn<S> for Pair
where
    for<'t> Whole<[u8; 2]>: DecodeFrom<&'t mut S, Error = PairError<S>>,
{
    type Error = PairError<S>;
    async fn decode_on(io: &mut S) -> Result<Self, Self::Error> {
        let a = io.decode::<Whole<[u8; 2]>>().await?;
        let b = io.decode::<Whole<[u8; 2]>>().await?;
        Ok(Pair { a, b })
    }
}

fn poll_once<F: Future>(future: Pin<&mut F>) -> Poll<F::Output> {
    future.poll(&mut Context::from_waker(Waker::noop()))
}

/// Decodes a pair, in a `Whole` if `outer`, on a payload over the call's
/// access; tells whether it decoded and whether the payload was poisoned.
#[call]
async fn pair_on_payload<F: Read<Metadata = (), Error = ()>>(
    io: &mut impl ReceiverAccess<Family = F>,
    outer: bool,
) -> (bool, bool) {
    let mut payload = Payload {
        io: &mut *io,
        state: PayloadState::default(),
    };
    let decoded = if outer {
        Whole::<Pair>::decode_from(&mut payload).await.is_ok()
    } else {
        Pair::decode_from(&mut payload).await.is_ok()
    };
    (decoded, payload.state.poisoned)
}

#[test]
fn on_an_access_a_value_that_fails_after_moving_bytes_poisons() {
    let mut source = Dribble {
        data: b"abcd",
        budget: 9,
    };
    assert_eq!(
        poll_once(pin!(source.pair_on_payload_unpin(false)).as_mut()),
        Poll::Ready((true, false))
    );
    // The source ends inside `b`, after one of its bytes.
    let mut source = Dribble {
        data: b"abc",
        budget: 9,
    };
    assert_eq!(
        poll_once(pin!(source.pair_on_payload_unpin(false)).as_mut()),
        Poll::Ready((false, true))
    );
    // It ends before `b`'s first byte: between two values.
    let mut source = Dribble {
        data: b"ab",
        budget: 9,
    };
    assert_eq!(
        poll_once(pin!(source.pair_on_payload_unpin(false)).as_mut()),
        Poll::Ready((false, false))
    );
    // The same inside an outer `Whole`, which had moved bytes.
    let mut source = Dribble {
        data: b"ab",
        budget: 9,
    };
    assert_eq!(
        poll_once(pin!(source.pair_on_payload_unpin(true)).as_mut()),
        Poll::Ready((false, true))
    );
}

/// Decodes a pair, in a `Whole` if `outer`, on a poisonable access.
#[call]
async fn read_pair<F: Read<Metadata = ()>>(
    io: &mut (impl ReceiverAccess<Family = F> + PoisonAccess),
    outer: bool,
) -> bool {
    match outer {
        true => Whole::<Pair>::decode_from(&mut *io).await.is_ok(),
        false => Pair::decode_from(&mut *io).await.is_ok(),
    }
}

#[call]
async fn read_byte<F: Read<Metadata = ()>>(
    io: &mut impl ReceiverAccess<Family = F>,
) -> Result<[u8; 1], ReadArrayError<F::Error>> {
    io.decode::<[u8; 1]>().await
}

/// Starts a call on a payload reading a pair, with `budget` bytes, drops
/// it after one poll, and tells whether the payload was poisoned. A
/// poisoned payload fails the next read.
fn dropped_after(budget: usize, outer: bool) -> bool {
    let mut payload = Payload {
        io: Dribble {
            data: b"abcdef",
            budget,
        },
        state: PayloadState::default(),
    };
    {
        let mut call = pin!(payload.read_pair_unpin(outer));
        assert!(poll_once(call.as_mut()).is_pending());
    }
    let poisoned = payload.state.poisoned;
    if poisoned {
        payload.io.budget = 9;
        assert!(matches!(
            poll_once(pin!(payload.read_byte_unpin()).as_mut()),
            Poll::Ready(Err(ReadArrayError::Receiver {
                source: PayloadError::Poisoned,
                completed: 0
            }))
        ));
    }
    poisoned
}

#[test]
fn a_call_dropped_between_polls_poisons_through_a_view() {
    assert!(!dropped_after(0, false), "nothing read");
    assert!(dropped_after(1, false), "one byte of `a`");
    assert!(!dropped_after(2, false), "`a` whole, nothing of `b`");
    assert!(dropped_after(2, true), "the same in an outer value");
    assert!(dropped_after(3, false), "one byte of `b`");
}

#[test]
fn a_call_that_fails_in_a_poll_poisons_through_its_view() {
    let mut payload = Payload {
        io: Dribble {
            data: b"abc",
            budget: 9,
        },
        state: PayloadState::default(),
    };
    assert_eq!(
        poll_once(pin!(payload.read_pair_unpin(false)).as_mut()),
        Poll::Ready(false)
    );
    assert!(payload.state.poisoned);
}

#[test]
fn a_budget_over_a_call_passes_the_verdict_on() {
    // The payload is reached through the budget's family.
    let mut limited = ReadLimit::new(
        Payload {
            io: Dribble {
                data: b"abcdef",
                budget: 1,
            },
            state: PayloadState::default(),
        },
        9usize,
    );
    {
        let mut call = pin!(limited.read_pair_unpin(false));
        assert!(poll_once(call.as_mut()).is_pending());
    }
    assert!(limited.get_ref().state.poisoned);
}

/// A `Whole` value dropped after its first byte, then the same access used
/// again, in one call.
#[call]
async fn reuse_after_drop<F: Read<Metadata = (), Error = ()>>(
    io: &mut impl ReceiverAccess<Family = F>,
) -> bool {
    let mut payload = Payload {
        io: &mut *io,
        state: PayloadState::default(),
    };
    {
        // Through a budget on the payload as an access.
        let mut limited = ReadLimit::new(&mut payload, 9usize);
        let mut value = pin!(Whole::<[u8; 2]>::decode_from(&mut limited));
        assert!(poll_once(value.as_mut()).is_pending());
    }
    matches!(
        payload.decode::<[u8; 1]>().await,
        Err(ReadArrayError::Receiver {
            source: PayloadError::Poisoned,
            ..
        })
    )
}

#[test]
fn an_access_used_after_a_dropped_value_fails() {
    let mut source = Dribble {
        data: b"abcd",
        budget: 1,
    };
    assert_eq!(
        poll_once(pin!(source.reuse_after_drop_unpin()).as_mut()),
        Poll::Ready(true)
    );
}

/// Encodes a whole value of two bytes on a poisonable access.
#[call]
async fn write_whole<F: Write<(), Report = ()>>(
    io: &mut (impl ReceiverAccess<Family = F> + PoisonAccess),
) -> Result<(), WriteArrayError<<F as Write<()>>::Error>> {
    io.encode(Whole(*b"ab")).await
}

#[test]
fn an_encoding_dropped_after_moving_bytes_poisons() {
    for (budget, poisoned) in [(0, false), (1, true)] {
        let mut payload = Payload {
            io: Trickle {
                budget,
                ..Trickle::default()
            },
            state: PayloadState::default(),
        };
        {
            let mut call = pin!(payload.write_whole_unpin());
            assert!(poll_once(call.as_mut()).is_pending());
        }
        assert_eq!(payload.state.poisoned, poisoned, "budget {budget}");
    }
    let mut payload = Payload {
        io: Trickle {
            budget: 9,
            ..Trickle::default()
        },
        state: PayloadState::default(),
    };
    assert!(matches!(
        poll_once(pin!(payload.write_whole_unpin()).as_mut()),
        Poll::Ready(Ok(()))
    ));
    assert_eq!(
        (payload.io.written.as_slice(), payload.state.poisoned),
        (&b"ab"[..], false)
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
    let mut payload = Payload {
        io: Dribble {
            data: b"",
            budget: 0,
        },
        state: PayloadState::default(),
    };
    check(&mut payload);
}

/// Decodes a whole value in a call generic over the access.
#[call]
async fn whole_in_a_generic_call<F: Read<Metadata = (), Error = ()>>(
    io: &mut (impl ReceiverAccess<Family = F> + PoisonAccess),
) -> Result<Whole<[u8; 2]>, ReadArrayError<()>> {
    Whole::<[u8; 2]>::decode_from(&mut *io).await
}

/// Checked for every access, without running.
#[allow(dead_code)]
fn a_whole_value_in_a_generic_call_is_send<A>(io: &mut A)
where
    A: ReceiverAccess<Family: Read<Metadata = (), Error = ()>> + PoisonAccess + Send,
{
    fn is_send<T: Send>(_: &T) {}
    is_send(&io.whole_in_a_generic_call());
    is_send(&Whole::<Pair>::decode_from(&mut *io));
}

// The tracked access is named in bounds of generic values.
#[allow(dead_code)]
fn tracked_access_is_nameable<S: ReceiverAccess + PoisonAccess>(_: &mut TrackedAccess<'_, S>) {}
