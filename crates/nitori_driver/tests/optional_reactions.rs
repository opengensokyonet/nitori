//! The same composition with different selections of reactions.
#![feature(impl_trait_in_assoc_type)]

use core::marker::PhantomData;
use nitori_driver::{
    __private::calls::StillClock,
    capability::Capability,
    component::{ArgsOf, Build, Component, Part, PartList},
    composition,
    driver::{Driver, Edit, HandlerFor},
    export_needs,
    id::{False, Numbered, True},
    need::{Cap, Defer, Fire, Mut, Pos, Ref, Requests, View},
    nitori_hetero::{List, list, list_pat},
    part,
    react::{Deferred, NodeEnding, NodeStarted, Reaction, ReactionChoice, ReactionPoint},
    request::{HandleRequest, NodeRequest, UndeliveredReason},
    structure::{KeyAddress, NodeKind, SlotVec},
};

#[derive(Numbered)]
struct Root;
impl NodeKind for Root {
    type Children = List![SlotVec<u32, Leaf>];
    type Request = ChangeLeaf;
    type Handler = EditLeaf;
}

#[derive(Numbered)]
struct Leaf;
impl NodeKind for Leaf {
    type Children = List![];
}

enum ChangeLeaf {
    Add,
    End,
}
struct EditLeaf;
#[export_needs]
impl HandleRequest<Root, ()> for EditLeaf {
    type Needs = List![];

    fn handle<P: HandlerFor<Root, Self, ()>>(mut edit: Edit<'_, Root, P>, request: ChangeLeaf) {
        match request {
            ChangeLeaf::Add => {
                edit.add::<Leaf, _>(1, ()).unwrap();
            }
            ChangeLeaf::End => edit.end::<Leaf, _>(&1, ()),
        }
    }

    fn undelivered<R: NodeKind>(_: NodeRequest<R, Root>, _: UndeliveredReason) {}
}

#[derive(Numbered)]
struct Changed;
impl ReactionPoint for Changed {
    type Payload<'a> = ();
}

#[derive(Numbered)]
struct Recount;
impl ReactionPoint for Recount {
    type Payload<'a> = ();
    type Timing = Deferred;
}

#[derive(Numbered)]
struct Trace(Vec<&'static str>);

#[export_needs]
impl<C: Choices, L: PartList<L>> Build<Observers<C>, L, Root> for Trace {
    fn build<P: Pos>(_: &mut (), _: &(), _: &ArgsOf<L>, _: View<'_, Self::BuildNeeds, P>) -> Self {
        Self(Vec::new())
    }
}
#[export_needs]
impl<C: Choices, L: PartList<L>> Component<Observers<C>, L, Root> for Trace {}

// Record assembly separately to detect borrowing for a reaction that never runs.
struct Record;
#[export_needs]
impl Capability for Record {
    type Needs = Mut<Trace>;
    type Object<'a, P: Pos> = &'a mut Trace;
    fn assemble<'a, P: Pos>(trace: View<'a, Self::Needs, P>) -> Self::Object<'a, P> {
        trace.0.push("lend");
        trace
    }
}

macro_rules! observe {
    ($reaction:ident, $point:ident $(<$kind:ident>)?, $event:literal) => {
        struct $reaction;
        #[export_needs]
        impl Reaction<$point $(<$kind>)?> for $reaction {
            type Needs = Cap<Record>;
            fn run<P: Pos>(trace: View<'_, Self::Needs, P>, _: ()) {
                trace.0.push($event);
            }
        }
    };
}

observe!(Start, NodeStarted<Leaf>, "start");
observe!(End, NodeEnding<Leaf>, "end");
observe!(First, Changed, "first");
observe!(Last, Changed, "last");
observe!(Local, Changed, "local");
observe!(Count, Recount, "count");

struct Queue;
#[export_needs]
impl Reaction<Changed> for Queue {
    type Needs = List![Mut<Trace>, Defer<Recount>];
    fn run<P: Pos>(list_pat![trace, later]: View<'_, Self::Needs, P>, _: ()) {
        trace.0.push("queue");
        later.defer();
        later.defer();
    }
}

struct Replay;
#[export_needs]
impl Reaction<Recount> for Replay {
    type Needs = Fire<Changed>;
    fn run<P: Pos>(mut fire: View<'_, Self::Needs, P>, _: ()) {
        fire.fire(());
    }
}

trait Choices: 'static {
    type Watch: ReactionChoice;
    type Queue: ReactionChoice;
    type Tail: ReactionChoice;
}

#[derive(Numbered)]
struct ObserverTag;
struct Observers<C>(PhantomData<C>);
impl<C> Numbered for Observers<C> {
    type Number = <ObserverTag as Numbered>::Number;
}

part! {
    impl<C: Choices, L> Part<L> for Observers<C> {
        type Args = ();
        components [Root: [Trace]];
        reactions [
            Root: [
                NodeStarted<Leaf> => Start if C::Watch,
                Changed => First if C::Watch,
                Changed => Queue if C::Queue,
                Changed => Last if C::Tail,
                Recount => Count if C::Watch,
            ],
            Leaf: [
                Changed => Local if C::Tail,
                NodeEnding<Leaf> => End if C::Watch,
            ],
        ];
    }
}

#[derive(Numbered)]
struct ReplayTag;
struct ReplayPart<Config>(PhantomData<Config>);
impl<Config> Numbered for ReplayPart<Config> {
    type Number = <ReplayTag as Numbered>::Number;
}

part! {
    impl<Config: Choices, L> Part<L> for ReplayPart<Config> {
        type Args = ();
        components [];
        reactions [Root: [Recount => Replay if !Config::Queue]];
    }
}

// An alias can hide the name of the part's type parameter from the macro.
#[nitori_driver::reexport_declarations(part)]
type ReplayAlias<C> = ReplayPart<C>;

struct Q<C: Choices>(PhantomData<C>);
composition! {
    impl<C: Choices> for Q<C>: Root, StillClock, ();
    parts [Observers<C>, ReplayAlias<C>];
    views {
        RootView for Root;
        LeafView for Leaf under Root key u32;
    }
    handlers [Root: EditLeaf];
    scoped {
        edit_leaf [RequestEdit] on [Root] needs [Requests<NodeRequest<Root, Root>>];
        change [Change] on [Leaf] needs [Fire<Changed>];
        recount [Schedule] on [Leaf] needs [Defer<Recount>];
        read [Read] on [Root] needs [Ref<Trace>];
    }
    check_points;
}

struct Select<W, Q, T>(PhantomData<(W, Q, T)>);
impl<W: ReactionChoice, Q: ReactionChoice, T: ReactionChoice> Choices for Select<W, Q, T> {
    type Watch = W;
    type Queue = Q;
    type Tail = T;
}

fn exercise<C: Choices>() -> Vec<&'static str> {
    let mut driver = Driver::<Q<C>>::new(StillClock, (), list![(), ()], ());
    let root = KeyAddress::here();
    let leaf = KeyAddress::<Root, Root>::child::<Leaf, _>(1_u32);
    driver
        .operate_named()
        .edit_leaf(&root, |requests| {
            requests.push(NodeRequest::new(root.clone(), ChangeLeaf::Add));
        })
        .unwrap()
        .unwrap();
    driver
        .operate_named()
        .change(&leaf, |mut fire| fire.fire(()))
        .unwrap()
        .unwrap();
    driver
        .operate_named()
        .recount(&leaf, |later| later.defer())
        .unwrap()
        .unwrap();
    driver
        .operate_named()
        .edit_leaf(&root, |requests| {
            requests.push(NodeRequest::new(root.clone(), ChangeLeaf::End));
        })
        .unwrap()
        .unwrap();
    driver
        .operate_named()
        .read(&root, |trace| trace.0.clone())
        .unwrap()
        .unwrap()
}

#[test]
fn opposite_edges_only_run_in_their_own_configuration() {
    assert_eq!(
        exercise::<Select<True, True, True>>(),
        [
            "lend", "start", "lend", "first", "queue", "lend", "last", "lend", "local", "lend",
            "count", "lend", "count", "lend", "end",
        ]
    );
    assert_eq!(
        exercise::<Select<True, False, False>>(),
        [
            "lend", "start", "lend", "first", "lend", "count", "lend", "first", "lend", "end",
        ]
    );
    assert_eq!(exercise::<Select<False, True, False>>(), ["queue"]);
    assert!(exercise::<Select<False, False, False>>().is_empty());
}

#[test]
fn external_fire_skips_the_disabled_defer_and_only_visits_eligible_kinds() {
    macro_rules! fire {
        ($watch:ty, $tail:ty) => {{
            let mut driver =
                Driver::<Q<Select<$watch, False, $tail>>>::new(StillClock, (), list![(), ()], ());
            let root = KeyAddress::here();
            driver
                .lend::<Root, Fire<Changed>, _>(&root, |mut fire| fire.fire(()))
                .unwrap()
                .unwrap();
            driver
                .operate_named()
                .read(&root, |trace| trace.0.clone())
                .unwrap()
                .unwrap()
        }};
    }

    assert_eq!(fire!(True, True), ["lend", "first", "lend", "last"]);
    assert_eq!(fire!(True, False), ["lend", "first"]);
    assert_eq!(fire!(False, True), ["lend", "last"]);
    assert!(fire!(False, False).is_empty());
}

#[test]
fn selected_lists_contain_only_active_reactions() {
    use nitori_driver::driver::check_reactions;
    type Quiet = Q<Select<False, True, False>>;
    type Reporting = Q<Select<True, False, True>>;
    check_reactions::<Quiet, Leaf, Recount, List![]>();
    check_reactions::<Quiet, Leaf, Changed, List![Queue]>();
    check_reactions::<Reporting, Leaf, Changed, List![First, Last, Local]>();
    check_reactions::<Reporting, Leaf, Recount, List![Count, Replay]>();
    check_reactions::<Quiet, Leaf, NodeStarted<Leaf>, List![]>();
    check_reactions::<Reporting, Leaf, NodeStarted<Leaf>, List![Start]>();
}
