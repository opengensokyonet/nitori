//! Independent and nested needs exports in one composition.
#![feature(impl_trait_in_assoc_type)]

use nitori_driver::{
    __private::calls::StillClock,
    capability::Capability,
    component::{ArgsOf, Build, Component, Part, PartList},
    composition,
    driver::{Driver, ViewField},
    export_needs,
    id::Numbered,
    need::{Cap, Fire, Mut, Pos, SequentialNeeds, View},
    nitori_hetero::{List, list},
    part,
    react::{NodeStarted, Reaction, ReactionPoint},
    structure::{KeyAddress, NodeKind},
};

#[derive(Numbered)]
struct Root;
impl NodeKind for Root {
    type Children = List![];
}

#[derive(Numbered)]
struct Owner;
#[derive(Numbered)]
struct Trace(Vec<&'static str>);

#[export_needs]
impl<L: PartList<L>> Build<Owner, L, Root> for Trace {
    fn build<P: Pos>(_: &mut (), _: &(), _: &ArgsOf<L>, _: View<'_, Self::BuildNeeds, P>) -> Self {
        Self(Vec::new())
    }
}

#[export_needs]
impl<L: PartList<L>> Component<Owner, L, Root> for Trace {}

macro_rules! record_capability {
    ($capability:ident, $need:ident<$input:ident>, $entry:literal) => {
        struct $capability;

        #[export_needs]
        impl Capability for $capability {
            type Needs = $need<$input>;
            type Object<'a, P: Pos> = &'a mut Trace;

            fn assemble<'a, P: Pos>(trace: View<'a, Self::Needs, P>) -> Self::Object<'a, P> {
                trace.0.push($entry);
                trace
            }
        }
    };
}

record_capability!(StartFirst, Mut<Trace>, "first startup capability");
record_capability!(StartSecond, Mut<Trace>, "second startup capability");
record_capability!(FireFirst, Mut<Trace>, "first fire capability");
record_capability!(FireSecond, Mut<Trace>, "second fire capability");
record_capability!(Inner, Mut<Trace>, "inner capability");
record_capability!(Middle, Cap<Inner>, "middle capability");
record_capability!(Outer, Cap<Middle>, "outer capability");
record_capability!(Independent, Mut<Trace>, "independent capability");

#[derive(Numbered)]
struct Changed;
impl ReactionPoint for Changed {
    type Payload<'a> = ();
}

macro_rules! record_reaction {
    ($reaction:ident, $point:ident $(<$kind:ident>)?, $capability:ident, $entry:literal) => {
        struct $reaction;

        #[export_needs]
        impl Reaction<$point $(<$kind>)?> for $reaction {
            type Needs = Cap<$capability>;

            fn run<P: Pos>(trace: View<'_, Self::Needs, P>, _: ()) {
                trace.0.push($entry);
            }
        }
    };
}

record_reaction!(
    FirstStarted,
    NodeStarted<Root>,
    StartFirst,
    "first startup reaction"
);
record_reaction!(
    SecondStarted,
    NodeStarted<Root>,
    StartSecond,
    "second startup reaction"
);
record_reaction!(FirstChanged, Changed, FireFirst, "first fire reaction");
record_reaction!(SecondChanged, Changed, FireSecond, "second fire reaction");

part! {
    impl<L> Part<L> for Owner {
        type Args = ();
        components [Root: [Trace]];
        reactions [Root: [
            NodeStarted<Root> => FirstStarted,
            NodeStarted<Root> => SecondStarted,
            Changed => FirstChanged,
            Changed => SecondChanged,
        ]];
    }
}

struct Q;
composition! {
    impl for Q: Root, StillClock, ();
    parts [Owner];
    views { RootView for Root; }
    scoped {
        lend_in_order [LendInOrder] on [Root] needs [
            SequentialNeeds<List![Cap<Outer>, Cap<Independent>]>
        ];
        fire_changed [FireChanged] on [Root] needs [Fire<Changed>];
    }
}

#[test]
fn lends_independent_needs_in_branch_and_reaction_order() {
    let mut driver = Driver::<Q>::new(StillClock, (), list![()], ());
    let root = KeyAddress::here();

    assert_eq!(
        driver.operate_named().lend_in_order(&root, |sequence| {
            let ((), sequence) = sequence.next(|trace| trace.0.push("first branch"));
            sequence.next(|trace| trace.0.push("second branch")).0
        }),
        Ok(Some(()))
    );
    assert_eq!(
        driver
            .operate_named()
            .fire_changed(&root, |mut fire| fire.fire(())),
        Ok(Some(()))
    );
    assert_eq!(
        driver.operate(&root, |mut view| {
            core::mem::take(&mut ViewField::<Trace>::field_mut(&mut view).0)
        }),
        Ok(Some(vec![
            "first startup capability",
            "first startup reaction",
            "second startup capability",
            "second startup reaction",
            "inner capability",
            "middle capability",
            "outer capability",
            "first branch",
            "independent capability",
            "second branch",
            "first fire capability",
            "first fire reaction",
            "second fire capability",
            "second fire reaction",
        ]))
    );
}
