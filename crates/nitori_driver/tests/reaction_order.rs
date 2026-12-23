//! A single generic composition checks lifecycle, immediate and deferred points together.
#![feature(impl_trait_in_assoc_type)]

use core::marker::PhantomData;

use nitori_driver::{
    __private::calls::StillClock,
    component::{ArgsOf, Build, Component, Part, PartList},
    composition,
    driver::Driver,
    export_needs,
    id::Numbered,
    need::{Defer, Fire, Mut, Pos, Ref, View},
    nitori_hetero::{List, list, list_pat},
    part,
    react::{Deferred, NodeStarted, Reaction, ReactionPoint},
    structure::{KeyAddress, NodeKind},
};

#[derive(Numbered)]
struct Root;
impl NodeKind for Root {
    type Children = List![];
}

#[derive(Numbered)]
struct Changed;
impl ReactionPoint for Changed {
    type Payload<'a> = &'a [u8];
}

#[derive(Numbered)]
struct Recount;
impl ReactionPoint for Recount {
    type Payload<'a> = ();
    type Timing = Deferred;
}

#[derive(Numbered)]
struct Log(Vec<u8>);
#[derive(Numbered)]
struct Storage;

part! {
    impl<L> Part<L> for Storage {
        type Args = ();
        components [Root: [Log]];
        reactions [Root: [NodeStarted<Root> => Start, Changed => Record]];
    }
}

#[export_needs]
impl<L: PartList<L>> Build<Storage, L, Root> for Log {
    fn build<P: Pos>(_: &mut (), _: &(), _: &ArgsOf<L>, _: View<'_, Self::BuildNeeds, P>) -> Self {
        Self(Vec::new())
    }
}
#[export_needs]
impl<L: PartList<L>> Component<Storage, L, Root> for Log {}

struct Start;
#[export_needs]
impl Reaction<NodeStarted<Root>> for Start {
    type Needs = Mut<Log>;
    fn run<P: Pos>(log: View<'_, Self::Needs, P>, _: ()) {
        log.0.push(0);
    }
}

struct Record;
#[export_needs]
impl Reaction<Changed> for Record {
    type Needs = List![Mut<Log>, Defer<Recount>];
    fn run<P: Pos>(list_pat![log, later]: View<'_, Self::Needs, P>, data: &[u8]) {
        log.0.extend_from_slice(data);
        later.defer();
    }
}

trait Choices: 'static {
    const OBSERVER: u8;
}
struct Observe<C>(PhantomData<C>);
#[export_needs]
impl<C: Choices> Reaction<Changed> for Observe<C> {
    type Needs = Mut<Log>;
    fn run<P: Pos>(log: View<'_, Self::Needs, P>, _: &[u8]) {
        log.0.push(C::OBSERVER);
    }
}

struct Count;
#[export_needs]
impl Reaction<Recount> for Count {
    type Needs = Mut<Log>;
    fn run<P: Pos>(log: View<'_, Self::Needs, P>, _: ()) {
        log.0.push(u8::try_from(log.0.len()).unwrap());
    }
}

#[derive(Numbered)]
struct ObserverTag;
struct Observers<C>(PhantomData<C>);
impl<C> Numbered for Observers<C> {
    type Number = <ObserverTag as Numbered>::Number;
}
part! {
    impl<C: Choices, L> Part<L> for Observers<C> {
        type Args = ();
        components [];
        reactions [Root: [Recount => Count, Changed => Observe<C>]];
    }
}

struct Q<C: Choices>(PhantomData<C>);
composition! {
    impl<C: Choices> for Q<C>: Root, StillClock, ();
    parts [Storage, Observers<C>];
    views { RootView for Root; }
    scoped {
        change [Change] on [Root] needs [Fire<Changed>];
        read [Read] on [Root] needs [Ref<Log>];
    }
    check_points;
}

fn exercise<C: Choices>() {
    let mut driver = Driver::<Q<C>>::new(StillClock, (), list![(), ()], ());
    let root = KeyAddress::here();
    driver
        .operate_named()
        .change(&root, |mut firing| {
            firing.fire(&[1, 2]);
            firing.fire(&[3]);
        })
        .unwrap()
        .unwrap();
    let log = driver
        .operate_named()
        .read(&root, |log| log.0.clone())
        .unwrap()
        .unwrap();
    assert_eq!(log, [0, 1, 2, C::OBSERVER, 3, C::OBSERVER, 6]);
}

#[test]
fn ordered_reactions_share_a_route_across_choices() {
    struct A;
    impl Choices for A {
        const OBSERVER: u8 = 10;
    }
    struct B;
    impl Choices for B {
        const OBSERVER: u8 = 20;
    }
    exercise::<A>();
    exercise::<B>();
}
