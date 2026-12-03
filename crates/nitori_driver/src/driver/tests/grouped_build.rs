//! Grouped construction and the ordinary operations of its members.
#![allow(
    dead_code,
    reason = "the fixture exposes all fields of its generated views"
)]
use alloc::vec::Vec;
use core::task::Waker;

use nitori_hetero::{List, list, list_pat};

use super::fixture::clock;
use crate::{
    component::{ArgsOf, Build, Component, ComponentView, EndCause, Part, PartList},
    composition,
    driver::{Driver, Edit, HandlerFor, ViewField},
    export_needs,
    id::Numbered,
    need::{Mut, OwnKey, Pos, View},
    part,
    request::{HandleRequest, NodeRequest},
    structure::{KeyAddress, NodeKind, SlotVec},
    test_fixtures::fixtures::TestClock,
};

#[derive(Numbered)]
struct Root;
impl NodeKind for Root {
    type Children = List![SlotVec<u32, Leaf>];
    type Request = Change;
    type Handler = Changing;
}

#[derive(Numbered)]
struct Leaf;
impl NodeKind for Leaf {
    type Children = List![];
    type Start = Start;
    type EndReason = u8;
}

enum Change {
    Add(u32, Start),
    End(u32, u8),
}

struct Changing;
#[export_needs]
impl HandleRequest<Root, u8> for Changing {
    type Needs = List![];

    fn handle<P: HandlerFor<Root, Self, u8>>(mut edit: Edit<'_, Root, P>, change: Change) {
        match change {
            Change::Add(key, start) => {
                let _ = edit.add::<Leaf, _>(key, start);
            }
            Change::End(key, reason) => {
                edit.end::<Leaf, _>(&key, reason);
            }
        }
    }

    fn undelivered<R: NodeKind>(_: NodeRequest<R, Root>, _: crate::request::UndeliveredReason) {}
}

// The two tokens can only leave Start by value.
struct Token {
    id: u32,
}

struct Tokens {
    primary: Token,
    secondary: Token,
}

struct Start {
    tokens: Option<Tokens>,
    prepared: bool,
}
impl Start {
    fn new(primary: u32, secondary: u32) -> Self {
        Self {
            tokens: Some(Tokens {
                primary: Token { id: primary },
                secondary: Token { id: secondary },
            }),
            prepared: false,
        }
    }
}

#[derive(Default, Numbered)]
struct Factory {
    built: Vec<u32>,
    ended: Vec<(u32, u8)>,
}
#[export_needs]
impl<O: Part<L, Args = ()>, L: PartList<L>> Component<O, L, Root> for Factory {
    type Needs = List![];
}
#[export_needs]
impl<O: Part<L, Args = ()>, L: PartList<L>> Build<O, L, Root> for Factory {
    type BuildNeeds = List![];

    fn build<P: Pos>(_: &mut (), _: &(), _: &ArgsOf<L>, _: View<'_, List![], P>) -> Self {
        Self::default()
    }
}

#[derive(Numbered)]
struct Ready;
#[export_needs]
impl<L: PartList<L>> Component<Mixed, L, Root> for Ready {
    type Needs = List![];
}

struct MakeRoot;
#[export_needs]
impl<L: PartList<L>> Build<Mixed, L, Root> for MakeRoot {
    type BuildNeeds = List![];
    type Output = List![Factory, Ready];

    fn build<P: Pos>(_: &mut (), _: &(), _: &ArgsOf<L>, _: View<'_, List![], P>) -> Self::Output {
        list![Factory::default(), Ready]
    }
}

#[derive(Numbered)]
struct Primary {
    token: Token,
    wakes: u32,
}
#[export_needs]
impl<O: Part<L>, L: PartList<L>> Component<O, L, Leaf> for Primary {
    type Needs = List![Mut<Factory>];

    fn wake<P: Pos>(ComponentView { state: primary, .. }: ComponentView<'_, Self, Self::Needs, P>) {
        primary.wakes += 1;
    }

    fn end<P: Pos>(
        ComponentView {
            state: primary,
            needs: list_pat![factory],
        }: ComponentView<'_, Self, Self::Needs, P>,
        cause: EndCause<'_, u8>,
    ) {
        if let EndCause::Reason(reason) = cause {
            factory.ended.push((primary.token.id, *reason));
        }
    }
}
#[export_needs]
impl<L: PartList<L>> Build<Single, L, Leaf> for Primary {
    type BuildNeeds = List![];

    fn build<P: Pos>(start: &mut Start, _: &(), _: &ArgsOf<L>, _: View<'_, List![], P>) -> Self {
        Self {
            token: start.tokens.take().unwrap().primary,
            wakes: 0,
        }
    }
}

#[derive(Numbered)]
struct Secondary(Token);
#[export_needs]
impl<L: PartList<L>> Component<Mixed, L, Leaf> for Secondary {
    type Needs = List![];
}

#[derive(Numbered)]
struct Before;
#[export_needs]
impl<L: PartList<L>> Component<Mixed, L, Leaf> for Before {
    type Needs = List![];
}
#[export_needs]
impl<L: PartList<L>> Build<Mixed, L, Leaf> for Before {
    type BuildNeeds = List![];

    fn build<P: Pos>(start: &mut Start, _: &(), _: &ArgsOf<L>, _: View<'_, List![], P>) -> Self {
        assert!(start.tokens.is_some());
        start.prepared = true;
        Self
    }
}

#[derive(Numbered)]
struct After;
#[export_needs]
impl<L: PartList<L>> Component<Mixed, L, Leaf> for After {
    type Needs = List![];
}
#[export_needs]
impl<L: PartList<L>> Build<Mixed, L, Leaf> for After {
    type BuildNeeds = List![];

    fn build<P: Pos>(start: &mut Start, _: &(), _: &ArgsOf<L>, _: View<'_, List![], P>) -> Self {
        assert!(start.tokens.is_none());
        Self
    }
}

struct Both;
#[export_needs]
impl<L: PartList<L>> Build<Mixed, L, Leaf> for Both {
    type BuildNeeds = List![Mut<Factory>, OwnKey<u32>];
    type Output = List![Primary, Secondary];

    fn build<P: Pos>(
        start: &mut Start,
        _: &(),
        _: &ArgsOf<L>,
        list_pat![factory, key]: View<'_, Self::BuildNeeds, P>,
    ) -> Self::Output {
        assert!(start.prepared);
        factory.built.push(key);
        let Tokens { primary, secondary } = start.tokens.take().unwrap();
        list![
            Primary {
                token: primary,
                wakes: 0,
            },
            Secondary(secondary)
        ]
    }
}

#[derive(Numbered)]
struct Mixed;
part! {
    impl<L> Part<L> for Mixed {
        type Args = ();
        constructors [
            Root: [Group<MakeRoot> => [Factory, Ready]],
            Leaf: [One<Before>, Group<Both> => [Primary, Secondary], One<After>],
        ];
    }
}

#[derive(Numbered)]
struct Single;
part! {
    impl<L> Part<L> for Single {
        type Args = ();
        components [Root: [Factory], Leaf: [Primary]];
    }
}

struct Grouped;
composition! {
    impl for Grouped: Root, TestClock, u8;
    parts [Mixed];
    views {
        GroupedRootView for Root;
        GroupedLeafView for Leaf under Root key u32;
    }
    handlers [Root: Changing];
}

struct Ungrouped;
composition! {
    impl for Ungrouped: Root, TestClock, u8;
    parts [Single];
    views {
        SingleRootView for Root;
        SingleLeafView for Leaf under Root key u32;
    }
    handlers [Root: Changing];
}

fn leaf(key: u32) -> KeyAddress<Root, Leaf> {
    KeyAddress::<Root, Root>::child::<Leaf, _>(key)
}

#[test]
fn a_group_builds_once_per_added_key_and_its_members_lend_separately() {
    let mut driver = Driver::<Grouped>::new(clock(), (), list![()], 0);
    driver
        .operate(
            &KeyAddress::here(),
            |GroupedRootView { requests, .. }| {
                for change in [
                    Change::Add(1, Start::new(11, 12)),
                    Change::Add(1, Start::new(91, 92)),
                    Change::Add(2, Start::new(21, 22)),
                ] {
                    requests.push(NodeRequest::new(KeyAddress::here(), change));
                }
            },
        )
        .unwrap()
        .unwrap();
    driver
        .operate(&KeyAddress::here(), |view| {
            assert_eq!(ViewField::<Factory>::field(&view).built, [1, 2]);
        })
        .unwrap()
        .unwrap();

    for (key, expected) in [(1, (11, 12)), (2, (21, 22))] {
        let actual = driver
            .operate(&leaf(key), |view| {
                let primary = ViewField::<Primary>::field(&view);
                let secondary = ViewField::<Secondary>::field(&view);
                (primary.token.id, secondary.0.id)
            })
            .unwrap()
            .unwrap();
        assert_eq!(actual, expected);
    }

    let wakes = driver
        .operate(&leaf(1), |view| {
            let waker = ViewField::<Primary>::waker(&view);
            view.wakes.wake(&waker, 0);
        })
        .unwrap();
    assert_eq!(wakes, Some(()));
    assert!(super::poll(&mut driver, Waker::noop()).is_pending());
    for (key, expected) in [(1, 1), (2, 0)] {
        let actual = driver
            .operate(&leaf(key), |view| ViewField::<Primary>::field(&view).wakes)
            .unwrap();
        assert_eq!(actual, Some(expected));
    }

    driver
        .operate(
            &KeyAddress::here(),
            |GroupedRootView { requests, .. }| {
                requests.push(NodeRequest::new(KeyAddress::here(), Change::End(1, 7)));
            },
        )
        .unwrap()
        .unwrap();
    driver
        .operate(&KeyAddress::here(), |view| {
            assert_eq!(ViewField::<Factory>::field(&view).ended, [(11, 7)]);
        })
        .unwrap()
        .unwrap();
}

#[test]
fn a_group_member_uses_the_same_operations_when_built_on_its_own() {
    let mut driver = Driver::<Ungrouped>::new(clock(), (), list![()], 0);
    driver
        .operate(
            &KeyAddress::here(),
            |SingleRootView { requests, .. }| {
                requests.push(NodeRequest::new(
                    KeyAddress::here(),
                    Change::Add(1, Start::new(11, 12)),
                ));
            },
        )
        .unwrap()
        .unwrap();
    driver
        .operate(&leaf(1), |view| {
            view.wakes.wake(&ViewField::<Primary>::waker(&view), 0)
        })
        .unwrap()
        .unwrap();
    assert!(super::poll(&mut driver, Waker::noop()).is_pending());
    let primary = driver
        .operate(&leaf(1), |view| {
            let primary = ViewField::<Primary>::field(&view);
            (primary.token.id, primary.wakes)
        })
        .unwrap();
    assert_eq!(primary, Some((11, 1)));

    driver
        .operate(
            &KeyAddress::here(),
            |SingleRootView { requests, .. }| {
                requests.push(NodeRequest::new(KeyAddress::here(), Change::End(1, 7)));
            },
        )
        .unwrap()
        .unwrap();
    driver
        .operate(&KeyAddress::here(), |view| {
            let factory = ViewField::<Factory>::field(&view);
            assert!(factory.built.is_empty());
            assert_eq!(factory.ended, [(11, 7)]);
        })
        .unwrap()
        .unwrap();
}
