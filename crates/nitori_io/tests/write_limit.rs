//! A write limit checks the count its parent reports, as a read limit does.
use bytes::{Buf, BufMut};
use core::{
    pin::{Pin, pin},
    task::{Context, Poll, Waker},
};
use nitori_call::Receiver;
use nitori_io::{
    Write,
    adapters::{WriteLimit, WriteLimited},
};

/// Reports more than it was offered, against the contract of `Write`.
struct Overcounting;
nitori_call::family_receiver!(impl [] for Overcounting);
impl Write<()> for Overcounting {
    type Error = !;
    type Report = ();
    fn poll_write<'v, I: Buf + ?Sized>(
        _: Pin<&mut Self::ReceiverView<'v>>,
        _: &mut Context<'_>,
        input: &mut I,
        _: &(),
    ) -> Poll<Result<Option<nitori_io::WriteSegment<Self::Report>>, !>>
    where
        Self: 'v,
    {
        Poll::Ready(Ok(written(input.remaining() + 10)))
    }
}

#[test]
#[should_panic = "write exceeded the offered input"]
fn a_write_counted_beyond_the_limit_panics() {
    let mut host = Overcounting;
    let mut limit = 3;
    let mut limited = pin!(WriteLimit::borrowing(
        Pin::new(&mut host).view(),
        &mut limit
    ));
    let _ = <WriteLimited<Overcounting> as Write<()>>::poll_write(
        limited.as_mut(),
        &mut Context::from_waker(Waker::noop()),
        &mut &b"abcdef"[..],
        &(),
    );
}

/// Reports more than the remaining input when `input.remaining() < budget`,
/// even though the reported count is within the budget itself.
struct OvercountingShortInput;
nitori_call::family_receiver!(impl [] for OvercountingShortInput);
impl Write<()> for OvercountingShortInput {
    type Error = !;
    type Report = ();
    fn poll_write<'v, I: Buf + ?Sized>(
        _: Pin<&mut Self::ReceiverView<'v>>,
        _: &mut Context<'_>,
        input: &mut I,
        _: &(),
    ) -> Poll<Result<Option<nitori_io::WriteSegment<Self::Report>>, !>>
    where
        Self: 'v,
    {
        let offered = input.remaining();
        input.advance(offered);
        Poll::Ready(Ok(written(offered + 2)))
    }
}

#[test]
#[should_panic = "write exceeded the offered input"]
fn a_write_counted_beyond_short_input_within_budget_panics() {
    let mut host = OvercountingShortInput;
    let mut limit = 5;
    let mut limited = pin!(WriteLimit::borrowing(
        Pin::new(&mut host).view(),
        &mut limit
    ));
    let _ = <WriteLimited<OvercountingShortInput> as Write<()>>::poll_write(
        limited.as_mut(),
        &mut Context::from_waker(Waker::noop()),
        &mut &b"ab"[..],
        &(),
    );
}

fn written(count: usize) -> Option<nitori_io::WriteSegment<()>> {
    core::num::NonZeroUsize::new(count).map(|count| nitori_io::WriteSegment { count, report: () })
}

#[test]
fn a_receiver_and_its_view_share_the_same_write_budget() {
    use nitori_call::Direct;
    use nitori_io::{Filled, LentBuffer, LentOutcome, WriteLent, prelude::*};

    let mut remaining = 3;
    let mut sink = WriteLimit::borrowing(Vec::new(), &mut remaining);
    {
        let mut view = pin!(Pin::new(&mut sink).view());
        let mut cx = Context::from_waker(Waker::noop());
        let result = <WriteLimited<Direct<Vec<u8>>> as WriteLent<()>>::poll_write_lent(
            view.as_mut(),
            &mut cx,
            core::num::NonZeroUsize::new(4).unwrap(),
            |buffer: &mut LentBuffer<_>| {
                buffer.buffer().put_slice(b"a");
                Ok::<_, !>(Filled {
                    value: (),
                    options: (),
                })
            },
        );
        assert!(matches!(
            result,
            Poll::Ready(Ok(Some(LentOutcome::Kept(_))))
        ));
    }

    assert!(sink.sync_write_all_unpin(b"bc".as_slice(), ()).is_ok());
    let sink = sink.into_parts().io;
    assert_eq!(sink, b"abc");
    assert_eq!(remaining, 0);
}

#[test]
fn nested_write_wrappers_work_with_a_generic_send_receiver() {
    use core::future::Future;
    use nitori_io::{
        adapters::{FixedOptions, MappedOptions},
        prelude::*,
    };

    fn require_send<F: Future + Send>(future: F) -> F {
        future
    }

    fn write<R>(sink: &mut R, bytes: &[u8]) -> impl Future<Output = ()> + Send
    where
        R: Receiver<Family: Write<(), Error = !, Report = ()>> + Send + Unpin,
    {
        require_send(async move {
            let limited = WriteLimit::new(sink, 2usize);
            let mut mapped = MappedOptions::new(limited, FixedOptions(()));
            let result = mapped.write_all_unpin(bytes, false).await;
            assert_eq!(result.unwrap_err().completed(), 2);
            assert_eq!(*mapped.get_ref().budget(), 0);
        })
    }

    let payload = *b"abc";
    let mut sink = Vec::new();
    assert_eq!(
        pin!(write(&mut sink, &payload)).poll(&mut Context::from_waker(Waker::noop())),
        Poll::Ready(())
    );
    assert_eq!(sink, b"ab");
}

#[test]
fn wide_budgets_count_kept_bytes_and_stop_before_the_next_write() {
    use nitori_io::{Filled, LentOutcome, WriteLent, prelude::*};
    for budget in [3u64, u64::MAX] {
        let mut remaining = budget;
        let mut sink = WriteLimit::borrowing(Vec::new(), &mut remaining);
        sink.sync_write_all_unpin(b"ab".as_slice(), ()).unwrap();
        let mut granted = 0;
        let result =
            <WriteLimited<nitori_call::Direct<Vec<u8>>, u64> as WriteLent<()>>::poll_write_lent(
                pin!(Pin::new(&mut sink).view()),
                &mut Context::from_waker(Waker::noop()),
                core::num::NonZeroUsize::new(2).unwrap(),
                |buffer| {
                    granted = buffer.buffer().remaining_mut();
                    buffer.buffer().put_slice(b"c");
                    Ok::<_, !>(Filled {
                        value: (),
                        options: (),
                    })
                },
            );
        assert!(matches!(
            result,
            Poll::Ready(Ok(Some(LentOutcome::Kept(_))))
        ));
        assert_eq!(granted, if budget == 3 { 1 } else { 2 });
        assert_eq!(sink.into_parts().io, b"abc");
        assert_eq!(remaining, budget - 3);
    }
    let mut sink: WriteLimit<_, u64> = WriteLimit::new(Vec::new(), 0);
    assert_eq!(
        sink.sync_write_all_unpin(b"x".as_slice(), ())
            .unwrap_err()
            .completed(),
        0
    );
    assert!(sink.get_ref().is_empty());
}

/// Both ways to write wait once and then fail before accepting anything.
#[derive(Default)]
struct WaitThenFail {
    waited: bool,
}
impl WaitThenFail {
    fn poll<T>(&mut self, cx: &mut Context<'_>) -> Poll<Result<T, &'static str>> {
        if self.waited {
            Poll::Ready(Err("closed"))
        } else {
            self.waited = true;
            cx.waker().wake_by_ref();
            Poll::Pending
        }
    }
}

nitori_call::family_receiver!(impl [] for WaitThenFail);
impl Write<()> for WaitThenFail {
    type Error = &'static str;
    type Report = ();
    fn poll_write<'v, I: Buf + ?Sized>(
        view: Pin<&mut Self::ReceiverView<'v>>,
        cx: &mut Context<'_>,
        _: &mut I,
        _: &(),
    ) -> Poll<nitori_io::WriteResult<Self, ()>>
    where
        Self: 'v,
    {
        view.get_pin_mut().poll(cx)
    }
}

impl nitori_io::WriteLent<()> for WaitThenFail {
    type Buffer<'l> = &'l mut [u8];
    fn poll_write_lent<'v, T, A, Fill>(
        view: Pin<&mut Self::ReceiverView<'v>>,
        cx: &mut Context<'_>,
        _: core::num::NonZeroUsize,
        _: Fill,
    ) -> Poll<nitori_io::WriteLentResult<Self, (), T, A>>
    where
        Self: 'v,
        Fill: for<'l> FnOnce(
            &mut nitori_io::LentBuffer<Self::Buffer<'l>>,
        ) -> Result<nitori_io::Filled<T, ()>, A>,
    {
        view.get_pin_mut().poll(cx)
    }
}

#[test]
fn wide_budgets_are_unchanged_without_accepted_bytes() {
    use core::num::NonZeroUsize;
    use nitori_io::{Filled, LentOutcome, PollWriteExt as _};

    let mut cx = Context::from_waker(Waker::noop());
    let mut ordinary = WriteLimit::new(WaitThenFail::default(), u64::MAX);
    let mut lending = WriteLimit::new(WaitThenFail::default(), u64::MAX);
    let mut input = b"abc".as_slice();
    for expected in [Poll::Pending, Poll::Ready(Err("closed"))] {
        let write = Pin::new(&mut ordinary).poll_write(&mut cx, &mut input, &());
        assert_eq!(write.map_ok(|_| ()), expected);
        assert_eq!(input, b"abc");
        assert_eq!(*ordinary.budget(), u64::MAX);
        let loan =
            Pin::new(&mut lending).poll_write_lent::<(), (), _>(&mut cx, NonZeroUsize::MIN, |_| {
                panic!("unexpected fill")
            });
        assert_eq!(loan.map_ok(|_| ()), expected);
        assert_eq!(*lending.budget(), u64::MAX);
    }

    let mut sink = WriteLimit::new(Vec::<u8>::new(), u64::MAX);
    let empty = Pin::new(&mut sink).poll_write(&mut cx, &mut b"".as_slice(), &());
    assert_eq!(empty, Poll::Ready(Ok(None)));
    assert_eq!(*sink.budget(), u64::MAX);

    let nothing = Pin::new(&mut sink).poll_write_lent(&mut cx, NonZeroUsize::MIN, |_| {
        Ok::<_, !>(Filled {
            value: 7,
            options: (),
        })
    });
    assert_eq!(nothing, Poll::Ready(Ok(Some(LentOutcome::NotKept(7)))));
    assert_eq!(*sink.budget(), u64::MAX);
    let abandoned = Pin::new(&mut sink).poll_write_lent(&mut cx, NonZeroUsize::MIN, |buffer| {
        buffer.buffer().put_u8(b'x');
        Err::<Filled<(), ()>, _>("cancelled")
    });
    assert_eq!(
        abandoned,
        Poll::Ready(Ok(Some(LentOutcome::GaveUp("cancelled"))))
    );
    assert_eq!(*sink.budget(), u64::MAX);
    assert!(sink.get_ref().is_empty());
}
