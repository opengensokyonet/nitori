//! A bounded value on both a receiver and a borrowed access.
#![feature(impl_trait_in_assoc_type)]
use bytes::{BufMut, Bytes};
use core::{
    future::Future,
    num::NonZeroUsize,
    pin::{Pin, pin},
    task::{Context, Poll, Waker},
};
use nitori_call::{AccessOperation, DirectAccess, ReceiverAccess};
use nitori_codec::{PoisonError, Poisonable, PoisonableError, Whole, payload::*, prelude::*};
use nitori_io::{
    AtEndHostExt as _, ExactLenHostExt as _, Infinite, Min, ReadResult, adapters::WriteLimit,
    calls::WriteArrayError, prelude::*,
};

fn run_ready<T>(future: impl Future<Output = T>) -> T {
    match pin!(future).poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(value) => value,
        Poll::Pending => panic!("memory operation waited"),
    }
}

#[test]
fn decode_stops_at_the_declared_boundary() {
    let mut payload = BoundedPayload::new(Bytes::from_static(b"abcd!"), 4u16);
    assert_eq!(run_ready(payload.decode::<[u8; 1], _>()).unwrap(), *b"a");
    let mut payload = payload.into_source().unwrap_err();
    let error = run_ready(payload.decode_to_end::<[u8; 1], _>()).unwrap_err();
    assert!(matches!(error, DecodeToEndError::Unread { left } if left.get() == 2));
    assert_eq!(run_ready(payload.remaining_len_unpin()), Ok(2));
    assert_eq!(
        run_ready(payload.decode_to_end::<[u8; 2], _>()).unwrap(),
        *b"cd"
    );
    assert_eq!(run_ready(payload.at_end_unpin()), Ok(true));
    assert!(
        payload
            .sync_read_chunk_unpin(NonZeroUsize::MAX)
            .unwrap()
            .is_none()
    );
    assert_eq!(payload.into_source().unwrap(), b"!"[..]);
}

// The bound used by a whole-value DecodeOn implementation, with the
// caller's lifetime on the access and a local borrow of the limit.
async fn whole<S: ReceiverAccess, V, E>(io: S, length: usize) -> Result<V, DecodeToEndError<E>>
where
    Whole<V>: for<'a> DecodeFrom<BoundedPayload<S, usize, &'a mut PayloadLimit>, Error = E>,
{
    DecodeToEnd::<V>::new(&mut PayloadLimit::new(length))
        .run_on(io)
        .await
}

#[test]
fn a_borrowed_access_keeps_the_suffix() {
    let mut source = DirectAccess(&b"abc!"[..]);
    assert_eq!(
        run_ready(whole::<_, [u8; 3], _>(&mut source, 3)).unwrap(),
        *b"abc"
    );
    assert_eq!(source.0, b"!");
}

#[test]
fn truncation_is_sticky_and_distinct_from_an_empty_request() {
    let mut payload = BoundedPayload::new(Bytes::from_static(b"a"), u64::MAX);
    assert!(
        payload
            .sync_read_unpin(&mut &mut [0u8; 0][..])
            .unwrap()
            .is_none()
    );
    assert!(!payload.truncated());
    let error = run_ready(payload.decode::<[u8; 2], _>()).unwrap_err();
    assert_eq!(error.completed(), 1);
    assert!(
        matches!(error.host_error(), Some(PayloadError::Truncated { missing }) if missing.get() == u64::MAX - 1)
    );
    assert!(matches!(
        payload.sync_skip_unpin(Infinite),
        Err(PayloadError::Failed)
    ));
    assert!(payload.truncated());
    let payload = payload.into_source().unwrap_err();
    assert!(matches!(
        run_ready(payload.finish()),
        Err(PayloadError::Failed)
    ));

    let mut empty = BoundedPayload::new(Bytes::new(), 2usize);
    assert!(
        matches!(empty.sync_read_chunk_unpin(NonZeroUsize::MIN), Err(PayloadError::Truncated { missing }) if missing.get() == 2)
    );
    assert!(
        matches!(run_ready(BoundedPayload::new(&b"a"[..], 3u16).finish()), Err(PayloadError::Truncated { missing }) if missing.get() == 2)
    );
    assert_eq!(
        run_ready(BoundedPayload::new(&b"x"[..], 0usize).finish()).unwrap(),
        b"x"
    );
}

#[test]
fn interrupted_values_refuse_reads_and_queries_but_finish_resynchronizes() {
    let mut payload = BoundedPayload::new(Bytes::from_static(b"abc!"), 3usize);
    {
        let mut decoding = pin!(payload.decode::<FirstThenWait, _>());
        assert!(
            decoding
                .as_mut()
                .poll(&mut Context::from_waker(Waker::noop()))
                .is_pending()
        );
    }
    assert_eq!(payload.remaining(), 2);
    assert_eq!(
        run_ready(payload.remaining_len_unpin()),
        Err(PoisonError::Midway)
    );
    assert_eq!(run_ready(payload.at_end_unpin()), Err(PoisonError::Midway));
    assert!(matches!(
        payload.sync_skip_unpin(Infinite),
        Err(PayloadError::Interrupted {
            source: PoisonError::Midway
        })
    ));
    assert_eq!(run_ready(payload.finish()).unwrap(), b"!"[..]);
}

struct FirstThenWait;
impl<'x, S: ReceiverAccess<Family: Read<Metadata = ()>>> DecodeOn<&'x mut S> for FirstThenWait {
    type Error = nitori_io::calls::ReadArrayError<<S::Family as Read>::Error>;
    type DecodingOn = impl Future<Output = Result<Self, Self::Error>>;
    fn decode_on(io: &'x mut S) -> Self::DecodingOn {
        async move {
            io.decode::<[u8; 1]>().await?;
            core::future::pending().await
        }
    }
}

#[test]
fn poisonable_distinguishes_zero_progress_from_a_failed_prefix() {
    for (bytes, check) in [
        (b"".as_slice(), Ok(())),
        (b"x".as_slice(), Err(PoisonError::Interrupted)),
    ] {
        let mut source = Poisonable::new(Bytes::from_static(bytes));
        assert!(source.sync_decode_unpin::<Whole<[u8; 2]>>().is_err());
        assert_eq!(source.check(), check);
        if !bytes.is_empty() {
            assert!(matches!(
                run_ready(source.at_end_unpin()),
                Err(PoisonableError::Refused {
                    source: PoisonError::Interrupted
                })
            ));
            assert!(matches!(
                source.sync_read_chunk_unpin(NonZeroUsize::MIN),
                Err(PoisonableError::Refused { .. })
            ));
            assert!(matches!(
                run_ready(source.remaining_len_unpin()),
                Err(PoisonableError::Refused { .. })
            ));
            assert!(matches!(
                source.sync_skip_unpin(1usize),
                Err(PoisonableError::Refused { .. })
            ));
        }
    }
}

#[derive(Debug)]
struct Large {
    remaining: u64,
    skips: u8,
    pause: bool,
}
nitori_call::family_receiver!(impl [] for Large);
impl Read for Large {
    type Metadata = ();
    type Error = !;
    fn poll_read<'v, B: BufMut + ?Sized>(
        _: Pin<&mut Self::ReceiverView<'v>>,
        _: &mut Context<'_>,
        _: &mut B,
    ) -> Poll<ReadResult<Self>>
    where
        Self: 'v,
    {
        panic!("finish must skip")
    }
}
impl Skip for Large {
    type Count = u64;
    fn poll_skip<'v, M: Min<u64, Output = u64> + Clone>(
        view: Pin<&mut Self::ReceiverView<'v>>,
        cx: &mut Context<'_>,
        maximum: M,
    ) -> Poll<Result<Option<u64>, !>>
    where
        Self: 'v,
    {
        let source = view.get_pin_mut().get_mut();
        if source.pause && source.skips == 1 {
            source.pause = false;
            cx.waker().wake_by_ref();
            return Poll::Pending;
        }
        if source.remaining == 0 {
            return Poll::Ready(Ok(None));
        }
        let count = Min::min(maximum, Ord::min(source.remaining, 1 << 63));
        source.remaining -= count;
        source.skips += 1;
        Poll::Ready(Ok(Some(count)))
    }
}

#[test]
fn finish_skips_wide_counts_and_keeps_the_next_byte() {
    let source = Large {
        remaining: u64::MAX,
        skips: 0,
        pause: false,
    };
    let mut source = run_ready(BoundedPayload::new(source, u64::MAX - 1).finish()).unwrap();
    assert_eq!(source.remaining, 1);
    assert_eq!(source.skips, 2);
    assert_eq!(
        *source
            .sync_skip_exact_unpin(u64::MAX)
            .unwrap_err()
            .remaining(),
        u64::MAX - 1
    );
}

async fn write<S: ReceiverAccess, V, O, E>(
    io: S,
    length: u64,
    value: V,
) -> Result<O, EncodePayloadError<E, u64>>
where
    V: for<'a> EncodeInto<WriteLimit<S, u64, &'a mut u64>, Output = O, Error = E>,
{
    encode_payload(io, length, value).await
}

#[test]
fn encoding_reports_short_values_and_preserves_overrun_errors() {
    let mut sink = DirectAccess(Vec::new());
    run_ready(write(&mut sink, 0, *b"")).unwrap();
    run_ready(write(&mut sink, 2, *b"ab")).unwrap();
    let error = run_ready(write(&mut sink, u64::MAX, *b"c")).unwrap_err();
    assert_eq!(
        error.to_string(),
        format!(
            "payload ended {} bytes short of its declared length {}",
            u64::MAX - 1,
            u64::MAX
        )
    );
    let EncodePayloadError::ShortPayload { source } = error else {
        panic!("expected short payload")
    };
    assert_eq!(source.length(), u64::MAX);
    assert_eq!(source.missing().get(), u64::MAX - 1);
    let error = run_ready(write(&mut sink, 1, *b"de")).unwrap_err();
    assert_eq!(error.to_string(), "could not encode payload");
    let cause = core::error::Error::source(&error).unwrap();
    assert_eq!(
        cause
            .downcast_ref::<WriteArrayError<!>>()
            .unwrap()
            .completed(),
        1
    );
    assert!(matches!(
        error,
        EncodePayloadError::Value {
            source: WriteArrayError::WriteZero { .. }
        }
    ));
    assert_eq!(sink.0, b"abcd");
}

#[test]
fn cancelled_finish_resumes_with_a_borrowed_limit() {
    let mut io = Large {
        remaining: u64::MAX,
        skips: 0,
        pause: true,
    };
    let mut limit = PayloadLimit::new(u64::MAX - 1);
    {
        let mut finish = pin!(BoundedPayload::borrowing(&mut io, &mut limit).finish());
        assert!(
            finish
                .as_mut()
                .poll(&mut Context::from_waker(Waker::noop()))
                .is_pending()
        );
    }
    assert_eq!(limit.remaining(), u64::MAX - 1 - (1 << 63));
    run_ready(BoundedPayload::borrowing(&mut io, &mut limit).finish()).unwrap();
    assert_eq!((io.skips, io.remaining, limit.remaining()), (2, 1, 0));
}

// A protocol can decode in stages or consume a whole value immediately.
mod envelope {
    use super::*;
    use nitori_codec::staged::{KeepsIo, MapIo};

    struct Envelope<P>(P);

    struct Body<S>(BoundedPayload<S>);
    impl<S> MapIo for Body<S> {
        type Io = S;
        type With<U> = Body<U>;
        fn map_io<U>(self, map: impl FnOnce(S) -> U) -> Self::With<U> {
            Body(self.0.map_io(map))
        }
    }

    impl<P: MapIo> MapIo for Envelope<P> {
        type Io = P::Io;
        type With<U> = Envelope<P::With<U>>;
        fn map_io<U>(self, map: impl FnOnce(P::Io) -> U) -> Self::With<U> {
            Envelope(self.0.map_io(map))
        }
    }

    impl<'x, S: ReceiverAccess> DecodeOn<&'x mut S> for Envelope<Body<S>> {
        type Error = !;
        type Decoded = KeepsIo<Self>;
        type DecodingOn = impl Future<Output = Result<Self::Decoded, Self::Error>>;
        fn decode_on(_: &'x mut S) -> Self::DecodingOn {
            async {
                Ok(KeepsIo::new(|io| {
                    Envelope(Body(BoundedPayload::new(io, 3usize)))
                }))
            }
        }
    }

    impl<'x, S: ReceiverAccess, P, E> DecodeOn<&'x mut S> for Envelope<P>
    where
        P: for<'a, 't, 'v> DecodeFrom<PayloadAccess<'v, 't, 'a, &'x mut S>, Error = E>,
    {
        type Error = DecodeToEndError<E>;
        type DecodingOn = impl Future<Output = Result<Self, Self::Error>>;
        fn decode_on(io: &'x mut S) -> Self::DecodingOn {
            async move { whole(io, 3).await.map(Envelope) }
        }
    }

    #[test]
    fn both_forms_leave_the_same_suffix() {
        let bytes = &b"abc!"[..];
        let Envelope(Body(mut region)) =
            run_ready(Envelope::<Body<_>>::decode_from(DirectAccess(bytes))).unwrap();
        let mut io = DirectAccess(bytes);
        let Envelope(value) = run_ready(Envelope::<[u8; 3]>::decode_from(&mut io)).unwrap();
        assert_eq!(
            value,
            run_ready(region.decode_to_end::<[u8; 3], _>()).unwrap()
        );
        assert_eq!(io, region.into_source().unwrap());
    }
}

#[test]
fn nested_source_failure_keeps_the_cause_and_the_failed_region() {
    use core::error::Error as _;
    let source = Poisonable::new(BoundedPayload::new(Bytes::new(), 2usize));
    let mut region = BoundedPayload::new(source, 1usize);
    let error = region.sync_skip_unpin(Infinite).unwrap_err();
    assert_eq!(error.to_string(), "could not read payload");
    assert_eq!(
        error.source().unwrap().source().unwrap().to_string(),
        "payload ended with 2 bytes missing"
    );
    assert!(
        matches!(error.into_host(), Ok(PayloadError::Host { source: PayloadError::Truncated { missing } }) if missing.get() == 2)
    );
    assert!(!region.truncated());
    assert_eq!(region.remaining(), 1);
    assert!(matches!(
        run_ready(region.finish()),
        Err(PayloadError::Failed)
    ));
}

/// Pause once before the byte at the given position. The receiver itself
/// must stay pinned while the decoder borrows its view.
struct Pausing {
    position: core::cell::Cell<usize>,
    pause_at: core::cell::Cell<Option<usize>>,
    _pin: core::marker::PhantomPinned,
}
nitori_call::family_receiver!(impl [] for Pausing);
impl Read for Pausing {
    type Metadata = ();
    type Error = !;

    fn poll_read<'v, B: BufMut + ?Sized>(
        view: Pin<&mut Self::ReceiverView<'v>>,
        cx: &mut Context<'_>,
        out: &mut B,
    ) -> Poll<ReadResult<Self>>
    where
        Self: 'v,
    {
        let source = view.get_pin_mut();
        let pos = source.position.get();
        if source.pause_at.get() == Some(pos) {
            source.pause_at.set(None);
            cx.waker().wake_by_ref();
            return Poll::Pending;
        }
        let Some(&byte) = b"ab".get(pos).filter(|_| out.has_remaining_mut()) else {
            return Poll::Ready(Ok(None));
        };
        out.put_u8(byte);
        source.position.set(pos + 1);
        Poll::Ready(Ok(Some(nitori_io::ReadSegment {
            count: NonZeroUsize::MIN,
            metadata: (),
        })))
    }
}

#[test]
fn cancelling_a_whole_read_only_poisons_after_the_first_byte() {
    for pause_at in [0, 1] {
        let mut source = pin!(Poisonable::new(Pausing {
            position: core::cell::Cell::new(0),
            pause_at: core::cell::Cell::new(Some(pause_at)),
            _pin: core::marker::PhantomPinned,
        }));
        {
            let mut decoding = pin!(source.as_mut().decode::<Whole<[u8; 2]>>());
            assert!(
                decoding
                    .as_mut()
                    .poll(&mut Context::from_waker(Waker::noop()))
                    .is_pending()
            );
        }
        if pause_at == 0 {
            assert_eq!(source.check(), Ok(()));
            assert_eq!(
                run_ready(source.as_mut().decode::<Whole<[u8; 2]>>()).unwrap(),
                Whole(*b"ab")
            );
        } else {
            assert_eq!(source.check(), Err(PoisonError::Midway));
            let error = run_ready(source.as_mut().decode::<[u8; 1]>()).unwrap_err();
            assert_eq!(
                error.host_error(),
                Some(&PoisonableError::Refused {
                    source: PoisonError::Midway
                })
            );
        }
    }
}

#[test]
fn decode_to_end_preserves_the_value_error_and_its_truncation_cause() {
    use core::error::Error as _;
    use nitori_io::calls::ReadArrayError;
    let mut payload = BoundedPayload::new(Bytes::from_static(b"a"), 3usize);
    let error = run_ready(payload.decode_to_end::<[u8; 2], _>()).unwrap_err();
    assert!(matches!(error, DecodeToEndError::Value { .. }));
    assert_eq!(error.to_string(), "could not read the value of the payload");
    let value = error
        .source()
        .unwrap()
        .downcast_ref::<ReadArrayError<PayloadError<!>>>()
        .unwrap();
    assert_eq!(value.completed(), 1);
    assert_eq!(value.to_string(), "read failed after 1 bytes");
    let cause = value
        .source()
        .unwrap()
        .downcast_ref::<PayloadError<!>>()
        .unwrap();
    assert_eq!(value.host_error(), Some(cause));
    assert!(matches!(cause, PayloadError::Truncated { missing } if missing.get() == 2));
    assert!(cause.source().is_none());
}

/// Reports two bytes on reads and one past the maximum on skips.
struct Overreporting;
nitori_call::family_receiver!(impl [] for Overreporting);
impl Read for Overreporting {
    type Metadata = ();
    type Error = !;
    fn poll_read<'v, B: BufMut + ?Sized>(
        _: Pin<&mut Self::ReceiverView<'v>>,
        _: &mut Context<'_>,
        _: &mut B,
    ) -> Poll<ReadResult<Self>>
    where
        Self: 'v,
    {
        Poll::Ready(Ok(Some(nitori_io::ReadSegment {
            count: NonZeroUsize::new(2).unwrap(),
            metadata: (),
        })))
    }
}

impl ReadChunk for Overreporting {
    type Chunk = &'static [u8];
    fn poll_read_chunk<'v>(
        _: Pin<&mut Self::ReceiverView<'v>>,
        _: &mut Context<'_>,
        _: NonZeroUsize,
    ) -> Poll<nitori_io::ChunkResult<Self>>
    where
        Self: 'v,
    {
        Poll::Ready(Ok(Some(nitori_io::ChunkSegment {
            chunk: b"ab",
            metadata: (),
        })))
    }
}

impl Skip for Overreporting {
    type Count = u128;
    fn poll_skip<'v, M: Min<u128, Output = u128> + Clone>(
        _: Pin<&mut Self::ReceiverView<'v>>,
        _: &mut Context<'_>,
        maximum: M,
    ) -> Poll<Result<Option<u128>, !>>
    where
        Self: 'v,
    {
        Poll::Ready(Ok(Some(Min::min(maximum, u128::from(u64::MAX)) + 1)))
    }
}

#[test]
#[should_panic = "read exceeded the requested capacity"]
fn a_read_cannot_exceed_the_payload() {
    let _ = BoundedPayload::new(Overreporting, 1usize).sync_read_unpin(&mut Vec::new());
}

#[test]
#[should_panic = "invalid read chunk length"]
fn a_chunk_cannot_exceed_the_callers_maximum() {
    let _ = BoundedPayload::new(Overreporting, 3usize).sync_read_chunk_unpin(NonZeroUsize::MIN);
}

#[test]
#[should_panic = "skip exceeded the requested maximum"]
fn a_wide_skip_cannot_wrap_or_saturate_at_the_payload_boundary() {
    let _ = BoundedPayload::new(Overreporting, u64::MAX).sync_skip_unpin(Infinite);
}

#[test]
#[should_panic = "skip exceeded the requested maximum"]
fn a_skip_cannot_exceed_a_tighter_caller_maximum() {
    let _ = BoundedPayload::new(Overreporting, u64::MAX).sync_skip_unpin(1u8);
}

#[test]
fn short_narrow_payload_and_wide_remainder() {
    let mut sink = DirectAccess(Vec::new());
    let error = run_ready(encode_payload(&mut sink, 4u16, *b"ab")).unwrap_err();
    let EncodePayloadError::ShortPayload { source } = error else {
        panic!()
    };
    assert_eq!((source.length(), source.missing().get()), (4u16, 2u16));
    let mut payload = BoundedPayload::new(&b"a"[..], u128::MAX);
    let error = run_ready(payload.decode_to_end::<[u8; 1], _>()).unwrap_err();
    assert!(matches!(error, DecodeToEndError::Unread { left } if left.get() == u128::MAX - 1));
    assert!(
        matches!(run_ready(payload.finish()), Err(PayloadError::Truncated { missing }) if missing.get() == u128::MAX - 1)
    );
}

#[test]
fn an_interrupted_last_byte_needs_explicit_finish() {
    let mut region = BoundedPayload::new(&b"a!"[..], 1u16);
    {
        let mut value = pin!(region.decode::<FirstThenWait, _>());
        assert!(
            value
                .as_mut()
                .poll(&mut Context::from_waker(Waker::noop()))
                .is_pending()
        );
    }
    assert_eq!(region.remaining(), 0);
    let region = region.into_source().unwrap_err();
    assert_eq!(run_ready(region.finish()).unwrap(), b"!");
}
