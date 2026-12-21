//! Calls that borrow a responder keep their view until the last answer.
#![feature(impl_trait_in_assoc_type)]
#![forbid(unsafe_code)]

use std::{
    cell::Cell,
    future::{Future, poll_fn},
    pin::Pin,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    task::{Context, Poll, Wake, Waker},
    time::Duration,
};

use nitori_call::{LentAccess, call};
use nitori_driver::{
    call::{
        CallFamily, CallKind, CallPosition, CallService, CallView, CallWork, Composition, Declared,
        LoanExchange, LoanNeeds, Respond, ServiceWork,
    },
    component::{ArgsOf, Build, Component, Part, PartList},
    composition,
    driver::{Driver, Edit, HandlerFor},
    export_needs,
    id::Numbered,
    need::{Clock, Defer, KeyedView, Mut, Pos, Ref, Under, View},
    nitori_hetero::{List, list, list_pat},
    part,
    react::{Deferred, Reaction, ReactionPoint},
    request::{HandleRequest, NodeRequest, UndeliveredReason},
    structure::{KeyAddress, NodeKind, SlotVec},
};

// Manual input and clock for two independent calls. Neither is an
// intermediary between frame dispatch and the chosen implementation.
#[derive(Default)]
struct Input {
    probe: Rc<()>,
    wake_timer: Cell<Option<Waker>>,
    payload: Cell<Option<Box<[u8]>>>,
    waiter: Cell<Option<Waker>>,
}

#[derive(Clone, Default)]
struct Manual(Rc<Time>);

#[derive(Default)]
struct Time {
    now: Cell<Duration>,
    alarms: Cell<usize>,
    waiter: Cell<Option<Waker>>,
}

struct Alarm {
    clock: Manual,
    deadline: Duration,
}

impl Future for Alarm {
    type Output = ();

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        if self.clock.0.now.get() >= self.deadline {
            return Poll::Ready(());
        }
        self.clock.0.waiter.set(Some(cx.waker().clone()));
        Poll::Pending
    }
}

impl nitori_clock::MonotonicClock for Manual {
    type Instant = Duration;
    type Sleep = Alarm;

    fn now(&self) -> Duration {
        self.0.now.get()
    }

    fn checked_add(&self, at: Duration, by: Duration) -> Option<Duration> {
        at.checked_add(by)
    }

    fn sleep_until(&self, deadline: Duration) -> Alarm {
        self.0.alarms.set(self.0.alarms.get() + 1);
        Alarm {
            clock: self.clone(),
            deadline,
        }
    }

    fn timer_granularity(&self) -> Duration {
        Duration::ZERO
    }
}

#[derive(Numbered)]
struct Connection;

impl NodeKind for Connection {
    type Children = List![SlotVec<u32, Path>];
    type Start = Rc<Input>;
    type Request = u32;
    type Handler = AddPath;
}

#[derive(Numbered)]
struct Path;
impl NodeKind for Path {
    type Children = List![];
}

struct AddPath;
#[export_needs]
impl HandleRequest<Connection, ()> for AddPath {
    type Needs = List![];

    fn handle<P: HandlerFor<Connection, Self, ()>>(mut edit: Edit<'_, Connection, P>, key: u32) {
        edit.add::<Path, _>(key, ()).unwrap();
    }

    fn undelivered<R: NodeKind>(_: NodeRequest<R, Connection>, _: UndeliveredReason) {}
}

#[derive(Numbered)]
struct PathMark;

#[export_needs]
impl<L: PartList<L>> Build<Transport, L, Path> for PathMark {
    fn build<P: Pos>(_: &mut (), _: &(), _: &ArgsOf<L>, _: View<'_, Self::BuildNeeds, P>) -> Self {
        Self
    }
}

#[export_needs]
impl<L: PartList<L>> Component<Transport, L, Path> for PathMark {}

#[derive(Numbered)]
struct Transport;
part! {
    impl<L> Part<L> for Transport {
        type Args = ();
        components [Connection: [Ingress], Path: [PathMark]];
        calls [Connection: [Receive, Expire]];
        reactions [Connection: [Check => CheckReceipt]];
    }
}

#[derive(Debug, PartialEq, Eq)]
struct OverLimit;

#[derive(Debug, PartialEq, Eq)]
enum Receipt {
    Pending,
    Acknowledged,
    Rejected(OverLimit),
}

#[derive(Numbered)]
struct Ingress {
    timer: Timer,
    checked: bool,
    earlier_acks: usize,
    answers: Vec<Source>,
    limit: usize,
    receipt: Receipt,
    starts: usize,
    expirations: usize,
}

#[export_needs]
impl<L: PartList<L>> Build<Transport, L, Connection> for Ingress {
    fn build<P: Pos>(
        _: &mut Rc<Input>,
        _: &(),
        _: &ArgsOf<L>,
        _: View<'_, Self::BuildNeeds, P>,
    ) -> Self {
        Self {
            timer: Timer::Idle,
            checked: false,
            earlier_acks: 0,
            answers: Vec::new(),
            limit: 8,
            receipt: Receipt::Pending,
            starts: 0,
            expirations: 0,
        }
    }
}

#[export_needs]
impl<L: PartList<L>> Component<Transport, L, Connection> for Ingress {}

// The packet goes to the responder and back without entering the tree.
enum Packet {
    Unanswered(Rc<()>, std::marker::PhantomPinned),
    Unclaimed(Box<[u8]>),
    AskLimit(Box<[u8]>),
    Limit(Box<[u8]>, usize),
    Request(Box<[u8]>, usize),
    Answer(Box<[u8]>, Result<(), OverLimit>),
}

enum Timer {
    Idle,
    Due,
    Answered,
}

#[derive(Numbered)]
struct Check;

impl ReactionPoint for Check {
    type Payload<'a> = ();
    type Timing = Deferred;
}

struct CheckReceipt;
#[export_needs]
impl Reaction<Check> for CheckReceipt {
    type Needs = Mut<Ingress>;
    fn run<P: Pos>(state: View<'_, Self::Needs, P>, _: ()) {
        assert_ne!(state.receipt, Receipt::Pending);
        assert_eq!(state.expirations, 0);
        assert!(!state.checked);
        state.checked = true;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Source {
    Composition,
    Owner,
}

type ReceivePosition = CallPosition<Running, Connection, Receive>;
type ExpirePosition = CallPosition<Running, Connection, Expire>;
type ReceiveView<'v> = CallView<'v, Running, Connection, Receive, ReceivePosition>;
type ExpireView<'v> = CallView<'v, Running, Connection, Expire, ExpirePosition>;

enum Work<'s, 'v: 's> {
    Receive {
        view: &'s mut ReceiveView<'v>,
        exchange: &'s mut Option<Packet>,
    },
    Expire(&'s mut ExpireView<'v>),
}

struct Protocol;

impl<Q: Composition> CallService<Q> for Protocol {
    type Work<'s, 'v: 's> = Work<'s, 'v>;

    fn respond<'s, 'v: 's>(work: Self::Work<'s, 'v>) {
        work.complete(&mut Local::default(), Source::Composition);
    }
}

impl Work<'_, '_> {
    fn complete(self, application: &mut impl Consume, source: Source) {
        match self {
            Work::Receive { view, exchange } => {
                let list_pat![state, _] = view;
                assert_eq!(state.earlier_acks, 1);
                assert!(!state.checked);
                state.answers.push(source);
                *exchange = Some(match exchange.take().unwrap() {
                    Packet::AskLimit(bytes) => Packet::Limit(bytes, state.limit),
                    Packet::Request(bytes, limit) => {
                        let result = application.stream(&bytes, limit);
                        Packet::Answer(bytes, result)
                    }
                    _ => panic!("no receive request"),
                });
            }
            Work::Expire(list_pat![_, state, paths]) => {
                // This argument needs the exact keyed position. An arbitrary
                // Pos would only guarantee a collection of members.
                let keyed: &KeyedView<'_, u32, &PathMark> = paths;
                assert!(keyed.get(&7).is_some());
                assert!(state.checked);
                assert!(matches!(state.timer, Timer::Due));
                state.answers.push(source);
                state.timer = Timer::Answered;
            }
        }
    }
}

// Suspend once without waking. The driver must resume this call in place.
async fn wait_for_answer() {
    let mut suspend = true;
    poll_fn(|_| {
        if std::mem::take(&mut suspend) {
            Poll::Pending
        } else {
            Poll::Ready(())
        }
    })
    .await;
}

#[export_needs]
impl<Q: Composition<Service = Protocol>> CallKind<Q, Connection> for Receive {
    type Needs = List![Mut<Ingress>, Defer<Check>];
    type Exchange = Packet;
    type Plan = Declared<Self>;
    type Op = Self;
    type Work = Self;
    fn start(input: &mut Rc<Input>) -> Self {
        Self::new(Rc::clone(input))
    }
}

impl CallWork<Running, Connection, Receive, ReceivePosition> for Receive {
    fn work<'s, 'v: 's>(
        view: &'s mut ReceiveView<'v>,
        exchange: &'s mut Option<Packet>,
    ) -> Option<Work<'s, 'v>> {
        match exchange.as_ref()? {
            Packet::AskLimit(_) | Packet::Request(..) => Some(Work::Receive { view, exchange }),
            Packet::Unclaimed(_) => None,
            Packet::Unanswered(probe, _) => {
                assert_eq!(Rc::strong_count(probe), 2);
                None
            }
            _ => panic!("a reply must be taken before waiting"),
        }
    }
}

#[call]
async fn receive<W: CallFamily<C = Receive, K = Connection, Q: Composition<Service = Protocol>>>(
    host: &mut impl LentAccess<Family = W>,
    input: Rc<Input>,
) {
    host.with(|mut view| {
        let list_pat![state, _] = view.needs();
        state.starts += 1;
        // No responder has been chosen yet. Recover the unhandled input
        // before the first real wait, without asking for another wake.
        *view.exchange() = Some(Packet::Unanswered(
            input.probe.clone(),
            std::marker::PhantomPinned,
        ));
    });
    wait_for_answer().await;
    host.with(|mut view| {
        let Some(Packet::Unanswered(probe, _)) = view.exchange().take() else {
            panic!("the call must get its unanswered input back");
        };
        assert!(Rc::ptr_eq(&probe, &input.probe));
    });
    let bytes = poll_fn(|cx| {
        if let Some(bytes) = input.payload.take() {
            return Poll::Ready(bytes);
        }
        input.waiter.set(Some(cx.waker().clone()));
        Poll::Pending
    })
    .await;

    let allocation = bytes.as_ptr();
    host.with(|mut view| {
        assert!(view.exchange().is_none());
        let list_pat![state, check] = view.needs();
        state.earlier_acks += 1;
        check.defer();
        *view.exchange() = Some(Packet::Unclaimed(bytes));
        input.wake_timer.take().unwrap().wake();
    });
    wait_for_answer().await;
    host.with(|mut view| {
        let Some(Packet::Unclaimed(bytes)) = view.exchange().take() else {
            panic!("the unclaimed packet must still be available");
        };
        assert_eq!(allocation, bytes.as_ptr());
        let list_pat![state, _] = view.needs();
        assert!(!state.checked);
        assert_eq!(state.expirations, 0);
        assert!(state.answers.is_empty());
        *view.exchange() = Some(Packet::AskLimit(bytes));
    });
    wait_for_answer().await;
    host.with(|mut view| {
        let Some(Packet::Limit(bytes, limit)) = view.exchange().take() else {
            panic!("missing first answer");
        };
        let list_pat![state, _] = view.needs();
        assert!(!state.checked);
        assert_eq!(state.expirations, 0);
        *view.exchange() = Some(Packet::Request(bytes, limit));
    });
    wait_for_answer().await;
    host.with(|mut view| {
        let Some(Packet::Answer(bytes, result)) = view.exchange().take() else {
            panic!("missing second answer");
        };
        assert_eq!(allocation, bytes.as_ptr());
        let list_pat![state, _] = view.needs();
        assert!(!state.checked);
        assert_eq!(state.expirations, 0);
        state.receipt = match result {
            Ok(()) => Receipt::Acknowledged,
            Err(error) => Receipt::Rejected(error),
        };
        // Returning is terminal even if a value remains in this loan.
        *view.exchange() = Some(Packet::Unanswered(
            input.probe.clone(),
            std::marker::PhantomPinned,
        ));
        assert_eq!(Rc::strong_count(&input.probe), 2);
    });
}

const DEADLINE: Duration = Duration::from_secs(1);

#[export_needs]
impl<Q: Composition<Service = Protocol>> CallKind<Q, Connection> for Expire {
    type Needs = List![Clock<Manual>, Mut<Ingress>, Under<Ingress, Ref<PathMark>>];
    type Plan = Declared<Self>;
    type Op = Self;
    type Work = Self;
    fn start(_: &mut Rc<Input>) -> Self {
        Self::new()
    }
}

impl CallWork<Running, Connection, Expire, ExpirePosition> for Expire {
    fn work<'s, 'v: 's>(
        view: &'s mut ExpireView<'v>,
        _: &'s mut Option<<Expire as CallKind<Running, Connection>>::Exchange>,
    ) -> Option<Work<'s, 'v>> {
        let list_pat![_, state, _] = &*view;
        matches!(state.timer, Timer::Due).then_some(Work::Expire(view))
    }
}

#[call]
async fn expire<W: CallFamily<C = Expire, K = Connection, Q: Composition<Service = Protocol>>>(
    host: &mut impl LentAccess<Family = W>,
) {
    let alarm = host.with(|mut view| {
        let list_pat![clock, _, _] = view.needs();
        clock.sleep_until(DEADLINE)
    });
    alarm.await;
    host.with(|mut view| {
        let list_pat![_, ingress, _] = view.needs();
        assert!(ingress.checked);
        ingress.timer = Timer::Due;
    });
    wait_for_answer().await;
    host.with(|mut view| {
        let list_pat![_, ingress, _] = view.needs();
        assert!(matches!(ingress.timer, Timer::Answered));
        ingress.timer = Timer::Idle;
        ingress.expirations += 1;
    });
}

struct Running;
composition! {
    impl for Running: Connection, Manual, ();
    parts [Transport];
    views {
        ConnectionView for Connection;
        PathView for Path under Connection key u32;
    }
    handlers [Connection: AddPath];
    budget [nitori_driver::driver::ItemLimit<2>]
    service [Protocol]
}

#[derive(Default)]
struct Task(AtomicUsize);

impl Wake for Task {
    fn wake(self: Arc<Self>) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }
}

struct Owner<A> {
    application: A,
}

trait Consume {
    fn stream(&mut self, bytes: &[u8], limit: usize) -> Result<(), OverLimit>;
}

#[derive(Default)]
struct Local(Vec<u8>);

impl Consume for Local {
    fn stream(&mut self, bytes: &[u8], limit: usize) -> Result<(), OverLimit> {
        if bytes.len() > limit {
            return Err(OverLimit);
        }
        self.0.extend_from_slice(bytes);
        Ok(())
    }
}

impl<A: Consume> Respond<Running> for Owner<A> {
    fn answer<'s, 'v: 's>(&mut self, job: ServiceWork<'s, 'v, Running>) {
        job.complete(&mut self.application, Source::Owner);
    }
}

fn run<A: Consume>(choose: impl FnOnce() -> A, bytes: &[u8], expected: Receipt) -> A {
    run_with(bytes, expected, Source::Owner, |core, cx| {
        let mut owner = Owner {
            application: choose(),
        };
        assert!(core.poll_with(cx, &mut owner).is_pending());
        owner.application
    })
}

fn run_with<A>(
    bytes: &[u8],
    expected: Receipt,
    source: Source,
    poll: impl FnOnce(&mut Driver<Running>, &mut Context<'_>) -> A,
) -> A {
    let input = Rc::<Input>::default();
    let clock = Manual::default();
    let mut core = Driver::<Running>::new(clock.clone(), input.clone(), list![()], ());
    core.operate(&KeyAddress::here(), |view| {
        view.requests.push(NodeRequest::new(KeyAddress::here(), 7));
    })
    .unwrap()
    .unwrap();
    let task = Arc::<Task>::default();
    let waker = Waker::from(task.clone());
    let mut cx = Context::from_waker(&waker);
    assert!(Pin::new(&mut core).poll(&mut cx).is_pending());
    assert_eq!(Rc::strong_count(&input.probe), 1);
    let receive = input.waiter.take().unwrap();
    input.wake_timer.set(Some(clock.0.waiter.take().unwrap()));
    core.lend::<Connection, Ref<Ingress>, _>(&KeyAddress::here(), |state| {
        assert_eq!(state.starts, 1);
        assert!(state.answers.is_empty());
        assert!(matches!(state.timer, Timer::Idle));
    })
    .unwrap()
    .unwrap();
    input.payload.set(Some(bytes.into()));
    clock.0.now.set(DEADLINE);
    receive.wake();
    let result = poll(&mut core, &mut cx);
    assert_eq!(Rc::strong_count(&input.probe), 1);
    assert_eq!(clock.0.alarms.get(), 1);
    core.lend::<Connection, Ref<Ingress>, _>(&KeyAddress::here(), |state| {
        assert_eq!(state.receipt, expected);
        assert_eq!(state.earlier_acks, 1);
        assert_eq!(state.starts, 1);
        assert_eq!(state.expirations, 1);
        assert_eq!(state.answers, [source; 3]);
        assert!(state.checked);
        assert!(matches!(state.timer, Timer::Idle));
    })
    .unwrap()
    .unwrap();
    result
}

#[test]
fn ordinary_poll_answers_each_call_with_the_composition_service() {
    run_with(
        b"abc",
        Receipt::Acknowledged,
        Source::Composition,
        |core, cx| {
            assert!(Pin::new(core).poll(cx).is_pending());
        },
    );
}

#[test]
fn later_owner_can_answer_with_a_concrete_implementation() {
    assert_eq!(run(Local::default, b"abc", Receipt::Acknowledged).0, b"abc");
}
#[test]
fn rejected_input_is_not_acknowledged() {
    assert!(
        run(
            Local::default,
            b"too many bytes",
            Receipt::Rejected(OverLimit)
        )
        .0
        .is_empty()
    );
}

#[test]
fn the_application_can_even_borrow_from_the_successor() {
    struct Counter<'a>(&'a mut usize);
    impl Consume for Counter<'_> {
        fn stream(&mut self, bytes: &[u8], _: usize) -> Result<(), OverLimit> {
            *self.0 += bytes.len();
            Ok(())
        }
    }

    let mut received = 0;
    run(|| Counter(&mut received), b"late", Receipt::Acknowledged);
    assert_eq!(received, 4);
}
