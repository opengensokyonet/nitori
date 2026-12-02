//! The timer part among other parts: it has a number, so a component can
//! find another part's arguments, and the composition can have its own
//! list of contributions.
#![feature(impl_trait_in_assoc_type)]
#[macro_use]
mod common;

use std::{future::Future, pin::Pin, task::Context};

use nitori_driver::{
    capability::{Contribute, ContributionOf, EachRun, PartContribution},
    component::{ArgsOf, Build, Component, FindArgs, Part, PartList, part_args},
    composition,
    driver::{Driver, ShortContribution, ViewField},
    export_needs,
    id::Numbered,
    need::{Pos, View},
    nitori_hetero::{List, list, list::List0},
    part,
    request::NodeRequest,
    structure::KeyAddress,
};

use common::*;

/// The part whose component reads its own arguments and another part's.
#[derive(Numbered)]
pub struct Base;
part! {
    impl<L> Part<L> for Base {
        type Args = u64;
        components [Leaf: [Reads]];
    }
}
/// The part whose arguments are read.
#[derive(Numbered)]
pub struct Other;
part! {
    impl<L> Part<L> for Other {
        type Args = u32;
        components [];
    }
}
/// A leaf's component: what it was handed, and what it found.
#[derive(Numbered)]
pub struct Reads {
    own: u64,
    other: Option<u32>,
}
#[export_needs]
impl<L: PartList<L> + FindArgs<Other, L>> Build<Base, L, Leaf> for Reads {
    type BuildNeeds = List![];

    fn build<P: Pos>(_: &mut (), own: &u64, args: &ArgsOf<L>, _: View<'_, List0, P>) -> Self {
        Reads {
            own: *own,
            other: part_args::<Other, L>(args).copied(),
        }
    }
}

#[export_needs]
impl<L: PartList<L> + FindArgs<Other, L>> Component<Base, L, Leaf> for Reads {
    type Needs = List![];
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

type TallyHandle = ShortContribution<Tally, ContributionOf<Other, Tally, Q>>;

macro_rules! tally_operation {
    (operations [$($callback:tt)+] ($($state:tt)*) ()) => {
        $($callback)+! { $($state)* => [
            scoped tally [TallyPlan] [TallyHandle] on [Top] {
                |_root, _at, _context| { Some(TallyHandle::HANDLE) }
            }
        ] }
    };
}

struct Q;
composition! {
    impl for Q: Top, FakeClock, Level, List![PartContribution<Other, Tally, OtherTally>];
    parts [Base, Other, nitori_driver_timer::Part<Q>];
    views {
        RootView for Top;
        LeafView for Leaf under Top key u32;
    }
    handlers [Top: Adding];
    operations Operations { [tally_operation]() }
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
        .operate(&leaf(1), |view| {
            let reads = ViewField::<Reads>::field(&view);
            (reads.own, reads.other)
        })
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
