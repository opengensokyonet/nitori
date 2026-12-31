//! The same meters in different part orders, with and without an empty slot.
#![allow(dead_code, reason = "the tests use only the scoped meter loans")]

use alloc::vec::Vec;

use nitori_hetero::{
    List, list,
    sum::{Sum0, Sum2, Sum3},
};

use crate::{
    __private::calls::*,
    capability::{
        Contribute, Contribution, ContributionsOf, DispatchBranch, DispatchByPart, EachByPart,
    },
    clock::NoClock,
    component::{ArgsOf, Build, Component, Part, PartList},
    composition,
    driver::Driver,
    export_needs,
    id::Numbered,
    need::{FromPart, Mut, Pos, Under, View},
    part,
    structure::{AtMostOne, KeyAddress, NodeKind},
};

#[derive(Numbered)]
struct Root;
impl NodeKind for Root {
    type Children = List![AtMostOne<Child>];
}

#[derive(Numbered)]
struct Child;
impl NodeKind for Child {
    type Children = List![];
}

#[derive(Numbered)]
struct Meter(u32);

#[export_needs]
impl<O: Part<L, Args = u32>, L: PartList<L>> Build<O, L, Root> for Meter {
    fn build<P: Pos>(
        _: &mut (),
        own: &u32,
        _: &ArgsOf<L>,
        _: View<'_, Self::BuildNeeds, P>,
    ) -> Self {
        Self(*own)
    }
}

#[export_needs]
impl<O: Part<L>, L: PartList<L>> Component<O, L, Root> for Meter {}

#[derive(Numbered)]
struct Tick;

#[derive(Numbered)]
struct Left;
part! {
    impl<L> Part<L> for Left {
        type Args = u32;
        type Contributions = List![Contribution<Tick, Left>];
        components [Root: [Meter]];
    }
}

#[derive(Numbered)]
struct Right;
part! {
    impl<L> Part<L> for Right {
        type Args = u32;
        type Contributions = List![Contribution<Tick, Right>];
        components [Root: [Meter, Total], Child: [Count]];
    }
}

#[derive(Numbered)]
struct Gap;
part! {
    impl<L> Part<L> for Gap {
        type Args = ();
        components [];
    }
}

// The loan is always in identity order, regardless of the branch order.
type Meters<'a> = List![&'a mut Meter, &'a mut Meter, Option<&'a mut Count>];

#[export_needs]
impl Contribute<Tick> for Left {
    type Needs = FromPart<Left, Mut<Meter>>;
}
impl DispatchBranch<Meters<'_>, (), &mut Vec<&'static str>, ()> for Left {
    fn run(meters: &mut Meters<'_>, (): (), seen: &mut Vec<&'static str>) {
        meters.0.0 += 1;
        seen.push("left");
    }
}

#[export_needs]
impl Contribute<Tick> for Right {
    type Needs = FromPart<Right, Mut<Meter>>;
}
impl DispatchBranch<Meters<'_>, (), &mut Vec<&'static str>, ()> for Right {
    fn run(meters: &mut Meters<'_>, (): (), seen: &mut Vec<&'static str>) {
        assert!(meters.2.is_none());
        meters.1.0 += 1;
        seen.push("right");
    }
}

macro_rules! check_order {
    ($name:ident, [$($part:ident),+], $args:expr, $order:expr, $left:expr) => {
        mod $name {
            use super::*;

            struct Q;
            composition! {
                impl for Q: Root, NoClock, ();
                parts [$($part),+];
                views {
                    RootView for Root;
                    ChildView for Child under Root;
                }
                scoped {
                    meters [ReadMeters] on [Root] needs [List![
                        FromPart<Left, Mut<Meter>>, FromPart<Right, Mut<Meter>>,
                        Under<Total, Mut<Count>>
                    ]];
                }
            }

            #[test]
            fn ticks_follow_part_order_and_target_the_left_meter() {
                type Branches = ContributionsOf<Q, Tick>;
                let mut driver = Driver::<Q>::new(NoClock, (), $args, ());
                let root = KeyAddress::here();
                let mut seen = Vec::new();
                driver
                    .operate_named()
                    .meters(&root, |mut meters| {
                        assert_eq!((meters.0.0, meters.1.0), (7, 11));
                        Branches::each(&mut meters, &mut seen);
                        assert_eq!(seen, $order);
                        assert_eq!((meters.0.0, meters.1.0), (8, 12));
                        seen.clear();
                        Branches::dispatch(&mut meters, $left, &mut seen);
                        assert_eq!(seen, ["left"]);
                    })
                    .unwrap()
                    .unwrap();
                assert_eq!(
                    driver
                        .operate_named()
                        .meters(&root, |meters| (meters.0.0, meters.1.0)),
                    Ok(Some((9, 12)))
                );
            }
        }
    };
}

check_order!(
    forward,
    [Left, Right],
    list![7, 11],
    ["left", "right"],
    Sum2::<(), ()>::V0(())
);
check_order!(
    reversed,
    [Right, Left],
    list![11, 7],
    ["right", "left"],
    Sum2::<(), ()>::V1(())
);
check_order!(
    interrupted,
    [Right, Gap, Left],
    list![11, (), 7],
    ["right", "left"],
    Sum3::<(), Sum0, ()>::V2(())
);
