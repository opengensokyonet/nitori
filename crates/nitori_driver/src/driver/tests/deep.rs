//! A node moved with nodes below it: their keys in the driver's table
//! move with it, so they are found at the new address and end for it.
//!
//! The structure: `Root { [Mid by u32 { [Arm by u32 { [Bud by u32] }] }] }`;
//! the root is asked to move an arm from a mid to another; a bud keeps a
//! component that notes its end.
#![allow(
    dead_code,
    reason = "the generated views provide fields beyond the moved subtree inspected by this test"
)]
extern crate std;

use alloc::format;

use nitori_hetero::{List, list, list::List0, list_pat};

use super::{
    core,
    fixture::{clock, note, notes},
};
use crate::{
    __migration_composition,
    call::{NoNeeds, PartsOf},
    component::{ArgsOf, Build, Component, ComponentView, EndCause, Part, PartList},
    driver::{Driver, Edit, HandlerFor, child_key_step},
    id::Numbered,
    need::{EmptyPos, OwnKey, Pos, View},
    request::{HandleRequest, NodeRequest},
    structure::{KeyAddress, NodeKind, Share, SlotVec},
    test_fixtures::fixtures::TestClock,
};

#[derive(Numbered)]
pub struct Root;
#[derive(Numbered)]
pub struct Mid;
#[derive(Numbered)]
pub struct Arm;
#[derive(Numbered)]
pub struct Bud;
impl NodeKind for Root {
    type Children = List![SlotVec<u32, Mid>];
    type Request = Shift;
    type Handler = Shifter;
}
impl NodeKind for Mid {
    type Children = List![SlotVec<u32, Arm>];
}
impl NodeKind for Arm {
    type Children = List![SlotVec<u32, Bud>];
}
impl NodeKind for Bud {
    type Children = List0;
}

/// What the root is asked: to move the arm from a mid to another.
pub struct Shift {
    arm: u32,
    from: u32,
    to: u32,
}
/// The root's handler: it moves the arm and notes how it went.
pub struct Shifter;
impl<Pr> HandleRequest<Root, Pr> for Shifter {
    type Needs = List0;
    fn handle<P: HandlerFor<Root, Self, Pr>>(mut edit: Edit<'_, Root, P>, r: Shift) {
        let out = edit.move_grandchild::<Mid, _, Arm, _>(&r.from, &r.arm, &r.to);
        note(format!("move: {out:?}"));
    }

    fn undelivered(_: Shift, _: crate::request::UndeliveredReason) {}
}

/// A bud's component: its key.
#[derive(Numbered)]
pub struct Mark {
    key: u32,
}
impl<L: PartList<L>> Build<Deep, L, Bud> for Mark {
    type BuildNeeds = List![OwnKey<u32>];
    fn build<P: Pos>(
        _: &mut (),
        _: &(),
        _: &ArgsOf<L>,
        view: View<'_, Self::BuildNeeds, P>,
    ) -> Self {
        let list_pat![key] = view;
        Mark { key }
    }
}

impl<L: PartList<L>> Component<Deep, L, Bud> for Mark {
    type Needs = List0;

    fn end<P: Pos>(view: ComponentView<'_, Self, Self::Needs, P>, cause: EndCause<'_, ()>) {
        let me = view.state;
        note(format!("end bud {} {cause:?}", me.key));
    }
}

/// The one part.
#[derive(Numbered)]
pub struct Deep;
impl<L> Part<L> for Deep {
    type Args = ();
    type Shares = List![Share<Bud, List![Mark]>];
}

macro_rules! fields {
    ([$($callback:tt)+] ($($state:tt)*) (empty)) => {
        $($callback)+! { $($state)* => [] }
    };
    ([$($callback:tt)+] ($($state:tt)*) (bud)) => {
        $($callback)+! { $($state)* => [mark: Mark] }
    };
    (operations [$($callback:tt)+] ($($state:tt)*) ()) => {
        $($callback)+! { $($state)* => [
            component [MarkState] [MarkLoan] owner [Deep] state [Mark]
                on [Bud] from [BudView<'a>] output [list] {
                    lend MarkFields { mut mark: Mark }
                }
            build root [BuildRoot] on [Root] {
                |_start, _args| { RootStorage::from_fields() }
            }
            build child [BuildMid] on [Mid] {
                |_root, _at, _start, _args, _context| { Some(MidStorage::from_fields()) }
            }
            build child [BuildArm] on [Arm] {
                |_root, _at, _start, _args, _context| { Some(ArmStorage::from_fields()) }
            }
            build child [BuildBud] on [Bud] {
                |_root, at, start, args, _context| {
                    let list_pat![own] = args;
                    let mid = child_key_step::<Root, Mid, _>(at.route())?;
                    let arm = child_key_step::<Mid, Arm, _>(mid.below)?;
                    let bud = child_key_step::<Arm, Bud, _>(arm.below)?;
                    let mark = <Mark as Build<Deep, PartsOf<QD>, Bud>>::build::<EmptyPos>(
                        start, own, args, list![*bud.key],
                    );
                    Some(BudStorage::from_fields(mark))
                }
            }
        ] }
    };
}

struct QD;
__migration_composition! {
    impl for QD: Root, List![Deep], TestClock, u8;
    root_view RootView, RootWakers from RootStorage { [fields](empty) }
    operations Operations { [fields]() }
    node_views {
        MidView, MidWakers for [Mid] from MidStorage
            via [[Root => Mid; RootView]] { [fields](empty) }
        ArmView, ArmWakers for [Arm] from ArmStorage
            via [[Root => Mid; RootView] [Mid => Arm; MidView]] { [fields](empty) }
        BudView, BudWakers for [Bud] from BudStorage
            via [[Root => Mid; RootView] [Mid => Arm; MidView] [Arm => Bud; ArmView]] { [fields](bud) }
    }
    component_rows Rows {
        RootStorage for [Root] { [fields](empty) }
        MidStorage for [Mid] { [fields](empty) }
        ArmStorage for [Arm] { [fields](empty) }
        BudStorage for [Bud] { [fields](bud) }
    }
    kind_tables Pack, Tables {
        root: Root [(), ()] handler [NoNeeds] components [],
        mid: Mid [(), ()] handler [NoNeeds] components [] build [BuildMid],
        arm: Arm [(), ()] handler [NoNeeds] components [] build [BuildArm],
        bud: Bud [(), ()] handler [NoNeeds] components [MarkState] build [BuildBud],
    }
    root_build [BuildRoot]
}

fn bud_at(mid: u32, arm: u32, bud: u32) -> KeyAddress<Root, Bud> {
    KeyAddress::<Root, Root>::below::<Mid, _, Bud>(
        mid,
        KeyAddress::<Mid, Mid>::below::<Arm, _, Bud>(
            arm,
            KeyAddress::<Arm, Arm>::child::<Bud, _>(bud),
        ),
    )
}
fn mark_at(
    d: &mut Driver<QD>,
    at: &KeyAddress<Root, Bud>,
) -> Result<Option<u32>, crate::driver::OperateError> {
    d.operate(at, |view| view.mark.key)
}

/// b: a bud below the arm moved is borrowed at the new address and not at
/// the old one, and ends, when its new mid ends, as a node of it.
#[test]
fn nodes_below_the_one_moved_move_their_keys() {
    notes();
    let mut d = Driver::<QD>::new(clock(), (), list![()], 0);
    let c = core(&mut d);
    c.add::<Mid, _>(nitori_hetero::list![1], (), 0).unwrap();
    let to = c.add::<Mid, _>(nitori_hetero::list![2], (), 0).unwrap();
    c.add::<Arm, _>(nitori_hetero::list![1, 5], (), 0).unwrap();
    c.add::<Bud, _>(nitori_hetero::list![1, 5, 7], (), 0)
        .unwrap();
    assert_eq!(mark_at(&mut d, &bud_at(1, 5, 7)), Ok(Some(7)));
    let out = d.operate(&KeyAddress::here(), |view| {
        view.requests.push(NodeRequest::new(
            KeyAddress::here(),
            Shift {
                arm: 5,
                from: 1,
                to: 2,
            },
        ));
    });
    assert_eq!(out, Ok(Some(())));
    assert_eq!(notes(), ["move: Ok(())"]);
    assert_eq!(mark_at(&mut d, &bud_at(1, 5, 7)), Ok(None));
    assert_eq!(mark_at(&mut d, &bud_at(2, 5, 7)), Ok(Some(7)));
    core(&mut d).end_for::<Mid, _>(to, &());
    assert_eq!(notes(), ["end bud 7 Above"]);
    drop(d);
    assert!(notes().is_empty());
}
