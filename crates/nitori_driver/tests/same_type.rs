//! One node can hold the same component type from different parts.
#![feature(impl_trait_in_assoc_type)]
#![allow(dead_code, reason = "the test exercises selected generated views")]

use core::{
    future::Future,
    pin::Pin,
    task::{Context, Waker},
};

use nitori_driver::{
    __private::calls::StillClock,
    component::{ArgsOf, Build, Component, Part, PartList},
    composition,
    driver::Driver,
    export_needs,
    id::Numbered,
    need::{FromPart, Mut, Pos, Ref, View, WakerOf, Wakes},
    nitori_hetero::{List, list, list_pat},
    part,
    structure::{KeyAddress, NodeKind},
};

#[derive(Numbered)]
struct Root;
impl NodeKind for Root {
    type Children = List![];
}

#[derive(Numbered)]
struct Left;
#[derive(Numbered)]
struct Right;

part! {
    impl<L> Part<L> for Left {
        type Args = u32;
        components [Root: [Meter]];
    }
}
part! {
    impl<L> Part<L> for Right {
        type Args = u32;
        components [Root: [Meter]];
    }
}

#[derive(Numbered)]
struct Meter(u32);

mod alias {
    pub(super) type Meter = super::Meter;
}

#[export_needs]
impl<O: Part<L, Args = u32>, L: PartList<L>> Build<O, L, Root> for Meter {
    fn build<P: Pos>(
        _: &mut (),
        value: &u32,
        _: &ArgsOf<L>,
        _: View<'_, Self::BuildNeeds, P>,
    ) -> Self {
        Self(*value)
    }
}

#[export_needs]
impl<O: Part<L> + 'static, L: PartList<L>> Component<O, L, Root> for Meter {
    type Needs = FromPart<O, Mut<Self>>;
    fn wake<P: Pos>(view: View<'_, Self::Needs, P>) {
        view.0 *= 2;
    }
}

struct Q;
composition! {
    impl for Q: Root, StillClock, ();
    parts [Left, Right];
    views { RootView for Root; }
    scoped {
        values [Values] on [Root] needs [
            List![FromPart<Left, Ref<Meter>>, FromPart<Right, Mut<Meter>>]
        ];
        wake_right [WakeRight] on [Root] needs [
            List![FromPart<Left, WakerOf<Meter>>, FromPart<Right, WakerOf<alias::Meter>>, Wakes<()>]
        ];
    }
}

#[test]
fn part_qualified_loans_and_wakers_select_separate_fields() {
    let mut driver = Driver::<Q>::new(StillClock, (), list![7, 11], ());
    let at = KeyAddress::here();
    assert_eq!(
        driver
            .operate_named()
            .values(&at, |list_pat![left, right]| {
                right.0 += 2;
                (left.0, right.0)
            }),
        Ok(Some((7, 13))),
    );
    assert_eq!(
        driver
            .operate_named()
            .wake_right(&at, |list_pat![left, right, wakes]| {
                assert_ne!(left, right);
                wakes.wake(&right, ());
            }),
        Ok(Some(())),
    );
    assert!(
        Pin::new(&mut driver)
            .poll(&mut Context::from_waker(Waker::noop()))
            .is_pending()
    );
    assert_eq!(
        driver
            .operate_named()
            .values(&at, |list_pat![left, right]| (left.0, right.0)),
        Ok(Some((7, 26))),
    );
}
