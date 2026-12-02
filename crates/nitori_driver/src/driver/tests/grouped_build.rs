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
    __migration_composition,
    call::NoNeeds,
    component::{
        ArgsOf, Build, Component, ComponentView, Constructors, EndCause, Group, One, Part, PartList,
    },
    driver::{Driver, Edit, HandlerFor},
    id::Numbered,
    need::{EmptyPos, Mut, OwnKey, Pos, View},
    request::{HandleRequest, NodeRequest},
    structure::{KeyAddress, NodeKind, Share, SlotVec},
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
impl HandleRequest<Root, u8> for Changing {
    type Needs = List![];

    fn handle<P: HandlerFor<Root, Self, u8>>(mut edit: Edit<'_, Root, P>, change: Change) {
        match change {
            Change::Add(key, start) => {
                let _ = edit.add::<Leaf, _>(key, start);
            }
            Change::End(key, reason) => {
                let _ = edit.end::<Leaf, _>(&key, reason);
            }
        }
    }

    fn undelivered(_: Change, _: crate::request::UndeliveredReason) {}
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
impl<O: Part<L, Args = ()>, L: PartList<L>> Component<O, L, Root> for Factory {
    type Needs = List![];
}
impl<O: Part<L, Args = ()>, L: PartList<L>> Build<O, L, Root> for Factory {
    type BuildNeeds = List![];

    fn build<P: Pos>(_: &mut (), _: &(), _: &ArgsOf<L>, _: View<'_, List![], P>) -> Self {
        Self::default()
    }
}

#[derive(Numbered)]
struct Ready;
impl<L: PartList<L>> Component<Mixed, L, Root> for Ready {
    type Needs = List![];
}

struct MakeRoot;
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
impl<L: PartList<L>> Component<Mixed, L, Leaf> for Secondary {
    type Needs = List![];
}

#[derive(Numbered)]
struct Before;
impl<L: PartList<L>> Component<Mixed, L, Leaf> for Before {
    type Needs = List![];
}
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
impl<L: PartList<L>> Component<Mixed, L, Leaf> for After {
    type Needs = List![];
}
impl<L: PartList<L>> Build<Mixed, L, Leaf> for After {
    type BuildNeeds = List![];

    fn build<P: Pos>(start: &mut Start, _: &(), _: &ArgsOf<L>, _: View<'_, List![], P>) -> Self {
        assert!(start.tokens.is_none());
        Self
    }
}

struct Both;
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
impl<L> Part<L> for Mixed {
    type Args = ();
    type Shares = List![
        Share<Root, Constructors<List![Group<MakeRoot>]>>,
        Share<Leaf, Constructors<List![One<Before>, Group<Both>, One<After>]>>
    ];
}

#[derive(Numbered)]
struct Single;
impl<L> Part<L> for Single {
    type Args = ();
    type Shares = List![Share<Root, List![Factory]>, Share<Leaf, List![Primary]>];
}

macro_rules! mixed_share {
    ([$($callback:tt)+] ($($state:tt)*) (root)) => {
        $($callback)+! { $($state)* => [factory: Factory, ready: Ready] }
    };
    ([$($callback:tt)+] ($($state:tt)*) (leaf)) => {
        $($callback)+! {
            $($state)* => [before: Before, primary: Primary, secondary: Secondary, after: After]
        }
    };
    (operations [$($callback:tt)+] ($($state:tt)*) ()) => {
        $($callback)+! {
            $($state)* => [
                component [GroupedFactory] [GroupedFactoryLoan] owner [Mixed] state [Factory]
                    on [Root] from [GroupedRootView<'a>] output [list] {
                        lend GroupedFactoryFields { mut factory: Factory }
                    }
                component [GroupedReady] [GroupedReadyLoan] owner [Mixed] state [Ready]
                    on [Root] from [GroupedRootView<'a>] output [list] {
                        lend GroupedReadyFields { mut ready: Ready }
                    }
                component [GroupedBefore] [GroupedBeforeLoan] owner [Mixed] state [Before]
                    on [Leaf] from [GroupedLeafView<'a>] output [list] {
                        lend GroupedBeforeFields { mut before: Before }
                    }
                component [GroupedPrimary] [GroupedPrimaryLoan] owner [Mixed] state [Primary]
                    on [Leaf] from [GroupedLeafView<'a>] output [list] {
                        lend GroupedPrimaryFields { mut primary: Primary, mut parent.factory: Factory }
                    }
                component [GroupedSecondary] [GroupedSecondaryLoan] owner [Mixed] state [Secondary]
                    on [Leaf] from [GroupedLeafView<'a>] output [list] {
                        lend GroupedSecondaryFields { mut secondary: Secondary }
                    }
                component [GroupedAfter] [GroupedAfterLoan] owner [Mixed] state [After]
                    on [Leaf] from [GroupedLeafView<'a>] output [list] {
                        lend GroupedAfterFields { mut after: After }
                    }
                build root [BuildGroupedRoot] on [Root] {
                    |start, args| {
                        let list_pat![own] = args;
                        let list_pat![factory, ready] =
                            <MakeRoot as Build<Mixed, crate::call::PartsOf<Grouped>, Root>>::build::<
                                crate::need::EmptyPos
                            >(start, own, args, list![]);
                        GroupedRootStorage::from_fields(factory, ready)
                    }
                }
                build child [BuildGroupedLeaf] on [Leaf] {
                    |root, at, start, args, context| {
                        use crate::driver::{OperationView, child_key_step};
                        type Parts = crate::call::PartsOf<Grouped>;
                        type Position = crate::need::EmptyPos;
                        let list_pat![own] = args;
                        let key = *child_key_step::<Root, Leaf, _>(at.route())?.key;
                        let parent = <Grouped as OperationView<Root>>::view(
                            root, &KeyAddress::here(), context,
                        )?;
                        let before = <Before as Build<Mixed, Parts, Leaf>>::build::<Position>(
                            start, own, args, list![],
                        );
                        let list_pat![primary, secondary] =
                            <Both as Build<Mixed, Parts, Leaf>>::build::<Position>(
                                start, own, args, list![parent.factory, key],
                            );
                        let after = <After as Build<Mixed, Parts, Leaf>>::build::<Position>(
                            start, own, args, list![],
                        );
                        Some(GroupedLeafStorage::from_fields(before, primary, secondary, after))
                    }
                }
            ]
        }
    };
}

struct Grouped;
__migration_composition! {
    impl for Grouped: Root, List![Mixed], TestClock, u8;
    root_view GroupedRootView, GroupedRootWakers from GroupedRootStorage {
        [mixed_share](root),
    }
    operations GroupedOps { [mixed_share]() }
    node_views {
        GroupedLeafView, GroupedLeafWakers for [Leaf] from GroupedLeafStorage
        via [[Root => Leaf; GroupedRootView]] { [mixed_share](leaf) }
    }
    component_rows GroupedRows {
        GroupedRootStorage for [Root] { [mixed_share](root) }
        GroupedLeafStorage for [Leaf] { [mixed_share](leaf) }
    }
    kind_tables GroupedPack, GroupedTables {
        root: Root [(), ()] handler [NoNeeds] components [GroupedFactory, GroupedReady],
        leaf: Leaf [(), ()] handler [NoNeeds]
            components [GroupedBefore, GroupedPrimary, GroupedSecondary, GroupedAfter]
            build [BuildGroupedLeaf],
    }
    root_build [BuildGroupedRoot]
}
macro_rules! single_share {
    ([$($callback:tt)+] ($($state:tt)*) (root)) => {
        $($callback)+! { $($state)* => [factory: Factory] }
    };
    ([$($callback:tt)+] ($($state:tt)*) (leaf)) => {
        $($callback)+! { $($state)* => [primary: Primary] }
    };
    (operations [$($callback:tt)+] ($($state:tt)*) ()) => {
        $($callback)+! { $($state)* => [
            build root [BuildSingleRoot] on [Root] {
                |start, args| {
                    let list_pat![own] = args;
                    type Parts = crate::call::PartsOf<Ungrouped>;
                    SingleRootStorage::from_fields(
                        <Factory as Build<Single, Parts, Root>>::build::<EmptyPos>(start, own, args, list![])
                    )
                }
            }
            build child [BuildSingleLeaf] on [Leaf] {
                |_root, _at, start, args, _context| {
                    let list_pat![own] = args;
                    type Parts = crate::call::PartsOf<Ungrouped>;
                    Some(SingleLeafStorage::from_fields(
                        <Primary as Build<Single, Parts, Leaf>>::build::<EmptyPos>(start, own, args, list![])
                    ))
                }
            }
            component [SingleFactory] [SingleFactoryLoan] owner [Single] state [Factory]
                on [Root] from [SingleRootView<'a>] output [list] {
                    lend SingleFactoryFields { mut factory: Factory }
                }
            component [SinglePrimary] [SinglePrimaryLoan] owner [Single] state [Primary]
                on [Leaf] from [SingleLeafView<'a>] output [list] {
                    lend SinglePrimaryFields { mut primary: Primary, mut parent.factory: Factory }
                }
        ] }
    };
}

struct Ungrouped;
__migration_composition! {
    impl for Ungrouped: Root, List![Single], TestClock, u8;
    root_view SingleRootView, SingleRootWakers from SingleRootStorage { [single_share](root) }
    operations SingleOps { [single_share]() }
    node_views {
        SingleLeafView, SingleLeafWakers for [Leaf] from SingleLeafStorage
        via [[Root => Leaf; SingleRootView]] { [single_share](leaf) }
    }
    component_rows SingleRows {
        SingleRootStorage for [Root] { [single_share](root) }
        SingleLeafStorage for [Leaf] { [single_share](leaf) }
    }
    kind_tables SinglePack, SingleTables {
        root: Root [(), ()] handler [NoNeeds] components [SingleFactory],
        leaf: Leaf [(), ()] handler [NoNeeds] components [SinglePrimary] build [BuildSingleLeaf],
    }
    root_build [BuildSingleRoot]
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
        .operate(
            &KeyAddress::here(),
            |GroupedRootView { factory, .. }| {
                assert_eq!(factory.built, [1, 2]);
            },
        )
        .unwrap()
        .unwrap();

    for (key, expected) in [(1, (11, 12)), (2, (21, 22))] {
        let actual = driver
            .operate(
                &leaf(key),
                |GroupedLeafView {
                     primary, secondary, ..
                 }| { (primary.token.id, secondary.0.id) },
            )
            .unwrap()
            .unwrap();
        assert_eq!(actual, expected);
    }

    let wakes = driver
        .operate(&leaf(1), |GroupedLeafView { wakers, wakes, .. }| {
            wakes.wake(&wakers.primary, 0);
        })
        .unwrap();
    assert_eq!(wakes, Some(()));
    assert!(super::poll(&mut driver, Waker::noop()).is_pending());
    for (key, expected) in [(1, 1), (2, 0)] {
        let actual = driver
            .operate(&leaf(key), |GroupedLeafView { primary, .. }| primary.wakes)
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
        .operate(
            &KeyAddress::here(),
            |GroupedRootView { factory, .. }| {
                assert_eq!(factory.ended, [(11, 7)]);
            },
        )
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
        .operate(&leaf(1), |SingleLeafView { wakers, wakes, .. }| {
            wakes.wake(&wakers.primary, 0)
        })
        .unwrap()
        .unwrap();
    assert!(super::poll(&mut driver, Waker::noop()).is_pending());
    let primary = driver
        .operate(&leaf(1), |SingleLeafView { primary, .. }| {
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
        .operate(&KeyAddress::here(), |SingleRootView { factory, .. }| {
            assert!(factory.built.is_empty());
            assert_eq!(factory.ended, [(11, 7)]);
        })
        .unwrap()
        .unwrap();
}
