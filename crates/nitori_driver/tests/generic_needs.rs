//! Generic declarations use their instantiated context types in tree loans.
#![feature(impl_trait_in_assoc_type)]
#![allow(dead_code, reason = "the test exercises selected generated views")]

use core::{
    future::Future,
    pin::Pin,
    task::{Context, Waker},
    time::Duration,
};

use nitori_call::{LentAccess, call};
use nitori_driver::{
    __private::calls::StillClock,
    call::{CallFamily, CallKind, ClockOf, Composition, Declared, LoanNeeds, PriorityOf, RootOf},
    component::{ArgsOf, Build, Component, ComponentView, Part, PartList},
    composition,
    driver::{Driver, Edit, HandlerFor, ViewField, child_key_step},
    export_needs,
    id::Numbered,
    need::{
        At, Clock, Members, Mut, OwnAddress, OwnKey, Pos, Ref, SequentialNeeds, Under, View,
        WakerOf, Wakes,
    },
    nitori_hetero::{List, list, list_pat},
    part,
    request::{HandleRequest, NodeRequest, UndeliveredReason},
    structure::{KeyAddress, NodeKind, SlotVec},
};

#[derive(Numbered)]
struct Root;

impl NodeKind for Root {
    type Children = List![SlotVec<u32, Leaf>];
    type Request = Request;
    type Handler = HandleRoot;
}

#[derive(Numbered)]
struct Leaf;

impl NodeKind for Leaf {
    type Children = List![];
    type Start = u32;
}

enum Request {
    AddLeaf(u32, u32),
    WakeRoot,
}

struct HandleRoot;

#[export_needs]
impl<Pr: From<u8> + 'static> HandleRequest<Root, Pr> for HandleRoot {
    type Needs = List![Wakes<Pr>, WakerOf<WakeCount>];

    fn handle<P: HandlerFor<Root, Self, Pr>>(mut edit: Edit<'_, Root, P>, request: Request) {
        match request {
            Request::AddLeaf(key, value) => edit.add::<Leaf, _>(key, value).unwrap(),
            Request::WakeRoot => {
                edit.lend(|list_pat![wakes, waker]| wakes.wake(&waker, 7_u8.into()))
            }
        }
    }

    fn undelivered<R: NodeKind>(_: NodeRequest<R, Root>, _: UndeliveredReason) {}
}

#[derive(Numbered)]
struct Fields;

part! {
    impl<L> Part<L> for Fields {
        type Args = ();
        components [Root: [WakeCount], Leaf: [LeafValue]];
        calls [Leaf: [ReadLoan]];
    }
}

#[derive(Numbered)]
struct WakeCount(u32);

#[export_needs]
impl<L: PartList<L>> Build<Fields, L, Root> for WakeCount {
    fn build<P: Pos>(_: &mut (), _: &(), _: &ArgsOf<L>, _: View<'_, Self::BuildNeeds, P>) -> Self {
        Self(0)
    }
}

#[export_needs]
impl<L: PartList<L>> Component<Fields, L, Root> for WakeCount {
    fn wake<P: Pos>(view: ComponentView<'_, Self, Self::Needs, P>) {
        view.state.0 += 1;
    }
}

#[derive(Numbered)]
struct LeafValue(u32);

#[export_needs]
impl<L: PartList<L>> Build<Fields, L, Leaf> for LeafValue {
    fn build<P: Pos>(
        start: &mut u32,
        _: &(),
        _: &ArgsOf<L>,
        _: View<'_, Self::BuildNeeds, P>,
    ) -> Self {
        Self(*start)
    }
}

#[export_needs]
impl<L: PartList<L>> Component<Fields, L, Leaf> for LeafValue {}

trait LeafLoans:
    Composition<
        Root = Root,
        Clock: nitori_clock::MonotonicClock<Instant = Duration>,
        Priority: From<u8>,
    >
{
    type Key: Copy + Into<u32> + 'static;
}

type KeyOf<Q> = <Q as LeafLoans>::Key;

#[export_needs]
impl<Q: LeafLoans, K: NodeKind> CallKind<Q, K> for ReadLoan {
    type Needs = SequentialNeeds<
        List![
            Under<LeafValue, List![Ref<LeafValue>, OwnKey<KeyOf<Q>>, Clock<ClockOf<Q>>, Wakes<PriorityOf<Q>>]>,
            At<LeafValue, List![Mut<LeafValue>, OwnKey<KeyOf<Q>>, Clock<ClockOf<Q>>, Wakes<PriorityOf<Q>>]>,
            List![OwnAddress<KeyAddress<RootOf<Q>, K>>, OwnKey<KeyOf<Q>>, WakerOf<WakeCount>, Wakes<PriorityOf<Q>>],
        ],
    >;
    type Plan = Declared<Self>;
    type Op = Self;

    fn start(_: &mut K::Start) -> Self {
        Self::new()
    }
}

#[call]
async fn read_loan<W: CallFamily<C = ReadLoan, Q: LeafLoans>>(
    host: &mut impl LentAccess<Family = W>,
) {
    host.with(|mut view| {
        let sequence = view.needs().reborrow();
        let ((initial, key, now), sequence) = sequence.next(|members| {
            let (_, list_pat![value, key, clock, _wakes]) = members.iter().next().unwrap();
            (value.0, Into::<u32>::into(*key), clock.now())
        });
        let ((), sequence) = sequence.next(|list_pat![value, selected_key, clock, _wakes]| {
            assert_eq!((Into::<u32>::into(selected_key), clock.now()), (key, now));
            value.0 = initial + key;
        });
        let _ = sequence.next(|list_pat![address, own_key, waker, wakes]| {
            let expected = KeyAddress::<Root, Root>::child::<Leaf, _>(own_key.into());
            assert!(address.route() == expected.route());
            assert_eq!(now, Duration::ZERO);
            wakes.wake(&waker, 9_u8.into());
        });
    });
}

struct Q;

impl LeafLoans for Q {
    type Key = u32;
}

composition! {
    impl for Q: Root, StillClock, u8;
    parts [Fields];
    views {
        RootView for Root;
        LeafView for Leaf under Root key u32;
    }
    handlers [Root: HandleRoot];
    locators { [LeafValue] on [Leaf] => |_root, from| {
        let leaf = child_key_step::<Root, Leaf, _>(from).unwrap();
        KeyAddress::<Root, Root>::child::<Leaf, _>(*leaf.key)
    }; }
}

fn dispatch(driver: &mut Driver<Q>, request: Request) {
    driver
        .operate(&KeyAddress::here(), |view| {
            view.requests
                .push(NodeRequest::new(KeyAddress::here(), request));
        })
        .unwrap()
        .unwrap();
}

fn poll(driver: &mut Driver<Q>) {
    assert!(
        Pin::new(driver)
            .poll(&mut Context::from_waker(Waker::noop()))
            .is_pending()
    );
}

fn wake_count(driver: &mut Driver<Q>) -> u32 {
    driver
        .operate(&KeyAddress::here(), |view| {
            ViewField::<WakeCount>::field(&view).0
        })
        .unwrap()
        .unwrap()
}

#[test]
fn a_generic_call_lends_its_context_in_under_at_and_sequential_needs() {
    let mut driver = Driver::<Q>::new(StillClock, (), list![()], 0);
    dispatch(&mut driver, Request::AddLeaf(17, 24));
    poll(&mut driver);

    let leaf = KeyAddress::<Root, Root>::child::<Leaf, _>(17);
    assert_eq!(
        driver.operate(&leaf, |view| ViewField::<LeafValue>::field(&view).0),
        Ok(Some(41)),
    );
    assert_eq!(wake_count(&mut driver), 1);
}

#[test]
fn the_handler_lends_its_generic_priority_to_the_wake_box() {
    let mut driver = Driver::<Q>::new(StillClock, (), list![()], 0);
    dispatch(&mut driver, Request::WakeRoot);
    poll(&mut driver);
    assert_eq!(wake_count(&mut driver), 1);
}
