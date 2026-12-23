//! Two crates' macros each spell their own point `$crate::Changed`. A loan from
//! outside the composition runs the reactions to the point it names, and no
//! others, however their registrations spell it.
#![feature(impl_trait_in_assoc_type)]

use nitori_driver::{
    __private::calls::StillClock,
    component::{ArgsOf, Build, Component, Part, PartList},
    composition,
    driver::Driver,
    export_needs,
    id::{Numbered, True},
    need::{Fire, Mut, Pos, Ref, View},
    nitori_hetero::{List, list},
    part,
    react::Reaction,
    structure::{KeyAddress, NodeKind},
};
use nitori_driver_lend_fixture::Changed as Lent;
use nitori_driver_twin_fixture::Changed as Twinned;

#[derive(Numbered)]
struct Root;
impl NodeKind for Root {
    type Children = List![];
}

#[derive(Numbered)]
struct Log(Vec<(&'static str, u32)>);

#[derive(Numbered)]
struct Storage;
part! {
    impl<L> Part<L> for Storage {
        type Args = ();
        components [Root: [Log]];
    }
}
#[export_needs]
impl<L: PartList<L>> Build<Storage, L, Root> for Log {
    fn build<P: Pos>(_: &mut (), _: &(), _: &ArgsOf<L>, _: View<'_, Self::BuildNeeds, P>) -> Self {
        Self(Vec::new())
    }
}
#[export_needs]
impl<L: PartList<L>> Component<Storage, L, Root> for Log {}

// Each reacts to its own crate's point only, so that a registration taken for
// the other crate's does not compile.
struct OfLend;
#[export_needs]
impl Reaction<Lent> for OfLend {
    type Needs = Mut<Log>;
    fn run<P: Pos>(log: View<'_, Self::Needs, P>, value: u32) {
        log.0.push(("lend", value));
    }
}
struct OfTwin;
#[export_needs]
impl Reaction<Twinned> for OfTwin {
    type Needs = Mut<Log>;
    fn run<P: Pos>(log: View<'_, Self::Needs, P>, value: u32) {
        log.0.push(("twin", value));
    }
}
struct OfPath;
#[export_needs]
impl Reaction<Lent> for OfPath {
    type Needs = Mut<Log>;
    fn run<P: Pos>(log: View<'_, Self::Needs, P>, value: u32) {
        log.0.push(("path", value));
    }
}

nitori_driver_lend_fixture::observe_changed!(LendPart, Root, OfLend);
nitori_driver_twin_fixture::observe_changed!(TwinPart, Root, OfTwin);
nitori_driver_lend_fixture::observe_changed!(LendIf, Root, OfLend if True);
nitori_driver_twin_fixture::observe_changed!(TwinIf, Root, OfTwin if True);

#[derive(Numbered)]
struct PathPart;
part! {
    impl<L> Part<L> for PathPart {
        type Args = ();
        components [];
        reactions [Root: [nitori_driver_lend_fixture::Changed => OfPath]];
    }
}

struct Plain;
composition! {
    impl for Plain: Root, StillClock, ();
    parts [Storage, LendPart, TwinPart, PathPart];
    views { PlainRoot for Root; }
}

struct Guarded;
composition! {
    impl for Guarded: Root, StillClock, ();
    parts [Storage, LendIf, TwinIf, PathPart];
    views { GuardedRoot for Root; }
}

#[test]
fn a_loan_runs_the_reactions_of_its_own_point() {
    macro_rules! check {
        ($q:ty) => {
            let mut driver = Driver::<$q>::new(StillClock, (), list![(), (), (), ()], ());
            let root = KeyAddress::<Root, Root>::here();
            driver
                .lend::<_, Fire<Twinned>, _>(&root, |mut firing| firing.fire(1))
                .unwrap()
                .unwrap();
            driver
                .lend::<_, Fire<Lent>, _>(&root, |mut firing| firing.fire(2))
                .unwrap()
                .unwrap();
            let log = driver
                .lend::<_, Ref<Log>, _>(&root, |log| log.0.clone())
                .unwrap()
                .unwrap();
            assert_eq!(log, [("twin", 1), ("lend", 2), ("path", 2)]);
        };
    }
    check!(Plain);
    check!(Guarded);
}
