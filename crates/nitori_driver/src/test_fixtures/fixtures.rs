//! The components, kinds and parts of the two structures, and their trees.
//!
//! Structure one: `Conn1 { ConnCore, Keys, RecoveryFactory; [LogicalPath by
//! PathKey { SentRecords; [Entry by LinkId], [LinkPath by LinkId {
//! LinkCore, Planner; Recovery? { Congestion } }] }] }`. Structure two:
//! `Conn2 { ConnCore, Keys, SentRecords, RecoveryFactory; [Entry by
//! LinkId], [LinkPath by LinkId] }`. The components are split between
//! three parts, `Core`, `Loss` and `Watch`; the last keeps only a held
//! estimator on the link paths. What the parts react to is in [`parts`].
use nitori_hetero::{List, list};

use super::parts::*;
use crate::{
    call::{
        PartsOf, RootNode,
        tests::{Q1, Q2, one, two},
    },
    component::Held,
    id::Numbered,
    structure::{AtMostOne, End, Node, NodeKind, SlotVec, insert},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LinkId(pub u32);
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PathKey(pub u32);

#[derive(Debug, Default, Numbered)]
pub struct ConnCore {
    pub rx: u32,
}
#[derive(Debug, Default, Numbered)]
pub struct Keys {
    pub epoch: u32,
}
#[derive(Debug, Default, Numbered)]
pub struct Credit {
    pub available: u32,
}
#[derive(Debug, Default, Numbered)]
pub struct LinkLimit {
    pub max: u32,
}
#[derive(Debug, Default, Numbered)]
pub struct SentRecords {
    pub sent: alloc::vec::Vec<u64>,
    pub acked: u32,
}
#[derive(Debug, Default, Numbered)]
pub struct LinkCore {
    pub rx: u32,
}
#[derive(Debug, Default, Numbered)]
pub struct Planner {
    pub next_pn: u64,
}
#[derive(Debug, Default, Numbered)]
pub struct RecoveryFactory {
    pub made: u32,
}
#[derive(Debug, Default, Numbered)]
pub struct Congestion {
    pub in_flight: u32,
}

#[derive(Numbered)]
pub struct Entry;
impl NodeKind for Entry {
    type Children = List![];
}
#[derive(Numbered)]
pub struct Recovery;
impl NodeKind for Recovery {
    type Children = List![];
}
/// A link path starts from a number its planner counts from, and ends
/// for a code.
#[derive(Numbered)]
pub struct LinkPath;
impl NodeKind for LinkPath {
    type Children = List![AtMostOne<Recovery>];
    type Start = u64;
    type EndReason = u8;
}
#[derive(Numbered)]
pub struct LogicalPath;
impl NodeKind for LogicalPath {
    type Children = List![SlotVec<LinkId, Entry>, SlotVec<LinkId, LinkPath>];
}
/// A connection can be asked to close, for a code.
#[derive(Numbered)]
pub struct Conn1;
impl NodeKind for Conn1 {
    type Children = List![SlotVec<PathKey, LogicalPath>];
    type Request = CloseConn;
    type Handler = Closing;
}
#[derive(Numbered)]
pub struct Conn2;
impl NodeKind for Conn2 {
    type Children = List![SlotVec<LinkId, Entry>, SlotVec<LinkId, LinkPath>];
    type Request = CloseConn;
    type Handler = Closing;
}
/// What a connection is asked: to close, for a code.
#[derive(Debug, PartialEq, Eq)]
pub struct CloseConn(pub u32);
/// A connection's handler: it ends the connection.
pub struct Closing;
#[crate::export_needs]
impl<K: NodeKind<Request = CloseConn, EndReason = ()>, Pr> crate::request::HandleRequest<K, Pr>
    for Closing
{
    type Needs = List![];
    fn handle<P: crate::driver::HandlerFor<K, Self, Pr>>(
        edit: crate::driver::Edit<'_, K, P>,
        _: CloseConn,
    ) {
        edit.end_self(());
    }

    fn undelivered(_: CloseConn, _: crate::request::UndeliveredReason) {}
}

#[allow(
    unused_imports,
    reason = "shared by compositions of the two fixture roots"
)]
#[allow(
    clippy::single_component_path_imports,
    reason = "other fixture modules need the macro callbacks"
)]
pub(crate) use __nitori_HandleRequest_Closing;

/// The part with the connection's, the links' and the entries' state.
#[derive(Numbered)]
pub struct Core;
/// The part with what is sent and the recovery.
#[derive(Numbered)]
pub struct Loss;
/// The part that keeps an estimator on the link paths.
#[derive(Numbered)]
pub struct Watch;
pub type Parts = List![Core, Loss, Watch];

fn entry(l: u32) -> Node<Entry, Parts> {
    Node::new(list![
        nitori_hetero::list![Credit { available: 10 * l }, LinkLimit { max: 100 * l }],
        nitori_hetero::list![],
        nitori_hetero::list![]
    ])
}
fn link_path(l: u32) -> Node<LinkPath, Parts> {
    Node::new(list![
        nitori_hetero::list![
            LinkCore::default(),
            Planner {
                next_pn: 100 * u64::from(l)
            }
        ],
        nitori_hetero::list![],
        nitori_hetero::list![Held(Rtt::default())]
    ])
}
fn recovery() -> Node<Recovery, Parts> {
    Node::new(list![
        nitori_hetero::list![],
        nitori_hetero::list![Congestion::default()],
        nitori_hetero::list![]
    ])
}

/// Structure one: logical paths 10 (entries and links 1 and 2) and 20
/// (entry and link 3); recovery on (10, 1) and (20, 3).
pub fn tree_one() -> Node<Conn1, Parts> {
    let mut root = Node::new(list![
        nitori_hetero::list![ConnCore::default(), Keys { epoch: 7 }],
        nitori_hetero::list![RecoveryFactory { made: 5 }],
        nitori_hetero::list![]
    ]);
    for (p, links) in [(10, &[1, 2][..]), (20, &[3][..])] {
        let path = insert(
            &mut root,
            End,
            PathKey(p),
            Node::<LogicalPath, Parts>::new(list![
                nitori_hetero::list![],
                nitori_hetero::list![SentRecords::default()],
                nitori_hetero::list![]
            ]),
        )
        .ok()
        .expect("the parent is there and the key is free");
        for &l in links {
            insert(&mut root, path, LinkId(l), entry(l))
                .ok()
                .expect("the parent is there and the key is free");
            let link = insert(&mut root, path, LinkId(l), link_path(l))
                .ok()
                .expect("the parent is there and the key is free");
            if l != 2 {
                insert(&mut root, link, (), recovery())
                    .ok()
                    .expect("the parent is there and the key is free");
            }
        }
    }
    root
}

/// Structure one holding what structure two does: logical path 10 with
/// entries and links 1 and 2, recovery on 1, and the connection's state of
/// structure two.
pub fn tree_one_as_two() -> RootNode<Q1> {
    let mut root = Node::<Conn1, PartsOf<Q1>>::new(one::ConnOneViewStorage::from_fields(
        ConnCore::default(),
        Keys { epoch: 3 },
        RecoveryFactory { made: 7 },
    ));
    let path = insert(
        &mut root,
        End,
        PathKey(10),
        Node::<LogicalPath, PartsOf<Q1>>::new(one::PathViewStorage::from_fields(
            SentRecords::default(),
        )),
    )
    .ok()
    .expect("the parent is there and the key is free");
    for l in [1, 2] {
        insert(
            &mut root,
            path,
            LinkId(l),
            Node::<Entry, PartsOf<Q1>>::new(one::EntryViewStorage::from_fields(
                Credit { available: 10 * l },
                LinkLimit { max: 100 * l },
            )),
        )
        .ok()
        .expect("the parent is there and the key is free");
        let link = insert(
            &mut root,
            path,
            LinkId(l),
            Node::<LinkPath, PartsOf<Q1>>::new(one::LinkViewStorage::from_fields(
                LinkCore::default(),
                Planner {
                    next_pn: 100 * u64::from(l),
                },
                Held(Rtt::default()),
            )),
        )
        .ok()
        .expect("the parent is there and the key is free");
        if l == 1 {
            insert(
                &mut root,
                link,
                (),
                Node::<Recovery, PartsOf<Q1>>::new(one::RecoveryViewStorage::from_fields(
                    Congestion::default(),
                )),
            )
            .ok()
            .expect("the parent is there and the key is free");
        }
    }
    root
}

/// Structure two: entries 1 and 2; link paths 1 and 2; recovery on 1.
pub fn tree_two_raw() -> Node<Conn2, Parts> {
    let mut root = Node::new(list![
        nitori_hetero::list![ConnCore::default(), Keys { epoch: 3 }],
        nitori_hetero::list![SentRecords::default(), RecoveryFactory { made: 7 }],
        nitori_hetero::list![]
    ]);
    for l in [1, 2] {
        insert(&mut root, End, LinkId(l), entry(l))
            .ok()
            .expect("the parent is there and the key is free");
        let link = insert(&mut root, End, LinkId(l), link_path(l))
            .ok()
            .expect("the parent is there and the key is free");
        if l == 1 {
            insert(&mut root, link, (), recovery())
                .ok()
                .expect("the parent is there and the key is free");
        }
    }
    root
}

/// Structure two under its declared composition.
pub fn tree_two() -> RootNode<Q2> {
    let mut root = Node::<Conn2, PartsOf<Q2>>::new(two::ConnTwoViewStorage::from_fields(
        ConnCore::default(),
        Keys { epoch: 3 },
        SentRecords::default(),
        RecoveryFactory { made: 7 },
    ));
    for l in [1, 2] {
        insert(
            &mut root,
            End,
            LinkId(l),
            Node::<Entry, PartsOf<Q2>>::new(two::EntryViewStorage::from_fields(
                Credit { available: 10 * l },
                LinkLimit { max: 100 * l },
            )),
        )
        .ok()
        .expect("the parent is there and the key is free");
        let link = insert(
            &mut root,
            End,
            LinkId(l),
            Node::<LinkPath, PartsOf<Q2>>::new(two::ConnTwoLinkViewStorage::from_fields(
                LinkCore::default(),
                Planner {
                    next_pn: 100 * u64::from(l),
                },
                Held(Rtt::default()),
            )),
        )
        .ok()
        .expect("the parent is there and the key is free");
        if l == 1 {
            insert(
                &mut root,
                link,
                (),
                Node::<Recovery, PartsOf<Q2>>::new(two::RecoveryViewStorage::from_fields(
                    Congestion::default(),
                )),
            )
            .ok()
            .expect("the parent is there and the key is free");
        }
    }
    root
}

/// A clock whose instants are durations since it started.
#[derive(Clone, Debug)]
pub struct TestClock {
    /// The last instant it can give.
    pub last: core::time::Duration,
}
impl nitori_clock::MonotonicClock for TestClock {
    type Instant = core::time::Duration;
    type Sleep = core::future::Ready<()>;
    fn now(&self) -> core::time::Duration {
        core::time::Duration::ZERO
    }
    fn checked_add(
        &self,
        at: core::time::Duration,
        by: core::time::Duration,
    ) -> Option<core::time::Duration> {
        at.checked_add(by).filter(|t| *t <= self.last)
    }
    fn sleep_until(&self, _: core::time::Duration) -> Self::Sleep {
        core::future::ready(())
    }
    fn timer_granularity(&self) -> core::time::Duration {
        core::time::Duration::from_millis(1)
    }
}

/// The results of one test on structure one and on structure two are the
/// same, and are `want`.
pub fn same_on_both<O: PartialEq + core::fmt::Debug>(one: O, two: O, want: O) {
    assert_eq!(one, two, "structure one and structure two differ");
    assert_eq!(one, want);
}
