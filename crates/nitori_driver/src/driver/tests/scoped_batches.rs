//! Named operations that share context and handle optional child state.

extern crate std;

use core::{any::type_name, time::Duration};
use std::panic::{AssertUnwindSafe, catch_unwind};

use nitori_hetero::list;

use super::{
    core,
    fixture::{Leaf, Level, QT, Top, TopAsk, clock, notes},
};
use crate::{
    call::{
        Composition, ContextOf, RootMut, RootNode, RootOf, take_wakes,
        tests::{Q1, Q2, cx, link::LinkLoans},
    },
    driver::{
        Driver, OperateError, ScopedOperation, child_storage, operation_step, root_context,
        waker_source,
    },
    need::{ComponentWaker, LentClock, WakeBox},
    request::NodeRequest,
    structure::{KeyAddress, resolve_node},
    test_fixtures::fixtures::{
        Congestion, Conn1, Conn2, LinkId, LinkPath, LogicalPath, Parts, PathKey, Recovery,
        TestClock, same_on_both, tree_one_as_two, tree_two,
    },
};

#[test]
fn named_phases_share_the_clock_and_the_global_request_order() {
    notes();
    let mut driver = Driver::<QT>::new(clock(), (), list![()], Level::Low);
    core(&mut driver)
        .add::<Leaf, _>(list![2], alloc::vec![], Level::Low)
        .unwrap();
    notes();

    let root = KeyAddress::here();
    let leaf = KeyAddress::<Top, Top>::child::<Leaf, _>(2);
    let result = driver.operate_named().request_batch(&root, |mut batch| {
        assert_eq!(
            batch.clock(|clock| {
                let now = clock.now();
                (
                    now,
                    clock.checked_add(now, Duration::from_secs(3)),
                    clock.checked_add(now, Duration::from_secs(11)),
                )
            }),
            Some((Duration::ZERO, Some(Duration::from_secs(3)), None)),
        );
        assert_eq!(
            batch.boxes(|(tops, leaves)| {
                let second_top = tops;
                let second_leaf = leaves;
                tops.push(NodeRequest::new(root.clone(), TopAsk::Note(1)));
                leaves.push(NodeRequest::new(leaf.clone(), 2));
                second_top.push(NodeRequest::new(root.clone(), TopAsk::Note(3)));
                second_leaf.push(NodeRequest::new(leaf.clone(), 4));
            }),
            Some(()),
        );
        assert_eq!(
            batch.leaf(|leaves| leaves.push(NodeRequest::new(leaf.clone(), 5))),
            Some(()),
        );
        assert_eq!(
            batch.boxes(|(tops, _)| tops.push(NodeRequest::new(root.clone(), TopAsk::Note(6)))),
            Some(()),
        );
        assert!(
            notes().is_empty(),
            "the requests wait for the batch to finish"
        );
    });
    assert_eq!(result, Ok(Some(())));
    assert_eq!(
        core(&mut driver).trace,
        [
            (0, 0, true),
            (1, 1, true),
            (2, 0, true),
            (3, 1, true),
            (4, 1, true),
            (5, 0, true),
        ],
    );
    assert_eq!(
        notes(),
        [
            "top Note(1)",
            "leaf 2 asked 2",
            "top Note(3)",
            "leaf 2 asked 4",
            "leaf 2 asked 5",
            "top Note(6)",
        ],
    );
}

struct BrokenLeafPlan;

impl ScopedOperation<QT, Leaf> for BrokenLeafPlan {
    type View<'a> = ();

    fn lend<R>(
        _: RootMut<'_, QT>,
        _: &KeyAddress<Top, Leaf>,
        _: &mut ContextOf<QT>,
        _: impl FnOnce(()) -> R,
    ) -> Option<R> {
        None
    }
}

#[test]
fn a_plan_returning_none_panics_only_for_a_live_node() {
    let mut driver = Driver::<QT>::new(clock(), (), list![()], Level::Low);
    let leaf = KeyAddress::<Top, Top>::child::<Leaf, _>(2);
    assert_eq!(
        driver.run_scoped::<Leaf, BrokenLeafPlan, _>(&leaf, |()| ()),
        Ok(None),
    );

    core(&mut driver)
        .add::<Leaf, _>(list![2], alloc::vec![], Level::Low)
        .unwrap();
    let failure = catch_unwind(AssertUnwindSafe(|| {
        driver.run_scoped::<Leaf, BrokenLeafPlan, _>(&leaf, |()| ())
    }))
    .expect_err("the live leaf's plan failed");
    let message = failure
        .downcast_ref::<alloc::string::String>()
        .expect("the plan diagnostic says which kind and plan failed");
    assert!(message.contains(type_name::<Leaf>()), "{message}");
    assert!(message.contains(type_name::<BrokenLeafPlan>()), "{message}");
    assert_eq!(driver.operate(&leaf, |_| ()), Err(OperateError::Panicked),);
}

pub(super) struct PtoLoan<'a> {
    clock: &'a LentClock<TestClock>,
    wakes: WakeBox<'a, u8>,
    made: u32,
    recovery: Option<(&'a mut Congestion, ComponentWaker)>,
}

fn pto_loan<'a, Q>(
    link: crate::structure::NodeMut<'a, LinkPath, Parts>,
    made: u32,
    context: &'a mut ContextOf<Q>,
) -> PtoLoan<'a>
where
    Q: Composition<Clock = TestClock, Priority = u8>,
{
    let recovery = child_storage::<LinkPath, Recovery, _, _>(link)
        .as_mut()
        .map(|node| {
            let source = waker_source(&node);
            let congestion = &mut node.data.1.0;
            let waker = source.component(congestion);
            (congestion, waker)
        });
    let context = root_context::<Q>(context);
    PtoLoan {
        clock: context.clock,
        wakes: context.wakes,
        made,
        recovery,
    }
}

crate::__compose_scoped_plan! {
    [Q1; pub(super)] [PtoOne] [PtoLoan<'a>] on [LinkPath] {
        |root, at, context| {
            let _: Self = PtoOne;
            let made = root.data().1.0.made;
            let address = resolve_node(&root, at.route())?;
            let path = operation_step::<Conn1, LogicalPath, _, _>(root.into_parts(), address, false)?;
            let link =
                operation_step::<LogicalPath, LinkPath, _, _>(path.child, path.below, false)?;
            Some(pto_loan::<Q1>(link.child, made, context))
        }
    }
}

crate::__compose_scoped_plan! {
    [Q2; pub(super)] [PtoTwo] [PtoLoan<'a>] on [LinkPath] {
        |root, at, context| {
            let made = root.data().1.1.made;
            let address = resolve_node(&root, at.route())?;
            let link = operation_step::<Conn2, LinkPath, _, _>(root.into_parts(), address, false)?;
            Some(pto_loan::<Q2>(link.child, made, context))
        }
    }
}

type PtoResult = (Duration, Option<(u32, Option<Duration>)>);

fn expire<Q, Plan>(
    mut root: RootNode<Q>,
    with: KeyAddress<RootOf<Q>, LinkPath>,
    without: KeyAddress<RootOf<Q>, LinkPath>,
) -> [PtoResult; 2]
where
    Q: LinkLoans + Composition<Clock = TestClock, Priority = u8>,
    for<'a> Plan: ScopedOperation<Q, LinkPath, View<'a> = PtoLoan<'a>>,
{
    Q::link_fields(root.view_root_mut(), &with)
        .unwrap()
        .congestion
        .unwrap()
        .in_flight = 1;
    let absent = Q::link_fields(root.view_root_mut(), &without).unwrap();
    let untouched = (absent.core.rx, absent.planner.next_pn);

    let mut context = cx::<Q>();
    let results = [&with, &without].map(|at| {
        let (now, fired) = Plan::lend(root.view_root_mut(), at, &mut context, |loan| {
            let now = loan.clock.now();
            let fired = loan.recovery.map(|(congestion, waker)| {
                let dropped = core::mem::take(&mut congestion.in_flight);
                let delay = Duration::from_secs(u64::from(loan.made));
                let again = loan.clock.checked_add(now, delay);
                if again.is_some() {
                    loan.wakes.wake(&waker, 1);
                }
                (dropped, again, waker)
            });
            (now, fired)
        })
        .expect("the link path is present");
        let wakes = take_wakes::<Q>(&mut context);
        if let Some((_, _, waker)) = fired {
            assert_eq!(wakes, [(waker, 1)]);
        } else {
            assert!(wakes.is_empty());
        }
        (now, fired.map(|(dropped, again, _)| (dropped, again)))
    });
    assert_eq!(
        Q::link_fields(root.view_root_mut(), &with)
            .unwrap()
            .congestion
            .unwrap()
            .in_flight,
        0,
    );
    let absent = Q::link_fields(root.view_root_mut(), &without).unwrap();
    assert!(absent.congestion.is_none());
    assert_eq!((absent.core.rx, absent.planner.next_pn), untouched);
    results
}

#[test]
fn pto_expiry_drops_in_flight_and_wakes_only_with_recovery() {
    let one_address = |link| {
        KeyAddress::<Conn1, Conn1>::below::<LogicalPath, _, _>(
            PathKey(10),
            KeyAddress::child::<LinkPath, _>(LinkId(link)),
        )
    };
    let two_address = |link| KeyAddress::<Conn2, Conn2>::child::<LinkPath, _>(LinkId(link));
    same_on_both(
        expire::<Q1, PtoOne>(tree_one_as_two(), one_address(1), one_address(2)),
        expire::<Q2, PtoTwo>(tree_two(), two_address(1), two_address(2)),
        [
            (
                Duration::from_secs(1),
                Some((1, Some(Duration::from_secs(8)))),
            ),
            (Duration::from_secs(1), None),
        ],
    );
}
