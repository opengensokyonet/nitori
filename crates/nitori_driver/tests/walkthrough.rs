//! A walk through the driver: a connection (the root) with streams by
//! number below it, two parts, one call, one request handler, the
//! lifecycle reactions, the external operations, the end and the drop.
//! Every step notes itself in one log, and the test compares the order.
#![feature(impl_trait_in_assoc_type)]
#![allow(
    dead_code,
    reason = "the generated views expose more fields than the walk uses"
)]

use std::{
    cell::RefCell,
    future::{Future, poll_fn},
    pin::Pin,
    task::{Context, Poll, Waker},
    time::Duration,
};

use nitori_call::{LentAccess, call};
use nitori_driver::{
    call::{BindLoan, CallFamily, CallKind, Composition, LoanHost, LoanNeeds},
    component::{ArgsOf, Build, Component, EndCause, FindArgs, Part, PartList, part_args},
    composition,
    driver::{Driver, Edit, HandlerFor, OperateError, ViewField},
    export_needs,
    id::Numbered,
    need::{At, FromPart, Mut, OwnKey, Pos, Ref, Requests, SequentialNeeds, View},
    nitori_hetero::{List, list, list::List0, list_pat},
    part,
    react::{NodeEnding, NodeStarted, Reaction},
    request::{HandleRequest, NodeRequest, UndeliveredReason},
    structure::{KeyAddress, NodeKind, SlotVec},
};

// ------------------------------------------------------------------ log

std::thread_local! {
    static LOG: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static CALL_WAKER: RefCell<Option<Waker>> = const { RefCell::new(None) };
}
fn note(line: impl Into<String>) {
    LOG.with(|l| l.borrow_mut().push(line.into()));
}
fn notes() -> Vec<String> {
    LOG.with(|l| std::mem::take(&mut *l.borrow_mut()))
}

// ------------------------------------------------------------------ clock and priority

/// A clock that stands still.
#[derive(Clone)]
struct Still;
impl nitori_clock::MonotonicClock for Still {
    type Instant = Duration;
    type Sleep = std::future::Pending<()>;
    fn now(&self) -> Duration {
        Duration::ZERO
    }
    fn checked_add(&self, at: Duration, by: Duration) -> Option<Duration> {
        at.checked_add(by)
    }
    fn sleep_until(&self, _: Duration) -> Self::Sleep {
        std::future::pending()
    }
    fn timer_granularity(&self) -> Duration {
        Duration::ZERO
    }
}

/// The priorities, the highest handled first.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Level {
    Low,
    Mid,
    High,
}

// ------------------------------------------------------------------ structure

/// The root: streams by number; it is asked to open one or to close.
#[derive(Numbered)]
struct Conn;
impl NodeKind for Conn {
    type Children = List![SlotVec<u32, Stream>];
    type Request = ConnAsk;
    type Handler = ConnHandler;
}
/// A stream, added with the credit it starts with.
#[derive(Numbered)]
struct Stream;
impl NodeKind for Stream {
    type Children = List![];
    type Start = u32;
}

#[derive(Debug)]
enum ConnAsk {
    Open(u32),
    Close,
}

// ------------------------------------------------------------------ parts

/// The connection's own part: the hub, the opener call, the streams' flow.
#[derive(Numbered)]
struct Core;
struct CoreArgs;
part! {
    impl<L> Part<L> for Core {
        type Args = CoreArgs;
        components [Conn: [Hub], Stream: [Flow]];
        calls [Conn: [Opener]];
        reactions [Conn: [NodeStarted<Conn> => ConnStarted, NodeEnding<Stream> => StreamEnding]];
    }
}

/// A second part: it counts the streams and gives them a limit.
#[derive(Numbered)]
struct Audit;
struct AuditArgs {
    limit: u32,
}
part! {
    impl<L> Part<L> for Audit where L: 'static {
        type Args = AuditArgs;
        components [Conn: [Tally]];
        reactions [Conn: [NodeStarted<Stream> => CountStream]];
    }
}

// ------------------------------------------------------------------ components

/// The connection's hub: how many streams it asked for.
#[derive(Debug, Numbered)]
struct Hub {
    asked: u32,
    ended: u32,
}
#[export_needs]
impl<L: PartList<L>> Build<Core, L, Conn> for Hub {
    fn build<P: Pos>(
        _: &mut (),
        _: &CoreArgs,
        _: &ArgsOf<L>,
        _: View<'_, Self::BuildNeeds, P>,
    ) -> Self {
        note("build hub");
        Hub { asked: 0, ended: 0 }
    }
}
#[export_needs]
impl<L: PartList<L>> Component<Core, L, Conn> for Hub {
    type Needs = Ref<Self>;
    fn end<P: Pos>(view: View<'_, Self::Needs, P>, cause: EndCause<'_, ()>) {
        note(format!("end hub {cause:?} ended={}", view.ended));
    }
}

/// The audit's tally of the streams.
#[derive(Debug, Numbered)]
struct Tally {
    started: u32,
    flow_wakes: u32,
}
#[export_needs]
impl<L: PartList<L> + 'static> Build<Audit, L, Conn> for Tally {
    fn build<P: Pos>(
        _: &mut (),
        _: &AuditArgs,
        _: &ArgsOf<L>,
        _: View<'_, Self::BuildNeeds, P>,
    ) -> Self {
        note("build tally");
        Tally {
            started: 0,
            flow_wakes: 0,
        }
    }
}
#[export_needs]
impl<L: PartList<L> + 'static> Component<Audit, L, Conn> for Tally {}

/// A stream's flow: its number, its credit and the audit's limit.
#[derive(Debug, Numbered)]
struct Flow {
    id: u32,
    credit: u32,
    limit: u32,
}
#[export_needs]
impl<L> Build<Core, L, Stream> for Flow
where
    L: PartList<L> + FindArgs<Audit, L> + 'static,
{
    type BuildNeeds = List![OwnKey<u32>, FromPart<Core, Ref<Hub>>];
    fn build<P: Pos>(
        credit: &mut u32,
        _: &CoreArgs,
        args: &ArgsOf<L>,
        view: View<'_, Self::BuildNeeds, P>,
    ) -> Self {
        let list_pat![id, hub] = view;
        assert_eq!(hub.asked, 2);
        let limit = part_args::<Audit, L>(args).map_or(0, |a| a.limit);
        note(format!("build flow {id} credit={credit} limit={limit}"));
        Flow {
            id,
            credit: *credit,
            limit,
        }
    }
}
#[export_needs]
impl<L> Component<Core, L, Stream> for Flow
where
    L: PartList<L> + FindArgs<Audit, L> + 'static,
{
    type Needs = List![Mut<Self>, At<Hub, Mut<Tally>>];
    fn wake<P: Pos>(list_pat![state, tally]: View<'_, Self::Needs, P>) {
        state.credit = (state.credit + 1).min(state.limit);
        tally.flow_wakes += 1;
        note(format!("wake flow {} credit={}", state.id, state.credit));
    }
    fn end<P: Pos>(view: View<'_, Self::Needs, P>, cause: EndCause<'_, ()>) {
        let list_pat![state, _tally] = view;
        note(format!("end flow {} {cause:?}", state.id));
    }
}

// ------------------------------------------------------------------ reactions

/// The core, at the connection, to the connection added.
struct ConnStarted;
#[export_needs]
impl Reaction<NodeStarted<Conn>> for ConnStarted {
    type Needs = Ref<Hub>;
    fn run<P: Pos>(hub: View<'_, Self::Needs, P>, _: ()) {
        note(format!("started conn asked={}", hub.asked));
    }
}
/// The audit, at the connection, to a stream added.
struct CountStream;
#[export_needs]
impl Reaction<NodeStarted<Stream>> for CountStream {
    type Needs = List![Mut<Tally>, OwnKey<u32>];
    fn run<P: Pos>(list_pat![tally, key]: View<'_, Self::Needs, P>, _: ()) {
        tally.started += 1;
        note(format!("started stream {key} tally={}", tally.started));
    }
}
/// The core, at the connection, to a stream ending.
struct StreamEnding;
#[export_needs]
impl Reaction<NodeEnding<Stream>> for StreamEnding {
    type Needs = List![OwnKey<u32>, Mut<Hub>];
    fn run<P: Pos>(list_pat![key, hub]: View<'_, Self::Needs, P>, _: ()) {
        hub.ended += 1;
        note(format!("ending stream {key}"));
    }
}

// ------------------------------------------------------------------ request handler

/// The connection's handler: open a stream, or close.
struct ConnHandler;
#[export_needs]
impl HandleRequest<Conn, Level> for ConnHandler {
    type Needs = List![Ref<Hub>];
    fn handle<P: HandlerFor<Conn, Self, Level>>(mut edit: Edit<'_, Conn, P>, ask: ConnAsk) {
        let asked = edit.lend(|list_pat![hub]| hub.asked);
        note(format!("handle {ask:?} asked={asked}"));
        match ask {
            ConnAsk::Open(id) => {
                let added = edit.add_at::<Stream, _>(id, 10 * id, Level::Mid);
                note(format!("added stream {id}: {added:?}"));
            }
            ConnAsk::Close => edit.end_self(()),
        }
    }

    fn undelivered<R: NodeKind>(
        NodeRequest { request, .. }: NodeRequest<R, Conn>,
        reason: UndeliveredReason,
    ) {
        note(format!("undelivered {request:?}: {reason:?}"));
    }
}

// ------------------------------------------------------------------ call

/// The connection's call: it opens two streams, waits for them, hands out
/// its waker and, when woken, asks the connection to close.
#[export_needs]
impl<Q: Composition> CallKind<Q, Conn> for Opener {
    type Needs = List![Mut<Hub>, Requests<NodeRequest<Conn, Conn>>];
    type Plan = nitori_driver::call::Declared<Self>;
    type Op = Self;
    fn start(_: &mut ()) -> Self {
        Opener::new()
    }
}
#[call]
async fn opener<W: CallFamily<C = Opener, K = Conn, Q: Composition<Priority = Level>>>(
    host: &mut impl LentAccess<Family = W>,
) {
    let settle = host.with(|mut view| {
        let list_pat![hub, requests] = view.needs();
        hub.asked += 2;
        requests.push(NodeRequest::new(KeyAddress::here(), ConnAsk::Open(1)));
        requests.push(NodeRequest::new(KeyAddress::here(), ConnAsk::Open(2)));
        note("call: asked open 1, 2; settle at High");
        view.settle(Level::High)
    });
    settle.await;
    host.with(|mut view| {
        note("call: settled");
        view.set_wake_priority(Level::Low);
    });
    // Hand out the standard waker, as a call waiting on IO would, and
    // wait once.
    poll_fn(|cx| {
        CALL_WAKER.with(|w| *w.borrow_mut() = Some(cx.waker().clone()));
        Poll::Ready(())
    })
    .await;
    let mut first = true;
    poll_fn(|_| {
        if std::mem::take(&mut first) {
            Poll::Pending
        } else {
            Poll::Ready(())
        }
    })
    .await;
    host.with(|mut view| {
        let list_pat![_, requests] = view.needs();
        note("call: woken; ask close");
        requests.push(NodeRequest::new(KeyAddress::here(), ConnAsk::Close));
    });
    note("call: returns");
}

// ------------------------------------------------------------------ declarations

/// The composition.
struct Walk;
composition! {
    impl for Walk: Conn, Still, Level;
    parts [Core, Audit];
    views {
        ConnView for Conn;
        StreamView for Stream under Conn key u32;
    }
    handlers [Conn: ConnHandler];
    locators { [Hub] on [Conn] => |_root, _from| KeyAddress::here(); }
    scoped {
        stream_state [StreamState] on [Stream] needs [List![Mut<Flow>, Ref<Tally>, OwnKey<u32>]];
        empty_stream_needs [EmptyStreamNeeds] on [Stream] needs [List![]];
        tally [ReadTallyBatch] on [Conn]
            needs [SequentialNeeds<List![Ref<Tally>, Requests<NodeRequest<Conn, Conn>>]>];
    }
}

// ------------------------------------------------------------------ the walk

fn take_flow(view: StreamView<'_>) -> &mut Flow {
    ViewField::<Flow>::into_field(view)
}

fn take_tally(view: StreamView<'_>) -> &Tally {
    ViewField::<Tally>::into_field(view)
}

fn stream(id: u32) -> KeyAddress<Conn, Stream> {
    KeyAddress::<Conn, Conn>::child::<Stream, _>(id)
}

fn poll(driver: &mut Driver<Walk>) -> Poll<()> {
    Pin::new(driver).poll(&mut Context::from_waker(Waker::noop()))
}

fn new_driver() -> Driver<Walk> {
    Driver::<Walk>::new(
        Still,
        (),
        list![CoreArgs, AuditArgs { limit: 25 }],
        Level::Low,
    )
}

#[test]
fn walk() {
    // 1. The root is built and started.
    let mut driver = new_driver();
    let step1 = notes();
    println!("1 new: {step1:#?}");
    assert_eq!(step1, ["build hub", "build tally", "started conn asked=0"]);

    // 2. The first poll: the call runs, its requests add two streams,
    //    the settle wakes it at High, it hands out its waker and waits.
    assert_eq!(poll(&mut driver), Poll::Pending);
    let step2 = notes();
    println!("2 poll: {step2:#?}");
    assert_eq!(
        step2,
        [
            "call: asked open 1, 2; settle at High",
            "handle Open(1) asked=2",
            "build flow 1 credit=10 limit=25",
            "started stream 1 tally=1",
            "added stream 1: Ok(())",
            "handle Open(2) asked=2",
            "build flow 2 credit=20 limit=25",
            "started stream 2 tally=2",
            "added stream 2: Ok(())",
            "call: settled",
        ]
    );

    assert_eq!(
        driver.operate(&stream(2), |view| {
            let flow = take_flow(view);
            flow.credit += 1;
            flow.id
        }),
        Ok(Some(2))
    );
    assert_eq!(
        driver.operate(&stream(2), |view| take_tally(view).started),
        Ok(Some(2))
    );
    assert_eq!(
        driver
            .operate_named()
            .stream_state(&stream(2), |list_pat![flow, tally, key]| {
                assert_eq!(key, 2);
                (flow.id, flow.credit, tally.started)
            }),
        Ok(Some((2, 21, 2)))
    );

    // 3. From outside: the full view of stream 1 wakes its flow at Mid.
    let woke = driver.operate(&stream(1), |view| {
        view.wakes
            .wake(&ViewField::<Flow>::waker(&view), Level::Mid);
        note(format!(
            "operate: woke flow 1 at Mid, credit={}",
            ViewField::<Flow>::field(&view).credit
        ));
        ViewField::<Tally>::field(&view).started
    });
    assert_eq!(woke, Ok(Some(2)));
    // A stream that is not there lends nothing.
    assert_eq!(driver.operate(&stream(9), |_| ()), Ok(None));
    let step3 = notes();
    println!("3 operate: {step3:#?}");
    assert_eq!(step3, ["operate: woke flow 1 at Mid, credit=10"]);

    let started = driver
        .operate_named()
        .tally(&KeyAddress::here(), |sequence| {
            let (started, _) = sequence.next(|tally| tally.started);
            started
        });
    assert_eq!(started, Ok(Some(2)));

    // 4. One external batch reads the tally and puts requests in the box.
    let started = driver
        .operate_named()
        .tally(&KeyAddress::here(), |sequence| {
            let (started, sequence) = sequence.next(|tally| Some(tally.started));
            note(format!("batch: tally phase read {started:?}"));
            let ((), _) = sequence.next(|requests| {
                requests.push(NodeRequest::new(KeyAddress::here(), ConnAsk::Open(3)));
                requests.push(NodeRequest::new(KeyAddress::here(), ConnAsk::Open(1)));
                note("batch: requests phase put in Open(3), Open(1); returns");
            });
            started
        });
    assert_eq!(started, Ok(Some(Some(2))));
    let step4 = notes();
    println!("4 operate batch: {step4:#?}");
    assert_eq!(
        step4,
        [
            "batch: tally phase read Some(2)",
            "batch: requests phase put in Open(3), Open(1); returns",
            "handle Open(3) asked=2",
            "build flow 3 credit=30 limit=25",
            "started stream 3 tally=3",
            "added stream 3: Ok(())",
            "handle Open(1) asked=2",
            "added stream 1: Err(Occupied { source: OccupiedError })",
        ]
    );

    // 5. The call's waker, woken from outside at Low, and the flow at Mid:
    //    the flow runs first, then the call, which asks to close; the
    //    streams end before the root, and the driver is done.
    CALL_WAKER.with(|w| {
        w.borrow_mut()
            .take()
            .expect("the call handed out its waker")
            .wake()
    });
    assert_eq!(poll(&mut driver), Poll::Ready(()));
    let step5 = notes();
    println!("5 poll to the end: {step5:#?}");
    assert_eq!(
        step5,
        [
            "wake flow 1 credit=11",
            "call: woken; ask close",
            "call: returns",
            "handle Close asked=2",
            "ending stream 1",
            "end flow 1 Above",
            "ending stream 2",
            "end flow 2 Above",
            "ending stream 3",
            "end flow 3 Above",
            "end hub Reason(()) ended=3",
        ]
    );

    // 6. A done driver lends nothing and ends nothing when dropped.
    assert_eq!(
        driver.operate(&KeyAddress::here(), |_| ()),
        Err(OperateError::Ended)
    );
    drop(driver);
    assert_eq!(notes(), Vec::<String>::new());
}

#[test]
fn drop_ends_the_live_tree() {
    let mut driver = new_driver();
    assert_eq!(poll(&mut driver), Poll::Pending);
    notes();
    drop(driver);
    let dropped = notes();
    println!("drop: {dropped:#?}");
    assert_eq!(
        dropped,
        [
            "ending stream 1",
            "end flow 1 Dropped",
            "ending stream 2",
            "end flow 2 Dropped",
            "end hub Dropped ended=2",
        ]
    );
}

#[test]
fn a_panic_stops_the_driver() {
    let mut driver = new_driver();
    assert_eq!(poll(&mut driver), Poll::Pending);
    notes();
    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = driver.operate(&stream(1), |_| panic!("an operation panics"));
    }));
    assert!(caught.is_err());
    assert_eq!(
        driver.operate(&KeyAddress::here(), |_| ()),
        Err(OperateError::Panicked)
    );
    assert_eq!(poll(&mut driver), Poll::Ready(()));
    drop(driver);
    assert_eq!(notes(), Vec::<String>::new());
}

fn require_empty_binding<Q, K, P>()
where
    Q: Composition,
    K: NodeKind,
    P: BindLoan<Q, K, List0>,
{
}

#[test]
fn a_named_operation_lends_empty_needs_at_a_live_node() {
    require_empty_binding::<Walk, Stream, EmptyStreamNeeds>();
    let mut driver = new_driver();
    assert_eq!(poll(&mut driver), Poll::Pending);
    assert_eq!(
        driver
            .operate_named()
            .empty_stream_needs(&stream(1), |needs: List0| needs),
        Ok(Some(List0))
    );
    assert_eq!(
        driver
            .operate_named()
            .empty_stream_needs(&stream(9), |_| ()),
        Ok(None)
    );
}

struct ParametricPlan;

nitori_driver::__migration_bind_loan! {
    impl<Q: nitori_driver::call::Composition, K: nitori_driver::structure::NodeKind>
        for Q where K: 'static;
    [K] [ParametricPlan] [nitori_driver::nitori_hetero::list::List0]
    { |_root, _at, _context, f| { Some(f(nitori_driver::nitori_hetero::list::List0)) } }
}

#[test]
fn binding_propagates_the_generic_head() {
    use nitori_driver::driver::PlanDepth;

    require_empty_binding::<Walk, Conn, ParametricPlan>();
    assert_eq!(<ParametricPlan as PlanDepth<Walk, Conn>>::DEPTH, 0);
}
