//! The timer part among other parts: it has a number, so a component can
//! find another part's arguments, and the composition can have its own
//! list of contributions.
#![feature(impl_trait_in_assoc_type)]
#![allow(
    clippy::type_complexity,
    reason = "the fixture exercises the projected timer type in the exported needs"
)]
#[macro_use]
mod common;

use std::{future::Future, pin::Pin, task::Context, time::Duration};

use nitori_driver::{
    call::Composition,
    capability::{Contribute, ContributionOf, EachRun, PartContribution},
    component::{ArgsOf, Build, Component, FindArgs, Part, PartList, part_args},
    composition,
    driver::{Driver, ShortContribution, ViewField},
    export_needs,
    id::Numbered,
    need::{
        ComponentWaker, EachChild, Members, Mut, OwnKey, Pos, SequentialNeeds, Under, View, WakerOf,
    },
    nitori_hetero::{List, list, list::List0, list_pat},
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
        components [Leaf: [Reads, FlatReads]];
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
    projected: Option<ProjectedLoans>,
}

struct ProjectedLoans {
    timer_waker: ComponentWaker,
    under: Vec<(u32, ComponentWaker)>,
    each_child: Vec<(u32, ComponentWaker)>,
}
#[export_needs]
impl<L: PartList<L> + FindArgs<Other, L>> Build<Base, L, Leaf> for Reads {
    type BuildNeeds = List![];

    fn build<P: Pos>(_: &mut (), own: &u64, args: &ArgsOf<L>, _: View<'_, List0, P>) -> Self {
        Reads {
            own: *own,
            other: part_args::<Other, L>(args).copied(),
            projected: None,
        }
    }
}

/// Resolves the test composition type from the part list.
pub trait DriverComposition {
    /// The concrete driver composition used in this test.
    type Composition: Composition<Clock = FakeClock, Priority = Level>;
}

impl<C: Composition<Clock = FakeClock, Priority = Level>, Rows> DriverComposition
    for nitori_driver::structure::PartsWithRows<
        List![Base, Other, nitori_driver_timer::Part<C>],
        Rows,
    >
{
    type Composition = C;
}

#[export_needs]
impl<L: PartList<L> + FindArgs<Other, L> + DriverComposition> Component<Base, L, Leaf> for Reads {
    type Needs = SequentialNeeds<
        List![
            List![
                Mut<
                    nitori_driver_timer::TimerTable<
                        nitori_driver::call::ClockOf<L::Composition>,
                        nitori_driver::call::PriorityOf<L::Composition>,
                    >,
                >,
                WakerOf<Reads>,
                WakerOf<
                    nitori_driver_timer::TimerTable<
                        nitori_driver::call::ClockOf<L::Composition>,
                        nitori_driver::call::PriorityOf<L::Composition>,
                    >,
                >,
            ],
            Under<
                nitori_driver_timer::TimerTable<
                    nitori_driver::call::ClockOf<L::Composition>,
                    nitori_driver::call::PriorityOf<L::Composition>,
                >,
                List![OwnKey<u32>, WakerOf<Reads>],
            >,
            EachChild<
                nitori_driver_timer::TimerTable<
                    nitori_driver::call::ClockOf<L::Composition>,
                    nitori_driver::call::PriorityOf<L::Composition>,
                >,
                Reads,
                List![OwnKey<u32>, WakerOf<Reads>],
            >,
            Mut<Reads>,
        ],
    >;

    fn wake<P: Pos>(sequence: View<'_, Self::Needs, P>) {
        let (timer_waker, sequence) = sequence.next(|list_pat![table, waker, timer_waker]| {
            let at = table.get(&waker).unwrap_or_default() + Duration::from_secs(1);
            table.set(at, &waker, Level::Low);
            timer_waker
        });
        let (under, sequence) = sequence.next(|members| {
            members
                .iter()
                .map(|(_, list_pat![key, waker])| (*key, *waker))
                .collect()
        });
        let (each_child, sequence) = sequence.next(|mut scope| {
            let mut observed = Vec::new();
            scope.for_each_mut(|_, list_pat![key, waker]| observed.push((key, waker)));
            observed
        });
        sequence.next(|reads| {
            reads.projected = Some(ProjectedLoans {
                timer_waker,
                under,
                each_child,
            });
        });
    }
}

/// Test component capturing the timer table waker across build and wake.
#[derive(Numbered)]
pub struct FlatReads {
    built_timer_waker: ComponentWaker,
    lent_timer_waker: Option<ComponentWaker>,
}

#[export_needs]
impl<L: PartList<L> + DriverComposition> Build<Base, L, Leaf> for FlatReads {
    type BuildNeeds = WakerOf<
        nitori_driver_timer::TimerTable<
            nitori_driver::call::ClockOf<L::Composition>,
            nitori_driver::call::PriorityOf<L::Composition>,
        >,
    >;

    fn build<P: Pos>(
        _: &mut (),
        _: &u64,
        _: &ArgsOf<L>,
        timer_waker: View<'_, Self::BuildNeeds, P>,
    ) -> Self {
        Self {
            built_timer_waker: timer_waker,
            lent_timer_waker: None,
        }
    }
}

#[export_needs]
impl<L: PartList<L> + DriverComposition> Component<Base, L, Leaf> for FlatReads {
    type Needs = List![
        Mut<Self>,
        Mut<
            nitori_driver_timer::TimerTable<
                nitori_driver::call::ClockOf<L::Composition>,
                nitori_driver::call::PriorityOf<L::Composition>,
            >,
        >,
        WakerOf<Self>,
        WakerOf<
            nitori_driver_timer::TimerTable<
                nitori_driver::call::ClockOf<L::Composition>,
                nitori_driver::call::PriorityOf<L::Composition>,
            >,
        >,
    ];

    fn wake<P: Pos>(list_pat![reads, table, waker, timer_waker]: View<'_, Self::Needs, P>) {
        let deadline = table.get(&waker).unwrap();
        table.set(deadline + Duration::from_secs(1), &waker, Level::Low);
        reads.lent_timer_waker = Some(timer_waker);
    }
}

/// A family, and what the composition's list gives for `Other`.
#[derive(Numbered)]
pub struct Tally;
/// Test contributor to [`Tally`] from `Other`.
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

struct Q;
composition! {
    impl for Q: Top, FakeClock, Level, List![PartContribution<Other, Tally, OtherTally>];
    parts [Base, Other, nitori_driver_timer::Part<Q>];
    views {
        RootView for Top;
        LeafView for Leaf under Top key u32;
    }
    handlers [Top: Adding];
    scoped {
        tally [TallyPlan] on [Top] needs [List![]];
    }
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
        .tally(&KeyAddress::here(), |List0| {
            let mut count = 0;
            TallyHandle::HANDLE.each(List0, &mut count);
            count
        })
        .unwrap();
    assert_eq!(tally, Some(1));
}

#[test]
fn component_borrows_timer_table_through_its_parts_composition() {
    let mut driver = Driver::<Q>::new(FakeClock::default(), (), list![7, 9, ()], Level::Low);
    driver
        .operate(&KeyAddress::here(), |view| {
            view.requests.push(NodeRequest::new(KeyAddress::here(), 1));
            view.requests.push(NodeRequest::new(KeyAddress::here(), 2));
        })
        .unwrap()
        .unwrap();
    let address = leaf(1);
    driver
        .operate(&address, |mut view| {
            let waker = ViewField::<Reads>::waker(&view);
            ViewField::<Table>::field_mut(&mut view).set(
                Duration::from_secs(5),
                &waker,
                Level::Low,
            );
            view.wakes.wake(&waker, Level::Low);
        })
        .unwrap()
        .unwrap();

    let (_, waker) = outer();
    let _ = Pin::new(&mut driver).poll(&mut Context::from_waker(&waker));

    let expected = [1, 2].map(|key| {
        let waker = driver
            .operate(&leaf(key), |view| ViewField::<Reads>::waker(&view))
            .unwrap()
            .unwrap();
        (key, waker)
    });
    let at = driver
        .operate(&address, |view| {
            let projected = ViewField::<Reads>::field(&view).projected.as_ref().unwrap();
            assert_eq!(projected.timer_waker, ViewField::<Table>::waker(&view));
            assert_eq!(projected.under, expected);
            assert_eq!(projected.each_child, expected);
            ViewField::<Table>::field(&view).get(&ViewField::<Reads>::waker(&view))
        })
        .unwrap();
    assert_eq!(at, Some(Some(Duration::from_secs(6))));
}

#[test]
fn flat_component_and_constructor_borrow_the_projected_timer_table() {
    let mut driver = Driver::<Q>::new(FakeClock::default(), (), list![7, 9, ()], Level::Low);
    driver
        .operate(&KeyAddress::here(), |view| {
            view.requests.push(NodeRequest::new(KeyAddress::here(), 1));
        })
        .unwrap()
        .unwrap();
    let address = leaf(1);
    driver
        .operate(&address, |mut view| {
            let timer_waker = ViewField::<Table>::waker(&view);
            let reads = ViewField::<FlatReads>::field(&view);
            assert_eq!(reads.built_timer_waker, timer_waker);
            assert_eq!(reads.lent_timer_waker, None);

            let waker = ViewField::<FlatReads>::waker(&view);
            ViewField::<Table>::field_mut(&mut view).set(
                Duration::from_secs(5),
                &waker,
                Level::Low,
            );
            view.wakes.wake(&waker, Level::Low);
        })
        .unwrap()
        .unwrap();

    let (_, waker) = outer();
    let _ = Pin::new(&mut driver).poll(&mut Context::from_waker(&waker));

    let at = driver
        .operate(&address, |view| {
            let reads = ViewField::<FlatReads>::field(&view);
            assert_eq!(
                reads.lent_timer_waker,
                Some(ViewField::<Table>::waker(&view))
            );
            ViewField::<Table>::field(&view).get(&ViewField::<FlatReads>::waker(&view))
        })
        .unwrap();
    assert_eq!(at, Some(Some(Duration::from_secs(6))));
}
