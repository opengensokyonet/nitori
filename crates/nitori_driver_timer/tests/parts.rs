//! The timer part among other parts: it has a number, so a component can
//! find another part's arguments, and the composition can have its own
//! list of contributions.
#![feature(impl_trait_in_assoc_type)]
mod common;

use std::{future::Future, pin::Pin, task::Context};

use nitori_driver::{
    call::{NoNeeds, PartsOf},
    capability::{Contribute, ContributionOf, EachRun, PartContribution},
    component::{ArgsOf, Build, Component, FindArgs, Part, PartList, part_args},
    composition,
    driver::{Driver, ShortContribution},
    id::Numbered,
    need::{EmptyPos, Pos, View},
    nitori_hetero::{List, list, list::List0, list_pat},
    request::NodeRequest,
    structure::{KeyAddress, Share},
};

use common::*;

/// The part whose component reads its own arguments and another part's.
#[derive(Numbered)]
pub struct Base;
impl<L> Part<L> for Base {
    type Args = u64;
    type Shares = List![Share<Leaf, List![Reads]>];
}
/// The part whose arguments are read.
#[derive(Numbered)]
pub struct Other;
impl<L> Part<L> for Other {
    type Args = u32;
}
/// A leaf's component: what it was handed, and what it found.
#[derive(Numbered)]
pub struct Reads {
    own: u64,
    other: Option<u32>,
}
impl<L: PartList<L> + FindArgs<Other, L>> Build<Base, L, Leaf> for Reads {
    type BuildNeeds = List0;

    fn build<P: Pos>(_: &mut (), own: &u64, args: &ArgsOf<L>, _: View<'_, List0, P>) -> Self {
        Reads {
            own: *own,
            other: part_args::<Other, L>(args).copied(),
        }
    }
}

impl<L: PartList<L> + FindArgs<Other, L>> Component<Base, L, Leaf> for Reads {
    type Needs = List0;
}

/// A family, and what the composition's list gives for `Other`.
#[derive(Numbered)]
pub struct Tally;
pub struct OtherTally;
impl Contribute<Tally> for OtherTally {
    type Needs = List0;
}
impl EachRun<Tally, u32> for OtherTally {
    fn each_run<P: Pos>(_: View<'_, Self::Needs, P>, count: &mut u32) {
        *count += 1;
    }
}

type TimerPart = nitori_driver_timer::Part<Q>;
type Table = nitori_driver_timer::TimerTable<FakeClock, Level>;
type TallyHandle = ShortContribution<Tally, ContributionOf<Other, Tally, Q>>;

macro_rules! parts_fields {
    ([$($callback:tt)+] ($($state:tt)*) (empty)) => {
        $($callback)+! { $($state)* => [] }
    };
    ([$($callback:tt)+] ($($state:tt)*) (leaf)) => {
        $($callback)+! { $($state)* => [reads: Reads] }
    };
    (operations [$($callback:tt)+] ($($state:tt)*) ()) => {
        $($callback)+! { $($state)* => [
            component [TimerState] [TimerLoan] owner [TimerPart] state [Table]
                on [Top] from [RootView<'a>] output [list] {
                    lend TimerFields { mut timers: Table }
                }
            component [ReadsState] [ReadsLoan] owner [Base] state [Reads]
                on [Leaf] from [LeafView<'a>] output [list] {
                    lend ReadFields { mut reads: Reads }
                }
            build root [BuildRoot] on [Top] {
                |start, args| {
                    let list_pat![_, _, own] = args;
                    let timers = <Table as Build<TimerPart, PartsOf<Q>, Top>>::build::<EmptyPos>(
                        start, own, args, List0,
                    );
                    RootStorage::from_fields(timers)
                }
            }
            build child [BuildLeaf] on [Leaf] {
                |_root, _at, start, args, _context| {
                    let list_pat![own, _, _] = args;
                    let reads = <Reads as Build<Base, PartsOf<Q>, Leaf>>::build::<EmptyPos>(
                        start, own, args, List0,
                    );
                    Some(LeafStorage::from_fields(reads))
                }
            }
            scoped tally [TallyPlan] [TallyHandle] on [Top] {
                |_root, _at, _context| { Some(TallyHandle::HANDLE) }
            }
        ] }
    };
}

struct Q;
composition! {
    impl for Q: Top, List![Base, Other, TimerPart], FakeClock, Level,
        List![PartContribution<Other, Tally, OtherTally>];
    root_view RootView, RootWakers from RootStorage { [nitori_driver_timer::__timer_root_view](Q) }
    operations Operations { [nitori_driver_timer::__timer_operations](Q), [parts_fields]() }
    node_views {
        LeafView, LeafWakers for [Leaf] from LeafStorage
            via [[Top => Leaf; RootView]] { [parts_fields](leaf) }
    }
    component_rows Rows {
        RootStorage for [Top] { [parts_fields](empty), [parts_fields](empty), [nitori_driver_timer::__timer_root_view](Q) }
        LeafStorage for [Leaf] { [parts_fields](leaf), [parts_fields](empty), [parts_fields](empty) }
    }
    kind_tables Pack, Tables {
        root: Top [(), ()] handler [NoNeeds] components [TimerState],
        leaf: Leaf [(), ()] handler [NoNeeds] components [ReadsState] build [BuildLeaf],
    }
    root_build [BuildRoot]
}

#[test]
fn timer_part_with_part_args_and_listed_contributions() {
    let clock = FakeClock::default();
    let mut d = Driver::<Q>::new(clock, (), list![7, 9, ()], Level::Low);
    d.operate(&KeyAddress::here(), |view| {
        view.requests.push(NodeRequest::new(KeyAddress::here(), 1));
    })
    .unwrap()
    .unwrap();
    let (_, w) = outer();
    let _ = Pin::new(&mut d).poll(&mut Context::from_waker(&w));
    let read = d
        .operate(&leaf(1), |view| (view.reads.own, view.reads.other))
        .unwrap()
        .unwrap();
    assert_eq!(read, (7, Some(9)));
    let tally = d
        .operate_named()
        .tally(&KeyAddress::here(), |handle| {
            let mut count = 0;
            handle.each(List0, &mut count);
            count
        })
        .unwrap();
    assert_eq!(tally, Some(1));
}
