//! What a named operation lends along its route and below each anchor.
#![allow(
    dead_code,
    reason = "the generated root view exposes fields that the subtree tests do not read"
)]
use alloc::{vec, vec::Vec};
use core::time::Duration;

use nitori_hetero::{list, list_pat};

mod read;
mod write;

use super::{
    fixtures::*,
    parts::{
        CoreArgs, EndingAtConn, EndingAtLink, LossArgs, Rtt, StartedAtConn, StartedAtLink,
        WatchArgs, take_log,
    },
};
use crate::{
    __migration_composition,
    call::{PartsOf, tests::connection_fields},
    component::{Build, Held},
    driver::{Driver, child_storage_ref, test_core},
    need::{ComponentWaker, EmptyPos, KeyedView, WakerOf},
    structure::{KeyAddress, Store},
};

struct WalkComposition;
struct ReadPlannerWaker;

#[macro_export]
#[doc(hidden)]
macro_rules! __nitori_driver_walk_operations {
    (operations [$($callback:tt)+] ($($state:tt)*) ()) => {
        $($callback)+! {
            $($state)* => [
                scoped two_anchors_over_one_kind [TwoAnchors] [read::TwoAnchors<'a>] on [LinkPath] {
                    |root, at, _context| { read::two_anchors(read::paths(root), at) }
                }
                scoped a_lend_point_missing_on_the_way_down [MissingLendPoint]
                    [read::AllLinks<'a, Planner>] on [LinkPath] {
                    |root, at, _context| {
                        let paths = read::paths(root);
                        read::path_at(paths, at)?;
                        Some(read::all_planners(paths))
                    }
                }
                scoped nested_unders_at_and_above_each_member [NestedUnders]
                    [read::PathRead<'a>] on [Conn1] {
                    |root, _at, _context| { Some(read::PathRead::new(read::paths(root))) }
                }
                scoped nested_unders_one_member_at_a_time [NestedUndersOne]
                    [read::PathRead<'a>] on [Conn1] {
                    |root, _at, _context| { Some(read::PathRead::new(read::paths(root))) }
                }
                scoped a_plus_at_each_member_reads_above_it [PlusReadsAbove]
                    [write::PathBranches<'a>] on [Conn1] {
                    |root, _at, _context| { Some(write::path_branches(root)) }
                }
                scoped a_plus_one_member_at_a_time_reads_above_it [PlusReadsAboveOne]
                    [write::PathBranches<'a>] on [Conn1] {
                    |root, _at, _context| { Some(write::path_branches(root)) }
                }
                scoped a_locator_above_each_member_in_a_plus [LocateEntryInPlus]
                    [Vec<LinkCredit<'a>>] on [Conn1] {
                        |root, _at, _context| {
                            let paths = read::paths(root);
                            let mut loan = Vec::new();
                            for (_, path) in paths.iter() {
                                let links = child_storage_ref::<LogicalPath, LinkPath, _, _>(path);
                                for (key, link) in links.iter() {
                                    let credit = paths.iter().find_map(|(_, p)| {
                                        let entries =
                                            child_storage_ref::<LogicalPath, Entry, _, _>(p);
                                        let entry = entries.get(entries.find(key)?)?;
                                        Some(&entry.data.credit)
                                    }).expect("each fixture link has an entry under its link ID");
                                    loan.push(LinkCredit {
                                        key: *key,
                                        link: &link.data.link_core,
                                        credit,
                                    });
                                }
                            }
                            Some(loan)
                        }
                    }
                scoped one_member_at_a_time_takes_above_it_exclusive [MutAboveOneAtATime]
                    [write::LinkWrites<'a>] on [Conn1] {
                    |root, _at, _context| { Some(write::write_links(root)) }
                }
                scoped on_the_way_up_beside_unders_over_the_same_kinds [DirectBesideUnders]
                    [write::OwnFields<'a>] on [LinkPath] {
                    |root, at, _context| { write::own_beside_members(root, at) }
                }
                scoped on_the_way_up_in_a_plus_beside_an_under [PlusBesideUnder]
                    [write::PlannerAndLinks<'a>] on [LinkPath] {
                    |root, at, _context| { write::planner_and_links(root, at) }
                }
                scoped an_anchor_inside_above_the_one_outside [NestedAnchorAbove]
                    [read::AnchorInside<'a>] on [LinkPath] {
                    |root, at, _context| { read::anchor_inside(read::paths(root), at) }
                }
                scoped nested_unders_lent_at_a_link [NestedUndersAtLink]
                    [read::PathRead<'a>] on [LinkPath] {
                    |root, at, _context| {
                        let paths = read::paths(root);
                        read::path_at(paths, at)?;
                        Some(read::PathRead::new(paths))
                    }
                }
                scoped read_link_cores [ReadLinkCores] [read::AllLinks<'a, LinkCore>] on [Conn1] {
                    |root, _at, _context| { Some(read::all_link_cores(read::paths(root))) }
                }
                scoped read_planners_and_records [ReadPlannersAndRecords]
                    [read::PlannersAndRecords<'a>] on [Conn1] {
                    |root, _at, _context| { Some(read::planners_and_records(read::paths(root))) }
                }
                direct shared_keys [SharedKeys] on [LinkPath] from [LinkView<'a>] {
                    read SharedKeyFields {
                        ref parent.parent.keys as first: Keys,
                        ref parent.parent.keys as second: Keys,
                    }
                }
                call [ReadPlannerWaker] [ReadPlannerWakerLoan] needs [WakerOf<Planner>]
                    on [LinkPath] from [LinkView<'a>] output [scalar] {
                        read ReadPlannerWakerFields { copy wakers.planner as current: ComponentWaker }
                    }
                scoped waker_reborrows [WakerReborrows] [WakerReborrowLoan<'a>] on [LinkPath] {
                    phases {
                        first => [ReadPlannerWaker] needs [WakerOf<Planner>],
                        again => [ReadPlannerWaker] needs [WakerOf<Planner>],
                    }
                }
                scoped descend_to_links [DescendToLinks] [write::LinkMembers<'a>] on [LogicalPath] {
                    |root, at, _context| { write::links_below_path(root, at) }
                }
                scoped ascend_to_paths [AscendToPaths] [KeyedView<PathKey, &'a mut SentRecords>]
                    on [LinkPath] {
                    |root, at, _context| { write::paths_above_link(root, at) }
                }
                scoped member_wakers [MemberWakers] [Vec<(PathKey, LinkId, ComponentWaker)>] on [Conn1] {
                    |root, _at, _context| {
                        let paths = read::paths(root);
                        Some(paths.iter().flat_map(|(path_key, path)| {
                            let links = child_storage_ref::<LogicalPath, LinkPath, _, _>(path);
                            links.iter().map(|(link_key, link)| (
                                *path_key, *link_key,
                                $crate::driver::waker_source(link).component::<Planner>(&link.data.planner),
                            ))
                        }).collect())
                    }
                }
                scoped read_planners [ReadPlanners] [read::AllLinks<'a, Planner>] on [Conn1] {
                    |root, _at, _context| { Some(read::all_planners(read::paths(root))) }
                }
            ]
        }
    };
}

macro_rules! walk_core {
    ([$($callback:tt)+] ($($state:tt)*) (conn)) => {
        $($callback)+! { $($state)* => [conn_core: ConnCore, keys: Keys] }
    };
    ([$($callback:tt)+] ($($state:tt)*) (entry)) => {
        $($callback)+! { $($state)* => [credit: Credit, limit: LinkLimit] }
    };
    ([$($callback:tt)+] ($($state:tt)*) (link)) => {
        $($callback)+! { $($state)* => [link_core: LinkCore, planner: Planner] }
    };
    ([$($callback:tt)+] ($($state:tt)*) (empty)) => {
        $($callback)+! { $($state)* => [] }
    };
}

macro_rules! walk_loss {
    ([$($callback:tt)+] ($($state:tt)*) (conn)) => {
        $($callback)+! { $($state)* => [recovery_factory: RecoveryFactory] }
    };
    ([$($callback:tt)+] ($($state:tt)*) (path)) => {
        $($callback)+! { $($state)* => [sent_records: SentRecords] }
    };
    ([$($callback:tt)+] ($($state:tt)*) (recovery)) => {
        $($callback)+! { $($state)* => [congestion: Congestion] }
    };
    ([$($callback:tt)+] ($($state:tt)*) (empty)) => {
        $($callback)+! { $($state)* => [] }
    };
}

macro_rules! walk_watch {
    ([$($callback:tt)+] ($($state:tt)*) (link)) => {
        $($callback)+! { $($state)* => [rtt: crate::component::Held<Rtt>] }
    };
    ([$($callback:tt)+] ($($state:tt)*) (empty)) => {
        $($callback)+! { $($state)* => [] }
    };
}

macro_rules! walk_builders {
    (operations [$($callback:tt)+] ($($state:tt)*) ()) => {
        $($callback)+! { $($state)* => [
            build root [BuildWalkRoot] on [Conn1] {
                |start, args| {
                    type Parts = PartsOf<WalkComposition>;
                    let list_pat![core, loss, _] = args;
                    let conn = <ConnCore as Build<Core, Parts, Conn1>>::build::<EmptyPos>(
                        start, core, args, nitori_hetero::list::List0,
                    );
                    let keys = <Keys as Build<Core, Parts, Conn1>>::build::<EmptyPos>(
                        start, core, args, nitori_hetero::list::List0,
                    );
                    let factory = <RecoveryFactory as Build<Loss, Parts, Conn1>>::build::<EmptyPos>(
                        start, loss, args, nitori_hetero::list::List0,
                    );
                    WalkRootStorage::from_fields(conn, keys, factory)
                }
            }
            build child [BuildWalkPath] on [LogicalPath] {
                |_root, _at, start, args, _context| {
                    type Parts = PartsOf<WalkComposition>;
                    let list_pat![_, loss, _] = args;
                    let sent = <SentRecords as Build<Loss, Parts, LogicalPath>>::build::<EmptyPos>(
                        start, loss, args, nitori_hetero::list::List0,
                    );
                    Some(WalkPathStorage::from_fields(sent))
                }
            }
            build child [BuildWalkEntry] on [Entry] {
                |_root, _at, start, args, _context| {
                    type Parts = PartsOf<WalkComposition>;
                    let list_pat![core, _, _] = args;
                    let credit = <Credit as Build<Core, Parts, Entry>>::build::<EmptyPos>(
                        start, core, args, nitori_hetero::list::List0,
                    );
                    let limit = <LinkLimit as Build<Core, Parts, Entry>>::build::<EmptyPos>(
                        start, core, args, nitori_hetero::list::List0,
                    );
                    Some(WalkEntryStorage::from_fields(credit, limit))
                }
            }
            build child [BuildWalkLink] on [LinkPath] {
                |root, at, start, args, _context| {
                    use crate::driver::child_key_step;
                    type Parts = PartsOf<WalkComposition>;
                    let list_pat![core, _, watch] = args;
                    let path = child_key_step::<Conn1, LogicalPath, _>(at.route())?;
                    let link = child_key_step::<LogicalPath, LinkPath, _>(path.below)?;
                    let link_core = <LinkCore as Build<Core, Parts, LinkPath>>::build::<EmptyPos>(
                        start, core, args, nitori_hetero::list::List0,
                    );
                    let data = root.into_data();
                    let planner = <Planner as Build<Core, Parts, LinkPath>>::build::<EmptyPos>(
                        start, core, args,
                        list![*link.key, &data.keys, &mut data.recovery_factory],
                    );
                    let rtt = <Held<Rtt> as Build<Watch, Parts, LinkPath>>::build::<EmptyPos>(
                        start, watch, args, nitori_hetero::list::List0,
                    );
                    Some(WalkLinkStorage::from_fields(link_core, planner, rtt))
                }
            }
            build child [BuildWalkRecovery] on [Recovery] {
                |root, at, start, args, _context| {
                    use crate::{call::tests::link::LinkLoans, driver::child_key_step};
                    type Parts = PartsOf<WalkComposition>;
                    let list_pat![_, loss, _] = args;
                    let path = child_key_step::<Conn1, LogicalPath, _>(at.route())?;
                    let link = child_key_step::<LogicalPath, LinkPath, _>(path.below)?;
                    let parent = KeyAddress::below::<LogicalPath, _, _>(
                        *path.key,
                        KeyAddress::child::<LinkPath, _>(*link.key),
                    );
                    let parent = WalkComposition::link_fields(root, &parent)?;
                    let congestion = <Congestion as Build<Loss, Parts, Recovery>>::build::<EmptyPos>(
                        start, loss, args, list![&*parent.planner, ()],
                    );
                    Some(WalkRecoveryStorage::from_fields(congestion))
                }
            }
        ] }
    };
}

__migration_composition!(
    impl for WalkComposition: Conn1, Parts, TestClock, u8;
    root_view WalkRootView, WalkRootWakers from WalkRootStorage {
        [walk_core](conn), [walk_loss](conn), [walk_watch](empty),
    }
    operations WalkOperations {
        [__nitori_driver_walk_operations](),
        [connection_fields](Conn1, WalkRootView, LinkView, [parent.parent], LogicalPath, PathView),
        [walk_builders](),
    }
    node_views {
        PathView, PathWakers for [LogicalPath] from WalkPathStorage
        via [[Conn1 => LogicalPath; WalkRootView]] {
            [walk_core](empty), [walk_loss](path), [walk_watch](empty)
        }
        EntryView, EntryWakers for [Entry] from WalkEntryStorage
        via [[Conn1 => LogicalPath; WalkRootView] [LogicalPath => Entry; PathView]] {
            [walk_core](entry), [walk_loss](empty), [walk_watch](empty)
        }
        LinkView, LinkWakers for [LinkPath] from WalkLinkStorage key [LinkId]
        via [[Conn1 => LogicalPath; WalkRootView] [LogicalPath => LinkPath; PathView]] {
            [walk_core](link), [walk_loss](empty), [walk_watch](link)
        }
        RecoveryView, RecoveryWakers for [Recovery] from WalkRecoveryStorage
        via [[Conn1 => LogicalPath; WalkRootView] [LogicalPath => LinkPath; PathView] [LinkPath => Recovery; LinkView]] {
            [walk_core](empty), [walk_loss](recovery), [walk_watch](empty)
        }
    }
    component_rows WalkRows {
        WalkRootStorage for [Conn1] { [walk_core](conn), [walk_loss](conn), [walk_watch](empty) }
        WalkPathStorage for [LogicalPath] { [walk_core](empty), [walk_loss](path), [walk_watch](empty) }
        WalkEntryStorage for [Entry] { [walk_core](entry), [walk_loss](empty), [walk_watch](empty) }
        WalkLinkStorage for [LinkPath] { [walk_core](link), [walk_loss](empty), [walk_watch](link) }
        WalkRecoveryStorage for [Recovery] { [walk_core](empty), [walk_loss](recovery), [walk_watch](empty) }
    }
    kind_tables Pack, Tables {
        conn: Conn1 [(), ()] components [ConnState, KeysState, FactoryState],
        path: LogicalPath [(), ()] components [SentState] build [BuildWalkPath],
        entry: Entry [(), ()] components [CreditState, LimitState] build [BuildWalkEntry],
        link: LinkPath [StartLink, EndLink]
            components [CoreState, PlannerState, RttState] build [BuildWalkLink],
        recovery: Recovery [(), ()] components [RecoveryState] build [BuildWalkRecovery],
    }
    root_build [BuildWalkRoot]
);

impl crate::call::tests::link::LinkLoans for WalkComposition {
    fn link_fields<'a>(
        root: crate::call::RootMut<'a, Self>,
        at: &KeyAddress<Conn1, LinkPath>,
    ) -> Option<crate::call::tests::link::LinkFields<'a>> {
        use crate::driver::operation_step;
        let address = crate::structure::resolve_node(&root, at.route())?;
        let path = operation_step::<Conn1, LogicalPath, _, _>(root.into_parts(), address, false)?;
        let link = operation_step::<LogicalPath, LinkPath, _, _>(path.child, path.below, true)?;
        let list_pat![recovery] = link.child.children.into_mut();
        Some(crate::call::tests::link::LinkFields {
            key: link.key?,
            planner: &mut link.child.data.planner,
            core: &mut link.child.data.link_core,
            sent: &mut link.data.sent_records,
            keys: &path.data.keys,
            congestion: recovery.as_mut().map(|node| &mut node.data.congestion),
        })
    }
}

fn link_at(path: u32, link: u32) -> KeyAddress<Conn1, LinkPath> {
    KeyAddress::below::<LogicalPath, _, _>(
        PathKey(path),
        KeyAddress::child::<LinkPath, _>(LinkId(link)),
    )
}

/// The topology and borrowed initial values of `tree_one`.
fn walk_driver() -> Driver<WalkComposition> {
    let mut driver = Driver::<WalkComposition>::new(
        TestClock {
            last: Duration::from_secs(10),
        },
        (),
        list![CoreArgs, LossArgs { window: 0 }, WatchArgs],
        0,
    );
    let core = test_core(&mut driver);
    for (path, links) in [(10, &[1, 2][..]), (20, &[3][..])] {
        let path = PathKey(path);
        core.add::<LogicalPath, _>(nitori_hetero::list![path], (), 0)
            .unwrap();
        for &link in links {
            let key = LinkId(link);
            core.add::<Entry, _>(nitori_hetero::list![path, key], (), 0)
                .unwrap();
            core.add::<LinkPath, _>(nitori_hetero::list![path, key], 0, 0)
                .unwrap();
            if link != 2 {
                core.add::<Recovery, _>(nitori_hetero::list![path, key], (), 0)
                    .unwrap();
            }
        }
    }
    // The constructors leave each entry at zero credit.
    for (_, path) in core.root.children.0.iter_mut() {
        for (id, entry) in path.children.0.iter_mut() {
            entry.data.credit.available = 10 * id.0;
        }
    }
    take_log();
    driver
}

#[test]
fn two_anchors_over_one_kind() {
    let mut driver = walk_driver();
    let got = driver
        .operate_named()
        .two_anchors_over_one_kind(&link_at(10, 1), |loan| {
            let path: Vec<_> = loan
                .near
                .iter()
                .map(|&(key, p)| (*key, p.next_pn))
                .collect();
            let conn: Vec<_> = loan
                .all
                .iter()
                .map(|&((path, link), p)| ((*path, *link), p.next_pn))
                .collect();
            (path, conn)
        })
        .unwrap();
    assert_eq!(
        got,
        Some((
            vec![(LinkId(1), 100), (LinkId(2), 200)],
            vec![
                ((PathKey(10), LinkId(1)), 100),
                ((PathKey(10), LinkId(2)), 200),
                ((PathKey(20), LinkId(3)), 300)
            ]
        ))
    );
}

#[test]
fn a_lend_point_missing_on_the_way_down() {
    let mut driver = walk_driver();
    let got = driver
        .operate_named()
        .a_lend_point_missing_on_the_way_down(&link_at(30, 1), |_| ())
        .unwrap();
    assert_eq!(got, None);
}

#[test]
fn nested_unders_at_and_above_each_member() {
    let mut driver = walk_driver();
    let got = driver
        .operate_named()
        .nested_unders_at_and_above_each_member(&KeyAddress::here(), |loan| {
            loan.iter()
                .map(|path| {
                    let _ = path.records;
                    (*path.key, path.near().len(), path.all.len())
                })
                .collect::<Vec<_>>()
        })
        .unwrap();
    assert_eq!(got, Some(vec![(PathKey(10), 2, 3), (PathKey(20), 1, 3)]));
}

#[test]
fn nested_unders_one_member_at_a_time() {
    let mut driver = walk_driver();
    let got = driver
        .operate_named()
        .nested_unders_one_member_at_a_time(&KeyAddress::here(), |loan| {
            loan.iter()
                .map(|path| {
                    (
                        *path.key,
                        path.near().map(|(key, _)| *key).collect::<Vec<_>>(),
                        path.all.len(),
                    )
                })
                .collect::<Vec<_>>()
        })
        .unwrap();
    assert_eq!(
        got,
        Some(vec![
            (PathKey(10), vec![LinkId(1), LinkId(2)], 3),
            (PathKey(20), vec![LinkId(3)], 3)
        ])
    );
}

#[test]
fn a_plus_at_each_member_reads_above_it() {
    let mut driver = walk_driver();
    let got = driver
        .operate_named()
        .a_plus_at_each_member_reads_above_it(&KeyAddress::here(), |mut loan| {
            let mut seen = Vec::new();
            loan.for_each_path(|key, _records, links| seen.push((key, links.len())));
            seen
        })
        .unwrap();
    assert_eq!(got, Some(vec![(PathKey(10), 3), (PathKey(20), 3)]));
}

#[test]
fn a_plus_one_member_at_a_time_reads_above_it() {
    let mut driver = walk_driver();
    let got = driver
        .operate_named()
        .a_plus_one_member_at_a_time_reads_above_it(&KeyAddress::here(), |mut loan| {
            let mut seen = Vec::new();
            loan.for_each_path(|key, _records, links| seen.push((key, links.len())));
            seen
        })
        .unwrap();
    assert_eq!(got, Some(vec![(PathKey(10), 3), (PathKey(20), 3)]));
}

/// The shares from a link and its matching entry.
struct LinkCredit<'a> {
    key: LinkId,
    link: &'a LinkCore,
    credit: &'a Credit,
}

#[test]
fn a_locator_above_each_member_in_a_plus() {
    let mut driver = walk_driver();
    let got = driver
        .operate_named()
        .a_locator_above_each_member_in_a_plus(&KeyAddress::here(), |loans| {
            loans
                .iter()
                .map(|loan| {
                    let _ = loan.link;
                    (loan.key, loan.credit.available)
                })
                .collect::<Vec<_>>()
        })
        .unwrap();
    assert_eq!(
        got,
        Some(vec![(LinkId(1), 10), (LinkId(2), 20), (LinkId(3), 30)])
    );
}

#[test]
fn one_member_at_a_time_takes_above_it_exclusive() {
    let mut driver = walk_driver();
    let got = driver
        .operate_named()
        .one_member_at_a_time_takes_above_it_exclusive(&KeyAddress::here(), |mut loan| {
            let mut seen = Vec::new();
            loan.for_each_path(|key, links| {
                for link in links.iter_mut() {
                    link.rx += 1;
                }
                seen.push((key, links.len()));
            });
            seen
        })
        .unwrap();
    assert_eq!(got, Some(vec![(PathKey(10), 3), (PathKey(20), 3)]));
    let got = driver
        .operate_named()
        .read_link_cores(&KeyAddress::here(), |loans| {
            loans.iter().map(|(_, l)| l.rx).collect::<Vec<_>>()
        })
        .unwrap();
    assert_eq!(got, Some(vec![2, 2, 2]));
}

#[test]
fn on_the_way_up_beside_unders_over_the_same_kinds() {
    let mut driver = walk_driver();
    let got = driver
        .operate_named()
        .on_the_way_up_beside_unders_over_the_same_kinds(&link_at(20, 3), |loan| {
            loan.planner.next_pn += 1;
            loan.records.acked = 7;
            (loan.links.len(), loan.credits.len())
        })
        .unwrap();
    assert_eq!(got, Some((3, 3)));
    let got = driver
        .operate_named()
        .read_planners_and_records(&KeyAddress::here(), |loan| {
            let planners: Vec<_> = loan.planners.iter().map(|(_, p)| p.next_pn).collect();
            let records: Vec<_> = loan.records.iter().map(|(_, r)| r.acked).collect();
            (planners, records)
        })
        .unwrap();
    assert_eq!(got, Some((vec![100, 200, 301], vec![0, 7])));
}

#[test]
fn on_the_way_up_in_a_plus_beside_an_under() {
    let mut driver = walk_driver();
    let got = driver
        .operate_named()
        .on_the_way_up_in_a_plus_beside_an_under(&link_at(10, 2), |mut loan| {
            loan.planner().next_pn += 1;
            loan.links().len()
        })
        .unwrap();
    assert_eq!(got, Some(3));
    let got = driver
        .operate_named()
        .read_planners(&KeyAddress::here(), |planners| {
            planners.iter().map(|(_, p)| p.next_pn).collect::<Vec<_>>()
        })
        .unwrap();
    assert_eq!(got, Some(vec![100, 201, 300]));
}

#[test]
fn an_anchor_inside_above_the_one_outside() {
    let mut driver = walk_driver();
    let got = driver
        .operate_named()
        .an_anchor_inside_above_the_one_outside(&link_at(10, 1), |loan| {
            loan.near
                .iter()
                .map(|&(key, _)| (*key, loan.all.len()))
                .collect::<Vec<_>>()
        })
        .unwrap();
    assert_eq!(got, Some(vec![(LinkId(1), 3), (LinkId(2), 3)]));
}

#[test]
fn nested_unders_lent_at_a_link() {
    let mut driver = walk_driver();
    let got = driver
        .operate_named()
        .nested_unders_lent_at_a_link(&link_at(10, 1), |loan| {
            loan.iter()
                .map(|path| {
                    let _ = path.records;
                    (*path.key, path.near().len(), path.all.len())
                })
                .collect::<Vec<_>>()
        })
        .unwrap();
    assert_eq!(got, Some(vec![(PathKey(10), 2, 3), (PathKey(20), 1, 3)]));
}

#[test]
fn members_resolve_distinct_wakers_and_repeat_shared_borrows() {
    let mut driver = walk_driver();
    let at = link_at(10, 1);
    let (here, root) = driver
        .operate(&at, |view| {
            (view.wakers.planner, view.parent.parent.wakers.conn_core)
        })
        .unwrap()
        .unwrap();
    let same_keys = driver
        .operate_named()
        .shared_keys(&at, |mut loan| {
            let fields = loan.read();
            core::ptr::eq(fields.first, fields.second)
        })
        .unwrap();
    assert_eq!(same_keys, Some(true));

    let twice = driver
        .operate_named()
        .waker_reborrows(&at, |mut batch| {
            (batch.first(|waker| waker), batch.again(|waker| waker))
        })
        .unwrap();
    assert_eq!(twice, Some((here, here)));

    let members = driver
        .operate_named()
        .member_wakers(&KeyAddress::here(), |wakers| wakers)
        .unwrap()
        .unwrap();
    assert_eq!(members.len(), 3);
    assert_eq!(members[0], (PathKey(10), LinkId(1), here));
    assert_ne!(members[1].2, here);
    assert_ne!(members[2].2, here);
    assert_ne!(members[1].2, members[2].2);
    assert!(members.iter().all(|(_, _, waker)| *waker != root));
}

#[test]
fn names_separate_own_ancestors_and_descendants_from_other_branches() {
    let mut driver = walk_driver();
    let key = LinkId(1);
    test_core(&mut driver)
        .add::<LinkPath, _>(list![PathKey(20), key], 0, 0)
        .unwrap();
    let own_path = KeyAddress::<Conn1, Conn1>::child::<LogicalPath, _>(PathKey(10));

    let below = driver
        .operate_named()
        .descend_to_links(&own_path, |mut links| {
            let (mut own, other) = links.split_own();
            for (_, core) in own.iter_mut() {
                core.rx += 1;
            }
            assert_eq!(
                own.keys().copied().collect::<Vec<_>>(),
                [(PathKey(10), key), (PathKey(10), LinkId(2))]
            );
            assert_eq!(
                other.keys().copied().collect::<Vec<_>>(),
                [(PathKey(20), LinkId(3)), (PathKey(20), key)]
            );
            assert!(other.iter().all(|(_, core)| core.rx == 0));
        });
    assert_eq!(below, Ok(Some(())));

    let above = driver
        .operate_named()
        .ascend_to_paths(&link_at(20, 1), |mut paths| {
            let (mut own, other) = paths.split_own();
            own.get_mut(&PathKey(20)).unwrap().acked = 7;
            assert_eq!(own.keys().copied().collect::<Vec<_>>(), [PathKey(20)]);
            assert_eq!(other.keys().copied().collect::<Vec<_>>(), [PathKey(10)]);
            assert_eq!(other.get(&PathKey(10)).unwrap().acked, 0);
        });
    assert_eq!(above, Ok(Some(())));
    assert_eq!(
        driver.operate(&link_at(20, 1), |view| (
            view.link_core.rx,
            view.parent.sent_records.acked
        )),
        Ok(Some((0, 7))),
    );
    assert_eq!(
        driver.operate(&link_at(10, 1), |view| view.link_core.rx),
        Ok(Some(1))
    );
}
