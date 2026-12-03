//! Component operations lend state explicitly and release it before firing.
#![feature(impl_trait_in_assoc_type)]

use core::{
    future::Future,
    pin::Pin,
    task::{Context, Waker},
};

use nitori_driver::{
    __private::calls::StillClock,
    component::{ArgsOf, Build, Component, EndCause, Part, PartList},
    composition,
    driver::{Driver, Edit, HandlerFor, ViewField},
    export_needs,
    id::Numbered,
    need::{Fire, Mut, Pos, Ref, SequentialNeeds, View},
    nitori_hetero::{List, list, list_pat},
    part,
    react::{Reaction, ReactionPoint},
    request::{HandleRequest, NodeRequest, UndeliveredReason},
    structure::{KeyAddress, NodeKind, SlotVec},
};

#[derive(Numbered)]
struct Root;
impl NodeKind for Root {
    type Children = List![SlotVec<u32, Leaf>];
    type Request = LeafRequest;
    type Handler = ManageLeaf;
}

#[derive(Numbered)]
struct Leaf;
impl NodeKind for Leaf {
    type Children = List![];
}

const LEAF_KEY: u32 = 4;

enum LeafRequest {
    Add,
    End,
}

struct ManageLeaf;

#[export_needs]
impl HandleRequest<Root, ()> for ManageLeaf {
    type Needs = List![];

    fn handle<P: HandlerFor<Root, Self, ()>>(mut edit: Edit<'_, Root, P>, request: LeafRequest) {
        match request {
            LeafRequest::Add => edit.add::<Leaf, _>(LEAF_KEY, ()).unwrap(),
            LeafRequest::End => edit.end::<Leaf, _>(&LEAF_KEY, ()),
        }
    }

    fn undelivered<R: NodeKind>(_: NodeRequest<R, Root>, _: UndeliveredReason) {}
}

#[derive(Numbered)]
struct Counters;

part! {
    impl<L> Part<L> for Counters {
        type Args = ();
        components [Root: [Observations], Leaf: [Counter]];
        reactions [Root: [Changed => ObserveFromRoot], Leaf: [Changed => ObserveFromLeaf]];
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Change {
    Wake,
    End,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Observer {
    Root,
    Leaf,
}

#[derive(Default, Numbered)]
struct Observations(Vec<(Observer, Change, u8)>);

#[export_needs]
impl<L: PartList<L>> Build<Counters, L, Root> for Observations {
    fn build<P: Pos>(_: &mut (), _: &(), _: &ArgsOf<L>, _: View<'_, Self::BuildNeeds, P>) -> Self {
        Self::default()
    }
}

#[export_needs]
impl<L: PartList<L>> Component<Counters, L, Root> for Observations {}

#[derive(Numbered)]
struct Counter(u8);

#[export_needs]
impl<L: PartList<L>> Build<Counters, L, Leaf> for Counter {
    fn build<P: Pos>(_: &mut (), _: &(), _: &ArgsOf<L>, _: View<'_, Self::BuildNeeds, P>) -> Self {
        Self(10)
    }
}

#[export_needs]
impl<L: PartList<L>> Component<Counters, L, Leaf> for Counter {
    type Needs = SequentialNeeds<List![Mut<Self>, Fire<Changed>]>;

    fn wake<P: Pos>(view: View<'_, Self::Needs, P>) {
        let (value, next) = view.next(|counter| {
            counter.0 += 1;
            counter.0
        });
        next.next(|mut firing| firing.fire((Change::Wake, value)));
    }

    fn end<P: Pos>(view: View<'_, Self::Needs, P>, _: EndCause<'_, ()>) {
        let (value, next) = view.next(|counter| {
            counter.0 += 2;
            counter.0
        });
        next.next(|mut firing| firing.fire((Change::End, value)));
    }
}

#[derive(Numbered)]
struct Changed;

impl ReactionPoint for Changed {
    type Payload<'a> = (Change, u8);
}

struct ObserveFromRoot;

#[export_needs]
impl Reaction<Changed> for ObserveFromRoot {
    type Needs = List![Ref<Counter>, Mut<Observations>];

    fn run<P: Pos>(
        list_pat![counter, seen]: View<'_, Self::Needs, P>,
        (change, value): (Change, u8),
    ) {
        assert_eq!(counter.0, value);
        seen.0.push((Observer::Root, change, counter.0));
    }
}

struct ObserveFromLeaf;

#[export_needs]
impl Reaction<Changed> for ObserveFromLeaf {
    type Needs = List![Ref<Counter>, Mut<Observations>];

    fn run<P: Pos>(
        list_pat![counter, seen]: View<'_, Self::Needs, P>,
        (change, value): (Change, u8),
    ) {
        assert_eq!(counter.0, value);
        seen.0.push((Observer::Leaf, change, counter.0));
    }
}

struct Q;

composition! {
    impl for Q: Root, StillClock, ();
    parts [Counters];
    views {
        RootView for Root;
        LeafView for Leaf under Root key u32;
    }
    handlers [Root: ManageLeaf];
}

fn send(driver: &mut Driver<Q>, request: LeafRequest) {
    let at = KeyAddress::here();
    assert_eq!(
        driver.operate(&at, |view| view
            .requests
            .push(NodeRequest::new(at.clone(), request))),
        Ok(Some(())),
    );
}

fn observed(driver: &mut Driver<Q>) -> Vec<(Observer, Change, u8)> {
    driver
        .operate(&KeyAddress::here(), |view| {
            ViewField::<Observations>::field(&view).0.clone()
        })
        .unwrap()
        .unwrap()
}

#[test]
fn wake_releases_state_before_notifying_root_and_leaf() {
    let mut driver = Driver::<Q>::new(StillClock, (), list![()], ());
    send(&mut driver, LeafRequest::Add);
    let leaf = KeyAddress::child::<Leaf, _>(LEAF_KEY);
    assert_eq!(
        driver.operate(&leaf, |view| {
            view.wakes.wake(&ViewField::<Counter>::waker(&view), ())
        }),
        Ok(Some(())),
    );
    assert!(
        Pin::new(&mut driver)
            .poll(&mut Context::from_waker(Waker::noop()))
            .is_pending()
    );
    assert_eq!(
        observed(&mut driver),
        [
            (Observer::Root, Change::Wake, 11),
            (Observer::Leaf, Change::Wake, 11)
        ],
    );
}

#[test]
fn end_notifies_while_the_leaf_is_still_live() {
    let mut driver = Driver::<Q>::new(StillClock, (), list![()], ());
    send(&mut driver, LeafRequest::Add);
    send(&mut driver, LeafRequest::End);
    assert_eq!(
        observed(&mut driver),
        [
            (Observer::Root, Change::End, 12),
            (Observer::Leaf, Change::End, 12)
        ],
    );
    assert_eq!(
        driver.operate(&KeyAddress::child::<Leaf, _>(LEAF_KEY), |_| ()),
        Ok(None),
    );
}
