//! Observing a transfer at the outermost capability boundary.
use bytes::{Buf, BufMut, BytesMut};
use core::{
    num::NonZeroUsize,
    pin::{Pin, pin},
    task::{Context, Poll, Waker},
};
use nitori_call::DirectAccess;
use nitori_codec::{
    PoisonError, Poisonable, PoisonableError, Whole,
    prelude::*,
    progress::{Progress, TrackProgress},
};
use nitori_io::{ChunkResult, Filled, LentOutcome, ReadResult, WriteResult, prelude::*};
use std::panic::{AssertUnwindSafe, catch_unwind};

fn cx() -> Context<'static> {
    Context::from_waker(Waker::noop())
}

#[derive(Default)]
struct Transfers(usize);
impl TrackProgress for Transfers {
    fn progressed(&mut self) {
        self.0 += 1;
    }
}

#[test]
fn only_transfers_count_and_previous_progress_survives_empty_polls() {
    let mut count = Transfers::default();
    let mut io = Progress::borrowing(BytesMut::from(&b"abc"[..]), &mut count);
    assert_eq!(io.sync_skip_unpin(0), Ok(Some(0)));
    assert_eq!(io.sync_remaining_len_unpin(), Ok(3));
    assert_eq!(io.sync_at_end_unpin(), Ok(false));
    assert_eq!(io.sync_skip_unpin(1), Ok(Some(1)));
    assert_eq!(io.sync_decode_unpin::<[u8; 1]>().unwrap(), *b"b");
    assert_eq!(
        io.sync_read_chunk_unpin(NonZeroUsize::MIN)
            .unwrap()
            .unwrap()
            .chunk,
        b"c"[..]
    );
    assert_eq!(io.sync_skip_unpin(1), Ok(None));
    assert_eq!(io.sync_read_unpin(&mut Vec::new()), Ok(None));
    assert_eq!(io.sync_read_chunk_unpin(NonZeroUsize::MIN), Ok(None));
    io.sync_encode_unpin(*b"d").unwrap();
    assert_eq!(
        Pin::new(&mut io).poll_write(&mut cx(), &mut b"".as_slice(), &()),
        Poll::Ready(Ok(None))
    );
    assert_eq!(io.into_inner(), b"d"[..]);
    assert_eq!(count.0, 4);
}

#[test]
fn borrowed_access_observes_progress_without_a_poison_state() {
    let mut moved = false;
    let mut input = DirectAccess(b"abc".as_slice());
    {
        let mut observed = Progress::borrowing(&mut input, &mut moved);
        let mut skip = pin!(observed.skip_exact(2u64));
        assert!(matches!(skip.as_mut().poll(&mut cx()), Poll::Ready(Ok(()))));
    }
    assert!(moved);
    assert_eq!(input.0, b"c");
}

#[test]
fn only_kept_loans_count_and_return_the_fill_value() {
    let mut count = Transfers::default();
    let mut sink = Progress::borrowing(Poisonable::new(BytesMut::new()), &mut count);
    let empty = Pin::new(&mut sink).poll_write_lent(&mut cx(), NonZeroUsize::MIN, |_| {
        Ok::<_, !>(Filled {
            value: 3,
            options: (),
        })
    });
    assert_eq!(empty, Poll::Ready(Ok(Some(LentOutcome::NotKept(3)))));
    let abort = Pin::new(&mut sink).poll_write_lent(&mut cx(), NonZeroUsize::MIN, |loan| {
        loan.buffer().put_u8(b'a');
        Err::<Filled<(), ()>, _>(7)
    });
    assert_eq!(abort, Poll::Ready(Ok(Some(LentOutcome::GaveUp(7)))));
    let kept = Pin::new(&mut sink).poll_write_lent(&mut cx(), NonZeroUsize::MIN, |loan| {
        loan.buffer().put_u8(b'b');
        Ok::<_, !>(Filled {
            value: 11,
            options: (),
        })
    });
    assert!(
        matches!(kept, Poll::Ready(Ok(Some(LentOutcome::Kept(segment)))) if segment.count == NonZeroUsize::MIN && segment.value == 11)
    );
    let inner = sink.into_inner();
    assert_eq!(count.0, 1);
    assert_eq!(inner.check(), Ok(()));
    assert_eq!(inner.into_inner(), b"b"[..]);
}

#[test]
fn whole_failure_only_interrupts_after_a_write() {
    for capacity in 0..=2 {
        let mut storage = [0; 2];
        let mut sink = Poisonable::new(&mut storage[..capacity]);
        let result = sink.sync_encode_unpin(Whole(*b"ab"));
        assert_eq!(result.is_ok(), capacity == 2);
        if capacity == 1 {
            assert_eq!(sink.check(), Err(PoisonError::Interrupted));
            let refused = Pin::new(&mut sink).poll_write_lent(
                &mut cx(),
                NonZeroUsize::MIN,
                |_| -> Result<Filled<(), ()>, !> { panic!("refused loan must not call fill") },
            );
            assert!(matches!(
                refused,
                Poll::Ready(Err(PoisonableError::Refused {
                    source: PoisonError::Interrupted
                }))
            ));
        } else {
            assert_eq!(sink.check(), Ok(()));
        }
        assert_eq!(&storage[..capacity], &b"ab"[..capacity]);
    }
}

// Every unwinding branch records a visible effect first.
#[derive(Default)]
struct Probe(usize);
nitori_call::family_receiver!(impl [] for Probe);

impl Probe {
    fn interrupt(&mut self) -> ! {
        self.0 += 1;
        panic!("after transfer")
    }
}

impl Read for Probe {
    type Error = !;
    type Metadata = ();
    fn poll_read<'v, B: BufMut + ?Sized>(
        host: Pin<&mut Self::ReceiverView<'v>>,
        _: &mut Context<'_>,
        out: &mut B,
    ) -> Poll<ReadResult<Self>>
    where
        Self: 'v,
    {
        out.put_u8(1);
        host.get_pin_mut().get_mut().interrupt()
    }
}

impl ReadChunk for Probe {
    type Chunk = BytesMut;
    fn poll_read_chunk<'v>(
        host: Pin<&mut Self::ReceiverView<'v>>,
        _: &mut Context<'_>,
        _: NonZeroUsize,
    ) -> Poll<ChunkResult<Self>>
    where
        Self: 'v,
    {
        host.get_pin_mut().get_mut().interrupt()
    }
}

impl Skip for Probe {
    fn poll_skip<'v>(
        host: Pin<&mut Self::ReceiverView<'v>>,
        _: &mut Context<'_>,
        _: usize,
    ) -> Poll<Result<Option<usize>, !>>
    where
        Self: 'v,
    {
        host.get_pin_mut().get_mut().interrupt()
    }
}

impl Write<()> for Probe {
    type Error = u8;
    type Report = ();
    fn poll_write<'v, B: Buf + ?Sized>(
        host: Pin<&mut Self::ReceiverView<'v>>,
        cx: &mut Context<'_>,
        input: &mut B,
        _: &(),
    ) -> Poll<WriteResult<Self, ()>>
    where
        Self: 'v,
    {
        match input.remaining() {
            0 => Poll::Ready(Err(9)),
            1 => {
                cx.waker().wake_by_ref();
                Poll::Pending
            }
            _ => {
                input.advance(1);
                host.get_pin_mut().get_mut().interrupt()
            }
        }
    }
}

impl Write<u8> for Probe {
    type Error = !;
    type Report = u8;
    fn poll_write<'v, B: Buf + ?Sized>(
        host: Pin<&mut Self::ReceiverView<'v>>,
        _: &mut Context<'_>,
        input: &mut B,
        priority: &u8,
    ) -> Poll<WriteResult<Self, u8>>
    where
        Self: 'v,
    {
        if !input.has_remaining() {
            return Poll::Ready(Ok(None));
        }
        input.advance(1);
        host.get_pin_mut().get_mut().0 += 1;
        Poll::Ready(Ok(Some(nitori_io::WriteSegment {
            count: NonZeroUsize::MIN,
            report: *priority,
        })))
    }
}

impl Flush for Probe {
    type Error = !;
    fn poll_flush<'v>(
        host: Pin<&mut Self::ReceiverView<'v>>,
        _: &mut Context<'_>,
    ) -> Poll<Result<(), !>>
    where
        Self: 'v,
    {
        let probe = host.get_pin_mut().get_mut();
        if probe.0 == 0 {
            probe.interrupt();
        }
        probe.0 += 1;
        Poll::Ready(Ok(()))
    }
}

#[test]
fn write_options_and_reports_survive_a_successful_flush() {
    let mut count = Transfers::default();
    let mut io = Progress::borrowing(Poisonable::new(Probe::default()), &mut count);
    let mut input = b"ab".as_slice();
    assert_eq!(
        Pin::new(&mut io).poll_write(&mut cx(), &mut input, &7u8),
        Poll::Ready(Ok(Some(nitori_io::WriteSegment {
            count: NonZeroUsize::MIN,
            report: 7
        })))
    );
    assert_eq!(input, b"b");
    assert_eq!(io.sync_flush_unpin(), Ok(()));
    let sink = io.into_inner();
    assert_eq!(sink.check(), Ok(()));
    assert_eq!(sink.into_inner().0, 2);
    assert_eq!(count.0, 1);
}

#[test]
fn pending_and_error_leave_both_wrappers_reusable() {
    let mut moved = false;
    let mut io = Progress::borrowing(Poisonable::new(Probe::default()), &mut moved);
    let mut input = b"x".as_slice();
    assert!(
        Pin::new(&mut io)
            .poll_write(&mut cx(), &mut input, &())
            .is_pending()
    );
    assert_eq!(input, b"x");
    assert_eq!(
        Pin::new(&mut io).poll_write(&mut cx(), &mut b"".as_slice(), &()),
        Poll::Ready(Err(PoisonableError::Host { source: 9 }))
    );
    assert_eq!(io.into_inner().check(), Ok(()));
    assert!(!moved);
}

#[test]
fn each_unwinding_transfer_marks_progress_and_refuses_further_io() {
    for operation in ["read", "chunk", "skip", "write", "flush"] {
        let mut moved = false;
        let mut host = Poisonable::new(Probe::default());
        let mut io = Progress::borrowing(&mut host, &mut moved);
        let mut input = b"ab".as_slice();
        let mut output = Vec::new();
        let result = catch_unwind(AssertUnwindSafe(|| {
            let io = Pin::new(&mut io);
            match operation {
                "read" => {
                    let _ = io.poll_read(&mut cx(), &mut output);
                }
                "chunk" => {
                    let _ = io.poll_read_chunk(&mut cx(), NonZeroUsize::MIN);
                }
                "skip" => {
                    let _ = io.poll_skip(&mut cx(), 1);
                }
                "write" => {
                    let _ = io.poll_write(&mut cx(), &mut input, &());
                }
                "flush" => {
                    let _ = io.poll_flush(&mut cx());
                }
                _ => unreachable!(),
            }
        }));
        assert!(result.is_err());
        assert_eq!(moved, operation != "flush", "{operation}");
        assert_eq!(host.check(), Err(PoisonError::Interrupted));
        assert_eq!(
            host.sync_flush_unpin(),
            Err(PoisonableError::Refused {
                source: PoisonError::Interrupted
            })
        );
        assert!(matches!(
            Pin::new(&mut host).poll_write(&mut cx(), &mut input, &()),
            Poll::Ready(Err(PoisonableError::Refused {
                source: PoisonError::Interrupted
            }))
        ));
        assert_eq!(host.into_inner().0, 1);
        if operation == "write" {
            assert_eq!(input, b"b");
        }
        if operation == "read" {
            assert_eq!(output, [1]);
        }
    }
}

#[test]
fn unwinding_fill_marks_progress_and_interrupts_the_sink() {
    let mut moved = false;
    let mut sink = Poisonable::new(BytesMut::new());
    let mut io = Progress::borrowing(&mut sink, &mut moved);
    let result = catch_unwind(AssertUnwindSafe(|| {
        let _ = Pin::new(&mut io).poll_write_lent(
            &mut cx(),
            NonZeroUsize::MIN,
            |loan| -> Result<Filled<(), ()>, !> {
                loan.buffer().put_u8(1);
                panic!("fill interrupted")
            },
        );
    }));
    assert!(result.is_err());
    assert!(moved);
    assert_eq!(sink.check(), Err(PoisonError::Interrupted));
}

#[test]
fn a_payload_cannot_skip_past_an_unaccounted_transfer() {
    use nitori_codec::{BoundedPayload, PayloadError};

    let mut host = Probe::default();
    let mut payload = BoundedPayload::new(&mut host, 2u64);
    let result = catch_unwind(AssertUnwindSafe(|| {
        let _ = Pin::new(&mut payload).poll_skip(&mut cx(), 1);
    }));
    assert!(result.is_err());
    {
        let mut finish = pin!(payload.finish());
        assert!(matches!(
            finish.as_mut().poll(&mut cx()),
            Poll::Ready(Err(PayloadError::Failed))
        ));
    }
    assert_eq!(host.0, 1);
}
