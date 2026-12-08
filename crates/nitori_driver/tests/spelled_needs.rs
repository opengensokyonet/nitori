//! Components whose exports spell their needs, and exports that keep the projection.
//!
//! The composition writes a component's needs into its loan impls as a concrete
//! type when the export allows it. An export with a parameter that only the
//! where clause names still spells them; an export whose bound on a parameter
//! of the needs involves a parameter the needs do not use keeps projecting them
//! from the part's impl. Both have to compose and lend the same fields.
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
struct Fields;

part! {
    impl<L> Part<L> for Fields {
        type Args = ();
        components [Root: [Gauge, Tally]];
    }
}

/// Needs that spell: `A` is named by the where clause alone.
#[derive(Numbered)]
struct Gauge(u32);

#[export_needs]
impl<O: Part<L, Args = ()>, L: PartList<L>> Build<O, L, Root> for Gauge {
    fn build<P: Pos>(_: &mut (), _: &(), _: &ArgsOf<L>, _: View<'_, Self::BuildNeeds, P>) -> Self {
        Self(0)
    }
}

#[export_needs]
impl<O, L, A> Component<O, L, Root> for Gauge
where
    O: Part<L, Args = A>,
    L: PartList<L>,
    A: 'static,
{
    type Needs = Mut<Self>;
    fn wake<P: Pos>(view: View<'_, Self::Needs, P>) {
        view.0 += 1;
    }
}

trait Tagged<L> {}
impl<L> Tagged<L> for Fields {}

/// Needs that project: the bound on `O` involves `L`, which the needs leave out.
#[derive(Numbered)]
struct Tally(u32);

#[export_needs]
impl<O: Part<L, Args = ()>, L: PartList<L>> Build<O, L, Root> for Tally {
    fn build<P: Pos>(_: &mut (), _: &(), _: &ArgsOf<L>, _: View<'_, Self::BuildNeeds, P>) -> Self {
        Self(0)
    }
}

#[export_needs]
impl<O, L> Component<O, L, Root> for Tally
where
    O: Part<L> + Tagged<L> + 'static,
    L: PartList<L>,
{
    type Needs = FromPart<O, Mut<Self>>;
    fn wake<P: Pos>(view: View<'_, Self::Needs, P>) {
        view.0 += 10;
    }
}

struct Q;
composition! {
    impl for Q: Root, StillClock, ();
    parts [Fields];
    views { RootView for Root; }
    scoped {
        read [Read] on [Root] needs [List![Ref<Gauge>, Ref<Tally>]];
        wake_all [WakeAll] on [Root] needs [
            List![WakerOf<Gauge>, WakerOf<Tally>, Wakes<()>]
        ];
    }
}

#[test]
fn spelled_and_projected_needs_lend_the_same_fields() {
    let mut driver = Driver::<Q>::new(StillClock, (), list![()], ());
    let at = KeyAddress::here();
    assert_eq!(
        driver
            .operate_named()
            .wake_all(&at, |list_pat![gauge, tally, wakes]| {
                wakes.wake(&gauge, ());
                wakes.wake(&tally, ());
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
            .read(&at, |list_pat![gauge, tally]| (gauge.0, tally.0)),
        Ok(Some((1, 10))),
    );
}
