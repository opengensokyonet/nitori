//! A sink that writes a payload as one unit, a step per poll: the length,
//! each byte, then the end. It can wait once before each step and before
//! each flush, and fail unit writes or flushes. It logs what it did into
//! storage reserved ahead, so that it allocates nothing while logging.
#![allow(dead_code)]
use core::{
    future::{Future, poll_fn},
    pin::{Pin, pin},
    task::{Context, Poll, Waker, ready},
};
use nitori_call::{
    BorrowedReceiver, Emitter, Operation, ReceiverAccess, ReceiverSlot, Start, family_receiver,
};
use nitori_io::{Flush, WithPayload, WithPayloadView, WriteUnit};

/// Why the sink failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnitsError {
    /// A unit write failed after writing some of its bytes.
    Unit,
    /// The sink refuses all further writes.
    Closed,
    /// A flush was refused.
    Flush,
}

/// What the sink did, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// A unit write began with a payload of this length.
    Head(usize),
    /// A byte of the unit being written.
    Byte(u8),
    /// The unit being written is complete.
    Done,
    /// The unit being written failed.
    Failed,
    /// A flush reached the sink.
    Flushed,
}

#[derive(Debug)]
pub struct Units {
    pub events: Vec<Event>,
    /// Wait once before each step of a unit write and before each flush.
    pub paced: bool,
    waiting: bool,
    /// Fail this many unit writes at their last byte.
    pub failures: usize,
    /// Refuse writes even when there is no payload.
    pub closed: bool,
    /// Refuse every flush.
    pub refuse_flush: bool,
}

family_receiver!(impl [] for Units);

impl Units {
    pub fn new() -> Self {
        Self::with_capacity(0)
    }

    /// A sink whose log holds `capacity` events without allocating.
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            events: Vec::with_capacity(capacity),
            paced: false,
            waiting: false,
            failures: 0,
            closed: false,
            refuse_flush: false,
        }
    }

    pub fn paced() -> Self {
        Self {
            paced: true,
            ..Self::new()
        }
    }

    /// Wait once when paced, then let one step through.
    fn poll_paced(&mut self, cx: &mut Context<'_>) -> Poll<()> {
        if !self.paced || self.waiting {
            self.waiting = false;
            Poll::Ready(())
        } else {
            self.waiting = true;
            cx.waker().wake_by_ref();
            Poll::Pending
        }
    }

    /// The units written whole.
    pub fn units(&self) -> Vec<Vec<u8>> {
        self.collect(Event::Done)
    }

    /// The bytes that the failed unit writes wrote.
    pub fn failed(&self) -> Vec<Vec<u8>> {
        self.collect(Event::Failed)
    }

    fn collect(&self, end: Event) -> Vec<Vec<u8>> {
        let mut units = Vec::new();
        let mut current = Vec::new();
        for event in &self.events {
            match *event {
                Event::Head(_) => current.clear(),
                Event::Byte(byte) => current.push(byte),
                event if event == end => units.push(core::mem::take(&mut current)),
                _ => {}
            }
        }
        units
    }

    /// How many flushes reached the sink.
    pub fn flushes(&self) -> usize {
        self.events
            .iter()
            .filter(|event| **event == Event::Flushed)
            .count()
    }

    /// Whether a unit write began and has not ended.
    pub fn writing(&self) -> bool {
        let mut writing = false;
        for event in &self.events {
            match event {
                Event::Head(_) => writing = true,
                Event::Done | Event::Failed => writing = false,
                _ => {}
            }
        }
        writing
    }
}

impl Flush for Units {
    type Error = UnitsError;

    fn poll_flush<'v>(
        host: Pin<&mut Self::ReceiverView<'v>>,
        cx: &mut Context<'_>,
    ) -> Poll<Result<(), UnitsError>>
    where
        Self: 'v,
    {
        let units = host.get_pin_mut().get_mut();
        ready!(units.poll_paced(cx));
        if units.refuse_flush {
            return Poll::Ready(Err(UnitsError::Flush));
        }
        units.events.push(Event::Flushed);
        Poll::Ready(Ok(()))
    }
}

impl WriteUnit for Units {
    type WritePayload = Emit;

    fn write_payload() -> Emit {
        Emit
    }

    fn poll_write_empty<'v>(
        host: Pin<&mut Self::ReceiverView<'v>>,
        cx: &mut Context<'_>,
    ) -> Poll<Result<(), UnitsError>>
    where
        Self: 'v,
    {
        let units = host.get_pin_mut().get_mut();
        ready!(units.poll_paced(cx));
        if units.closed {
            return Poll::Ready(Err(UnitsError::Closed));
        }
        Poll::Ready(Ok(()))
    }
}

/// Write the payload of the view as one unit.
#[derive(Debug)]
pub struct Emit;

impl Operation<WithPayload<Units>> for Emit {
    type Output = Result<(), UnitsError>;
    type Yield = !;
}

impl<'s> Start<'s, ReceiverSlot<'s, WithPayload<Units>>> for Emit {
    type Fut = impl Future<Output = Result<(), UnitsError>>;

    fn start(self, mut io: ReceiverSlot<'s, WithPayload<Units>>, _: Emitter<'s, !>) -> Self::Fut {
        async move {
            let length = step(&mut io, |units, payload| {
                if units.closed {
                    return Err(UnitsError::Closed);
                }
                units.events.push(Event::Head(payload.len()));
                Ok(payload.len())
            })
            .await?;
            for index in 0..length {
                step(&mut io, |units, payload| {
                    assert_eq!(
                        payload.len(),
                        length,
                        "the payload changed while its unit was written"
                    );
                    if units.failures > 0 && index + 1 == length {
                        units.failures -= 1;
                        units.events.push(Event::Failed);
                        return Err(UnitsError::Unit);
                    }
                    units.events.push(Event::Byte(payload[index]));
                    Ok(())
                })
                .await?;
            }
            step(&mut io, |units, _| {
                units.events.push(Event::Done);
                Ok(())
            })
            .await
        }
    }
}

/// Wait when paced, then run `action` on the sink and the payload.
async fn step<A, T>(
    io: &mut A,
    mut action: impl FnMut(&mut Units, &[u8]) -> Result<T, UnitsError>,
) -> Result<T, UnitsError>
where
    A: ReceiverAccess<Family = WithPayload<Units>>,
{
    poll_fn(|cx| {
        io.poll_access(cx, |access, cx| {
            let view: Pin<&mut WithPayloadView<'_, BorrowedReceiver<'_, Units>>> =
                access.into_pin();
            let payload = view.payload();
            let units = view.get_pin_mut().get_pin_mut().get_mut();
            ready!(units.poll_paced(cx));
            Poll::Ready(action(units, payload))
        })
    })
    .await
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
