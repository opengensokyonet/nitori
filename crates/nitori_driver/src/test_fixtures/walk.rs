//! What a named operation lends along its route and below each anchor.
#![allow(
    dead_code,
    reason = "only some fields of the generated views are exercised"
)]

use alloc::{vec, vec::Vec};
use core::time::Duration;

use nitori_hetero::{List, list, list_pat};

use super::{fixtures::*, parts::*};
use crate::{
    capability::Capability,
    component::{Held, Part},
    composition,
    driver::{Driver, ScopedOperation, ViewField, child_key_step, child_storage_ref, test_core},
    id::Numbered,
    need::{
        At, Cap, EachChild, Mut, OwnKey, OwnSplit, Pos, Ref, SequentialNeeds, Under, View, WakerOf,
    },
    structure::{KeyAddress, NodeKind, SlotVec},
};

struct WalkComposition;

/// Changes the credit when it is assembled.
struct AddCredit;

#[crate::export_needs]
impl Capability for AddCredit {
    type Needs = Mut<Credit>;
    type Object<'a, P: Pos> = &'a mut Credit;

    fn assemble<'a, P: Pos>(credit: View<'a, Self::Needs, P>) -> &'a mut Credit {
        credit.available += 1000;
        credit
    }
}

fn matching_entry(
    root: &crate::call::RootMut<'_, WalkComposition>,
    route: &crate::structure::KeyRoute<Conn1>,
) -> KeyAddress<Conn1, Entry> {
    let path =
        child_key_step::<Conn1, LogicalPath, _>(route).expect("a fixture link is under a path");
    let link =
        child_key_step::<LogicalPath, LinkPath, _>(path.below).expect("the lend point is a link");
    for (key, node) in child_storage_ref::<Conn1, LogicalPath, _, _>(root).iter() {
        if child_storage_ref::<LogicalPath, Entry, _, _>(node)
            .find(link.key)
            .is_some()
        {
            return KeyAddress::below::<LogicalPath, _, _>(
                *key,
                KeyAddress::child::<Entry, _>(*link.key),
            );
        }
    }
    panic!("each fixture link has an entry under its link ID");
}

composition! {
    impl for WalkComposition: Conn1, TestClock, u8;
    parts [Core, Loss, Watch];
    views {
        WalkRootView for Conn1;
        WalkPathView for LogicalPath under Conn1 key PathKey;
        WalkEntryView for Entry under LogicalPath key LinkId;
        WalkLinkView for LinkPath under LogicalPath key LinkId;
        WalkRecoveryView for Recovery under LinkPath key ();
    }
    handlers [Conn1: super::fixtures::Closing];
    locators {
        [Credit] on [Entry] => matching_entry;
    }
    scoped {
        two_anchors_over_one_kind [TwoAnchors] on [LinkPath]
            needs [List![Under<SentRecords, Ref<Planner>>, Under<ConnCore, Ref<Planner>>]];
        borrow_link_columns [LinkColumns] on [Conn1]
            needs [List![Under<ConnCore, Mut<LinkCore>>, Under<ConnCore, Mut<Planner>>]];
        a_lend_point_missing_on_the_way_down [MissingLendPoint] on [LinkPath]
            needs [Under<ConnCore, Ref<Planner>>];
        nested_unders_at_and_above_each_member [NestedUnders] on [Conn1]
            needs [Under<ConnCore, List![Ref<SentRecords>, Under<SentRecords, Ref<Planner>>, Under<ConnCore, Ref<Planner>>]>];
        nested_unders_one_member_at_a_time [NestedUndersOne] on [Conn1]
            needs [Under<ConnCore, List![Ref<SentRecords>, Under<SentRecords, Ref<Planner>>, Under<ConnCore, Ref<Planner>>]>];
        a_plus_at_each_member_reads_above_it [PlusReadsAbove] on [Conn1]
            needs [Under<ConnCore, List![Mut<SentRecords>, Under<ConnCore, Ref<LinkCore>>]>];
        a_plus_one_member_at_a_time_reads_above_it [PlusReadsAboveOne] on [Conn1]
            needs [List![Under<ConnCore, Mut<SentRecords>>, Under<ConnCore, Ref<LinkCore>>]];
        a_locator_above_each_member_in_a_plus [LocateEntryInPlus] on [Conn1]
            needs [Under<ConnCore, List![OwnKey<LinkId>, Ref<LinkCore>, At<Credit, Ref<Credit>>]>];
        one_member_at_a_time_takes_above_it_exclusive [MutAboveOneAtATime] on [Conn1]
            needs [EachChild<ConnCore, SentRecords, Under<ConnCore, Mut<LinkCore>>>];
        on_the_way_up_beside_unders_over_the_same_kinds [DirectBesideUnders] on [LinkPath]
            needs [List![Mut<Planner>, Mut<SentRecords>, Under<ConnCore, Ref<LinkCore>>, Under<ConnCore, Ref<Credit>>]];
        on_the_way_up_in_a_plus_beside_an_under [PlusBesideUnder] on [LinkPath]
            needs [List![Mut<Planner>, Under<ConnCore, Ref<LinkCore>>]];
        an_anchor_inside_above_the_one_outside [NestedAnchorAbove] on [LinkPath]
            needs [Under<SentRecords, List![Ref<LinkCore>, Under<ConnCore, Ref<Planner>>]>];
        nested_unders_lent_at_a_link [NestedUndersAtLink] on [LinkPath]
            needs [Under<ConnCore, List![Ref<SentRecords>, Under<SentRecords, Ref<Planner>>, Under<ConnCore, Ref<Planner>>]>];
        read_link_cores [ReadLinkCores] on [Conn1] needs [Under<ConnCore, Ref<LinkCore>>];
        read_planners_and_records [ReadPlannersAndRecords] on [Conn1]
            needs [List![Under<ConnCore, Ref<Planner>>, Under<ConnCore, Ref<SentRecords>>]];
        shared_keys [SharedKeys] on [LinkPath] needs [List![Ref<Keys>, Ref<Keys>]];
        row_beside_an_under_below_it [RowAndBelow] on [LinkPath]
            needs [List![Mut<LinkCore>, Under<LinkCore, Mut<Congestion>>]];
        members_below_the_lend_point [BelowLink] on [LinkPath] needs [Under<LinkCore, Mut<Congestion>>];
        row_above_beside_an_under_above [RowsAbove] on [LinkPath]
            needs [List![Mut<ConnCore>, Under<SentRecords, Mut<Credit>>]];
        row_beside_a_capability_above_it [RowAndCapabilityAbove] on [LinkPath]
            needs [List![Mut<LinkCore>, Under<SentRecords, List![Ref<LinkLimit>, Cap<AddCredit>]>]];
        waker_reborrows [WakerReborrows] on [LinkPath]
            needs [SequentialNeeds<List![WakerOf<Planner>, WakerOf<Planner>]>];
        descend_to_links [DescendToLinks] on [LogicalPath] needs [Under<ConnCore, Mut<LinkCore>>];
        ascend_to_paths [AscendToPaths] on [LinkPath] needs [Under<ConnCore, Mut<SentRecords>>];
        member_wakers [MemberWakers] on [Conn1] needs [Under<ConnCore, WakerOf<Planner>>];
        read_planners [ReadPlanners] on [Conn1] needs [Under<ConnCore, Ref<Planner>>];
    }
    check_points;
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
    for (path, links) in [(10, &[1, 2][..]), (20, &[3][..])] {
        for &link in links {
            let entry = KeyAddress::<Conn1, Conn1>::below::<LogicalPath, _, _>(
                PathKey(path),
                KeyAddress::child::<Entry, _>(LinkId(link)),
            );
            driver
                .operate(&entry, |mut row| {
                    ViewField::<Credit>::field_mut(&mut row).available = 10 * link;
                })
                .unwrap()
                .unwrap();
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
        .two_anchors_over_one_kind(&link_at(10, 1), |list_pat![near, all]| {
            let path: Vec<_> = near.iter().map(|(key, p)| (*key, p.next_pn)).collect();
            let conn: Vec<_> = all
                .iter()
                .map(|(list_pat![path, link], p)| ((*path, *link), p.next_pn))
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
fn keyed_unders_can_mutably_borrow_different_columns_of_the_same_members() {
    let mut driver = walk_driver();
    let lent = driver
        .operate_named()
        .borrow_link_columns(&KeyAddress::here(), |list_pat![mut links, mut planners]| {
            assert_eq!(links.len(), 3);
            assert_eq!(planners.len(), 3);
            for (key, core) in links.iter_mut() {
                core.rx += 1;
                planners.get_mut(key).unwrap().next_pn += u64::from(core.rx);
            }
        })
        .unwrap();
    assert_eq!(lent, Some(()));

    for (path, link, next_pn) in [(10, 1, 101), (10, 2, 201), (20, 3, 301)] {
        let state = driver.operate(&link_at(path, link), |view| {
            (
                ViewField::<LinkCore>::field(&view).rx,
                ViewField::<Planner>::field(&view).next_pn,
            )
        });
        assert_eq!(state, Ok(Some((1, next_pn))));
    }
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

/// `operate_named` resolves the address before it calls a plan. Here the
/// plans run alone, so `None` is their own answer.
fn lends<K, Plan>(driver: &mut Driver<WalkComposition>, at: &KeyAddress<Conn1, K>) -> bool
where
    K: NodeKind,
    Plan: ScopedOperation<WalkComposition, K>,
{
    let core = test_core(driver);
    Plan::lend(core.root.view_root_mut(), at, &mut core.cx, |_| ()).is_some()
}

#[test]
fn a_plan_run_alone_lends_nothing_at_a_missing_node() {
    let mut driver = walk_driver();
    let mut at_link = |at: KeyAddress<Conn1, LinkPath>| {
        [
            lends::<_, TwoAnchors>(&mut driver, &at),
            lends::<_, MissingLendPoint>(&mut driver, &at),
            lends::<_, DirectBesideUnders>(&mut driver, &at),
            lends::<_, PlusBesideUnder>(&mut driver, &at),
            lends::<_, NestedAnchorAbove>(&mut driver, &at),
            lends::<_, NestedUndersAtLink>(&mut driver, &at),
            lends::<_, SharedKeys>(&mut driver, &at),
            lends::<_, WakerReborrows>(&mut driver, &at),
            lends::<_, AscendToPaths>(&mut driver, &at),
            lends::<_, RowAndBelow>(&mut driver, &at),
            lends::<_, BelowLink>(&mut driver, &at),
            lends::<_, RowsAbove>(&mut driver, &at),
        ]
    };
    assert_eq!(at_link(link_at(10, 1)), [true; 12]);
    // The path is missing, then only the link.
    assert_eq!(at_link(link_at(30, 1)), [false; 12]);
    assert_eq!(at_link(link_at(10, 9)), [false; 12]);

    let path = |key| KeyAddress::<Conn1, Conn1>::child::<LogicalPath, _>(PathKey(key));
    assert!(lends::<_, DescendToLinks>(&mut driver, &path(10)));
    assert!(!lends::<_, DescendToLinks>(&mut driver, &path(30)));
}

#[test]
fn a_plan_run_alone_at_a_missing_node_assembles_nothing_above_it() {
    let mut driver = walk_driver();
    let entry = KeyAddress::<Conn1, Conn1>::below::<LogicalPath, _, _>(
        PathKey(10),
        KeyAddress::child::<Entry, _>(LinkId(1)),
    );
    let available = |driver: &mut Driver<_>| {
        driver
            .operate(&entry, |row| ViewField::<Credit>::field(&row).available)
            .unwrap()
    };
    // The path is there and the link is not.
    assert!(!lends::<_, RowAndCapabilityAbove>(
        &mut driver,
        &link_at(10, 9)
    ));
    assert_eq!(available(&mut driver), Some(10));
    assert!(lends::<_, RowAndCapabilityAbove>(
        &mut driver,
        &link_at(10, 1)
    ));
    assert_eq!(available(&mut driver), Some(1010));
}

#[test]
fn nested_unders_at_and_above_each_member() {
    let mut driver = walk_driver();
    let got = driver
        .operate_named()
        .nested_unders_at_and_above_each_member(&KeyAddress::here(), |loan| {
            loan.iter()
                .map(|(key, list_pat![_records, near, all])| (*key, near.len(), all.len()))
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
                .map(|(key, list_pat![_records, near, all])| {
                    (*key, near.keys().copied().collect::<Vec<_>>(), all.len())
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
        .a_plus_at_each_member_reads_above_it(&KeyAddress::here(), |loan| {
            loan.iter()
                .map(|(key, list_pat![_records, links])| (*key, links.len()))
                .collect::<Vec<_>>()
        })
        .unwrap();
    assert_eq!(got, Some(vec![(PathKey(10), 3), (PathKey(20), 3)]));
}

#[test]
fn a_plus_one_member_at_a_time_reads_above_it() {
    let mut driver = walk_driver();
    let got = driver
        .operate_named()
        .a_plus_one_member_at_a_time_reads_above_it(
            &KeyAddress::here(),
            |list_pat![mut records, links]| {
                records
                    .iter_mut()
                    .map(|(&key, _records)| (key, links.len()))
                    .collect::<Vec<_>>()
            },
        )
        .unwrap();
    assert_eq!(got, Some(vec![(PathKey(10), 3), (PathKey(20), 3)]));
}

#[test]
fn a_locator_above_each_member_in_a_plus() {
    let mut driver = walk_driver();
    let got = driver
        .operate_named()
        .a_locator_above_each_member_in_a_plus(&KeyAddress::here(), |loans| {
            loans
                .iter()
                .map(|(_, list_pat![key, _link, credit])| (*key, credit.available))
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
        .one_member_at_a_time_takes_above_it_exclusive(&KeyAddress::here(), |mut paths| {
            let mut seen = Vec::new();
            paths.for_each_mut(|&key, mut links| {
                for (_, link) in links.iter_mut() {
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
        .on_the_way_up_beside_unders_over_the_same_kinds(
            &link_at(20, 3),
            |list_pat![planner, records, links, credits]| {
                planner.next_pn += 1;
                records.acked = 7;
                (links.len(), credits.len())
            },
        )
        .unwrap();
    assert_eq!(got, Some((3, 3)));
    let got = driver
        .operate_named()
        .read_planners_and_records(&KeyAddress::here(), |list_pat![planners, records]| {
            let planners: Vec<_> = planners.iter().map(|(_, p)| p.next_pn).collect();
            let records: Vec<_> = records.iter().map(|(_, r)| r.acked).collect();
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
        .on_the_way_up_in_a_plus_beside_an_under(&link_at(10, 2), |list_pat![planner, links]| {
            planner.next_pn += 1;
            links.len()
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
            loan.iter()
                .map(|(key, list_pat![_link, all])| (*key, all.len()))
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
                .map(|(key, list_pat![_records, near, all])| (*key, near.len(), all.len()))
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
            (
                ViewField::<Planner>::waker(&view),
                ViewField::<ConnCore>::waker(&view),
            )
        })
        .unwrap()
        .unwrap();
    let same_keys = driver
        .operate_named()
        .shared_keys(&at, |list_pat![first, second]| core::ptr::eq(first, second))
        .unwrap();
    assert_eq!(same_keys, Some(true));

    let twice = driver
        .operate_named()
        .waker_reborrows(&at, |sequence| {
            let (first, sequence) = sequence.next(core::convert::identity);
            let (again, _) = sequence.next(core::convert::identity);
            (first, again)
        })
        .unwrap();
    assert_eq!(twice, Some((here, here)));

    let members = driver
        .operate_named()
        .member_wakers(&KeyAddress::here(), |wakers| {
            wakers
                .iter()
                .map(|(list_pat![path, link], waker)| (*path, *link, *waker))
                .collect::<Vec<_>>()
        })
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
            let OwnSplit {
                mut own,
                others: other,
            } = links.split_own();
            for (_, core) in own.iter_mut() {
                core.rx += 1;
            }
            assert_eq!(
                own.keys()
                    .map(|list_pat![path, key]| (*path, *key))
                    .collect::<Vec<_>>(),
                [(PathKey(10), key), (PathKey(10), LinkId(2))]
            );
            assert_eq!(
                other
                    .keys()
                    .map(|list_pat![path, key]| (*path, *key))
                    .collect::<Vec<_>>(),
                [(PathKey(20), LinkId(3)), (PathKey(20), key)]
            );
            assert!(other.iter().all(|(_, core)| core.rx == 0));
        });
    assert_eq!(below, Ok(Some(())));

    let above = driver
        .operate_named()
        .ascend_to_paths(&link_at(20, 1), |mut paths| {
            let OwnSplit {
                mut own,
                others: other,
            } = paths.split_own();
            own.get_mut(&PathKey(20)).unwrap().acked = 7;
            assert_eq!(own.keys().copied().collect::<Vec<_>>(), [PathKey(20)]);
            assert_eq!(other.keys().copied().collect::<Vec<_>>(), [PathKey(10)]);
            assert_eq!(other.get(&PathKey(10)).unwrap().acked, 0);
        });
    assert_eq!(above, Ok(Some(())));
    assert_eq!(
        driver.operate(&link_at(20, 1), |view| (
            ViewField::<LinkCore>::field(&view).rx,
            ViewField::<SentRecords>::field(&view).acked
        )),
        Ok(Some((0, 7))),
    );
    assert_eq!(
        driver.operate(&link_at(10, 1), |view| ViewField::<LinkCore>::field(&view)
            .rx),
        Ok(Some(1))
    );
}

#[derive(Clone, Debug)]
struct EntryKey {
    id: u32,
    label: &'static str,
}

impl PartialEq for EntryKey {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl Eq for EntryKey {}

#[derive(Numbered)]
struct SingletonRoot;

impl NodeKind for SingletonRoot {
    type Children = List![SlotVec<EntryKey, Entry>, SlotVec<PathKey, Recovery>];
}

#[derive(Numbered)]
struct SingletonPart;

crate::part! {
    impl<L> Part<L> for SingletonPart {
        type Args = ();
        components [SingletonRoot: [ConnCore], Entry: [Credit], Recovery: [SentRecords]];
    }
}

struct SingletonComposition;

composition! {
    impl for SingletonComposition: SingletonRoot, TestClock, u8;
    parts [SingletonPart];
    views {
        SingletonRootView for SingletonRoot;
        SingletonEntryView for Entry under SingletonRoot key EntryKey;
        SingletonRecoveryView for Recovery under SingletonRoot key PathKey;
    }
    scoped {
        read_entry_keys [ReadEntryKeys] on [Entry] needs [Under<ConnCore, Ref<Credit>>];
        entry_and_recovery [EntryAndRecovery] on [SingletonRoot]
            needs [Under<ConnCore, List![Ref<Credit>, Under<ConnCore, Ref<SentRecords>>]>];
    }
}

fn singleton_driver() -> Driver<SingletonComposition> {
    let mut driver = Driver::<SingletonComposition>::new(
        TestClock {
            last: Duration::from_secs(10),
        },
        (),
        list![()],
        0,
    );
    let core = test_core(&mut driver);
    core.add::<Entry, _>(
        list![EntryKey {
            id: 1,
            label: "stored",
        }],
        (),
        0,
    )
    .unwrap();
    core.add::<Recovery, _>(list![PathKey(2)], (), 0).unwrap();
    driver
}

#[test]
fn singleton_under_yields_the_stored_key_for_its_lend_point() {
    let mut driver = singleton_driver();
    let at = KeyAddress::<SingletonRoot, SingletonRoot>::child::<Entry, _>(EntryKey {
        id: 1,
        label: "address",
    });
    let label = driver
        .operate_named()
        .read_entry_keys(&at, |entries| entries.keys().next().unwrap().label)
        .unwrap();
    assert_eq!(label, Some("stored"));
}

#[test]
fn nested_singleton_under_uses_its_enclosing_member_as_lend_point() {
    let mut driver = singleton_driver();
    let membership = driver
        .operate_named()
        .entry_and_recovery(&KeyAddress::here(), |mut entries| {
            let (_, list_pat![_, recoveries]) = entries.iter_mut().next().unwrap();
            let OwnSplit { own, others: other } = recoveries.split_own();
            (own.len(), other.keys().copied().collect::<Vec<_>>())
        })
        .unwrap();
    assert_eq!(membership, Some((0, vec![PathKey(2)])));
}
