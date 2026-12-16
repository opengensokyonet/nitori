//! Generated capability and contribution loans can themselves borrow in steps.
#![feature(impl_trait_in_assoc_type)]

use nitori_driver::{
    __private::calls::StillClock,
    capability::{Capability, Contribute, Contribution, PartNeeds},
    component::{ArgsOf, Build, Component, Part, PartList},
    composition,
    driver::{Driver, Edit, HandlerFor, ViewField},
    export_needs,
    id::Numbered,
    need::{
        At, BranchSource, Cap, EachChild, Fire, Mut, Pos, Ref, Sequential, SequentialNeeds, View,
    },
    nitori_hetero::{List, list},
    part,
    react::{Reaction, ReactionPoint},
    request::{HandleRequest, NodeRequest, UndeliveredReason},
    structure::{KeyAddress, NodeKind, SlotVec},
};

#[derive(Numbered)]
struct Root;
impl NodeKind for Root {
    type Children = List![SlotVec<u32, Leaf>];
    type Request = u32;
    type Handler = AddLeaf;
}

#[allow(
    non_snake_case,
    reason = "exercise the generated runner's hygienic name"
)]
fn __nitori_Q_fire_0() {}
const _: fn() = __nitori_Q_fire_0;

// A by-value trait method is considered before the inherent method on &Option.
// A generated live-node check must not call a method from its caller's scope.
#[allow(
    dead_code,
    clippy::wrong_self_convention,
    reason = "test caller method lookup"
)]
trait ShadowPresence {
    fn is_some(self) -> bool;
}

impl<T> ShadowPresence for Option<T> {
    fn is_some(self) -> bool {
        panic!("called the consumer's is_some")
    }
}

#[derive(Numbered)]
struct Leaf;
impl NodeKind for Leaf {
    type Children = List![];
}

struct AddLeaf;

#[export_needs]
impl HandleRequest<Root, ()> for AddLeaf {
    type Needs = List![];

    fn handle<P: HandlerFor<Root, Self, ()>>(mut edit: Edit<'_, Root, P>, key: u32) {
        edit.add::<Leaf, _>(key, ()).unwrap();
    }

    fn undelivered<R: NodeKind>(_: NodeRequest<R, Root>, _: UndeliveredReason) {}
}

#[derive(Numbered)]
struct RootMark;

#[export_needs]
impl<L: PartList<L>> Build<Owner, L, Root> for RootMark {
    fn build<P: Pos>(_: &mut (), _: &(), _: &ArgsOf<L>, _: View<'_, Self::BuildNeeds, P>) -> Self {
        Self
    }
}

#[export_needs]
impl<L: PartList<L>> Component<Owner, L, Root> for RootMark {}

#[derive(Default, Numbered)]
struct Data {
    value: u8,
    seen: Vec<(Observer, u8)>,
}

#[export_needs]
impl<L: PartList<L>> Build<Owner, L, Leaf> for Data {
    fn build<P: Pos>(_: &mut (), _: &(), _: &ArgsOf<L>, _: View<'_, Self::BuildNeeds, P>) -> Self {
        Self::default()
    }
}

#[export_needs]
impl<L: PartList<L>> Component<Owner, L, Leaf> for Data {}

#[derive(Numbered)]
struct Changed;
impl ReactionPoint for Changed {
    type Payload<'a> = u8;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Observer {
    OwnerRoot,
    OwnerLeaf,
    LaterRoot,
}

macro_rules! observe {
    ($reaction:ident, $observer:ident) => {
        struct $reaction;

        #[export_needs]
        impl Reaction<Changed> for $reaction {
            type Needs = Mut<Data>;

            fn run<P: Pos>(data: View<'_, Self::Needs, P>, value: u8) {
                assert_eq!(data.value, value);
                data.seen.push((Observer::$observer, value));
            }
        }
    };
}

observe!(ObserveOwnerRoot, OwnerRoot);
observe!(ObserveOwnerLeaf, OwnerLeaf);
observe!(ObserveLaterRoot, LaterRoot);

#[derive(Numbered)]
struct Family;
struct ContributionSteps;

#[export_needs]
impl Contribute<Family> for ContributionSteps {
    type Needs = SequentialNeeds<List![Mut<Data>, Fire<Changed>]>;
}

#[derive(Numbered)]
struct ReadFamily;

struct ReadContribution;

#[export_needs]
impl Contribute<ReadFamily> for ReadContribution {
    type Needs = Ref<Data>;
}

struct Assembled<V>(V);

struct FlatCapability;

#[export_needs]
impl Capability for FlatCapability {
    type Needs = Mut<Data>;
    type Object<'a, P: Pos> = Assembled<View<'a, Self::Needs, P>>;

    fn assemble<'a, P: Pos>(view: View<'a, Self::Needs, P>) -> Self::Object<'a, P> {
        Assembled(view)
    }
}
struct CapabilitySteps;

#[export_needs]
impl Capability for CapabilitySteps {
    type Needs = SequentialNeeds<List![Mut<Data>, Fire<Changed>]>;
    type Object<'a, P: Pos> = Assembled<View<'a, Self::Needs, P>>;

    fn assemble<'a, P: Pos>(view: View<'a, Self::Needs, P>) -> Self::Object<'a, P> {
        Assembled(view)
    }
}

struct CapabilityWithContribution;

#[export_needs]
impl Capability for CapabilityWithContribution {
    type Needs = PartNeeds<Family, Q, Owner>;
    type Object<'a, P: Pos> = Assembled<View<'a, Self::Needs, P>>;

    fn assemble<'a, P: Pos>(view: View<'a, Self::Needs, P>) -> Self::Object<'a, P> {
        Assembled(view)
    }
}

#[derive(Numbered)]
struct ChangeRequested;

impl ReactionPoint for ChangeRequested {
    type Payload<'a> = ();
}

struct ChangeOnRequest;

#[export_needs]
impl Reaction<ChangeRequested> for ChangeOnRequest {
    type Needs = Cap<CapabilitySteps>;

    fn run<P: Pos>(Assembled(steps): View<'_, Self::Needs, P>, _: ()) {
        change_and_fire(steps);
    }
}

#[derive(Numbered)]
struct Owner;
part! {
    impl<L> Part<L> for Owner {
        type Args = ();
        type Contributions = List![
            Contribution<Family, ContributionSteps>,
            Contribution<ReadFamily, ReadContribution>,
        ];
        components [Root: [RootMark], Leaf: [Data]];
        reactions [
            Root: [Changed => ObserveOwnerRoot],
            Leaf: [Changed => ObserveOwnerLeaf, ChangeRequested => ChangeOnRequest]
        ];
    }
}

#[derive(Numbered)]
struct Later;
part! {
    impl<L> Part<L> for Later {
        type Args = ();
        components [];
        reactions [Root: [Changed => ObserveLaterRoot]];
    }
}

struct Q;

composition! {
    impl for Q: Root, StillClock, ();
    parts [Owner, Later];
    views {
        RootView for Root;
        LeafView for Leaf under Root key u32;
    }
    handlers [Root: AddLeaf];
    locators { [Data] on [Leaf] => |_, _| leaf_at(2); }
    scoped {
        contribution [RunContribution] on [Leaf] needs [
            SequentialNeeds<List![PartNeeds<Family, Q, Owner>, Ref<Data>]>
        ];
        direct [RunDirect] on [Leaf] needs [PartNeeds<Family, Q, Owner>];
        read [Read] on [Leaf] needs [PartNeeds<ReadFamily, Q, Owner>];
        update [Update] on [Leaf] needs [Cap<FlatCapability>];
        capability [RunCapability] on [Leaf] needs [Cap<CapabilitySteps>];
        nested [RunNested] on [Leaf] needs [Cap<CapabilityWithContribution>];
        capability_branch [RunCapabilityBranch] on [Leaf] needs [
            SequentialNeeds<List![Ref<Data>, Cap<CapabilitySteps>]>
        ];
        read_selected [ReadSelected] on [Root] needs [SequentialNeeds<List![At<Data, Ref<Data>>]>];
        selected_steps [SelectedSteps] on [Root] needs [
            SequentialNeeds<List![At<Data, Cap<CapabilitySteps>>]>
        ];
        capability_at [RunCapabilityAt] on [Root] needs [At<Data, Cap<CapabilitySteps>>];
        request_change [RequestChange] on [Leaf] needs [Fire<ChangeRequested>];
        capability_per_child [RunCapabilityPerChild] on [Root] needs [
            EachChild<RootMark, Data, Cap<CapabilitySteps>>
        ];
    }
}

fn leaf_at(key: u32) -> KeyAddress<Root, Leaf> {
    KeyAddress::child::<Leaf, _>(key)
}

fn with_leaves(keys: &[u32]) -> Driver<Q> {
    let mut driver = Driver::<Q>::new(StillClock, (), list![(), ()], ());
    let root = KeyAddress::here();
    assert_eq!(
        driver.operate(&root, |view| {
            for &key in keys {
                view.requests.push(NodeRequest::new(root.clone(), key));
            }
        }),
        Ok(Some(())),
    );
    driver
}

fn with_leaf() -> (Driver<Q>, KeyAddress<Root, Leaf>) {
    (with_leaves(&[1]), leaf_at(1))
}

fn change_and_fire<P: Pos, S: BranchSource>(
    sequence: Sequential<'_, List![Mut<Data>, Fire<Changed>], P, S>,
) {
    let (value, sequence) = sequence.next(|data| {
        assert!(data.seen.is_empty());
        data.value += 1;
        data.value
    });
    sequence.next(|mut firing| firing.fire(value));
}

fn assert_observations(driver: &mut Driver<Q>, leaf: &KeyAddress<Root, Leaf>) {
    assert_eq!(
        driver.operate(leaf, |view| ViewField::<Data>::field(&view).seen.clone()),
        Ok(Some(vec![
            (Observer::OwnerRoot, 1),
            (Observer::OwnerLeaf, 1),
            (Observer::LaterRoot, 1),
        ])),
    );
}

#[test]
fn part_needs_fires_inside_its_own_branch() {
    let (mut driver, leaf) = with_leaf();
    assert_eq!(
        driver.operate_named().contribution(&leaf, |branches| {
            let ((), branches) = branches.next(change_and_fire);
            let (value, _) = branches.next(|data| {
                assert_eq!(data.seen.len(), 3);
                data.value
            });
            value
        }),
        Ok(Some(1)),
    );
    assert_observations(&mut driver, &leaf);
}

#[test]
fn scoped_contribution_can_lend_a_sequence_directly() {
    let (mut driver, leaf) = with_leaf();
    assert_eq!(
        driver.operate_named().direct(&leaf, change_and_fire),
        Ok(Some(())),
    );
    assert_observations(&mut driver, &leaf);
}

#[test]
fn scoped_capability_and_contribution_can_lend_fields_directly() {
    let (mut driver, leaf) = with_leaf();
    assert_eq!(
        driver
            .operate_named()
            .update(&leaf, |Assembled(data)| data.value = 7),
        Ok(Some(())),
    );
    assert_eq!(
        driver.operate_named().read(&leaf, |data| data.value),
        Ok(Some(7))
    );
}

#[test]
fn capability_assembles_and_fires_its_own_sequence() {
    let (mut driver, leaf) = with_leaf();
    assert_eq!(
        driver
            .operate_named()
            .capability(&leaf, |Assembled(steps)| change_and_fire(steps)),
        Ok(Some(())),
    );
    assert_observations(&mut driver, &leaf);
}

#[test]
fn capability_assembles_and_fires_a_contributions_sequence() {
    let (mut driver, leaf) = with_leaf();
    assert_eq!(
        driver
            .operate_named()
            .nested(&leaf, |Assembled(steps)| change_and_fire(steps)),
        Ok(Some(())),
    );
    assert_observations(&mut driver, &leaf);
}

#[test]
fn capability_can_be_one_branch_of_a_sequence() {
    let (mut driver, leaf) = with_leaf();
    assert_eq!(
        driver.operate_named().capability_branch(&leaf, |branches| {
            let (before, branches) = branches.next(|data| (data.value, data.seen.len()));
            assert_eq!(before, (0, 0));
            branches.next(|Assembled(steps)| change_and_fire(steps));
        }),
        Ok(Some(())),
    );
    assert_observations(&mut driver, &leaf);
}

#[test]
#[should_panic(expected = "Leaf` returned None although its anchor is live")]
fn a_short_loan_reports_a_missing_target_at_the_selector() {
    let mut driver = with_leaves(&[1]);
    let _ = driver
        .operate_named()
        .read_selected(&KeyAddress::here(), |steps| {
            steps.next(|_| ());
        });
}

#[test]
fn a_short_loan_can_relocate_a_sequence() {
    let mut driver = with_leaves(&[1, 2]);
    assert_eq!(
        driver
            .operate_named()
            .selected_steps(&KeyAddress::here(), |outer| {
                outer.next(|Assembled(steps)| change_and_fire(steps));
            }),
        Ok(Some(())),
    );
    assert_observations(&mut driver, &leaf_at(2));
}

#[test]
#[should_panic(expected = "At selector")]
fn a_short_loan_reports_the_selector_before_running_a_missing_sequence() {
    let mut driver = with_leaves(&[1]);
    let _ = driver
        .operate_named()
        .selected_steps(&KeyAddress::here(), |outer| {
            outer.next(|_| panic!("missing sequence was exposed"));
        });
}

#[test]
fn capability_at_fires_from_the_selected_leaf() {
    let mut driver = with_leaves(&[1, 2]);
    assert_eq!(
        driver
            .operate_named()
            .capability_at(&KeyAddress::here(), |Assembled(steps)| change_and_fire(
                steps
            )),
        Ok(Some(())),
    );
    assert_observations(&mut driver, &leaf_at(2));
    assert_eq!(
        driver.operate(&leaf_at(1), |view| {
            let data = ViewField::<Data>::field(&view);
            (data.value, data.seen.len())
        }),
        Ok(Some((0, 0))),
    );
}

#[test]
fn reaction_can_fire_through_its_capability_need() {
    let mut driver = with_leaves(&[1, 2]);
    let leaf = leaf_at(2);
    assert_eq!(
        driver
            .operate_named()
            .request_change(&leaf, |mut firing| firing.fire(())),
        Ok(Some(())),
    );
    assert_observations(&mut driver, &leaf);
    assert_eq!(
        driver.operate(&leaf_at(1), |view| {
            let data = ViewField::<Data>::field(&view);
            (data.value, data.seen.len())
        }),
        Ok(Some((0, 0))),
    );
}

#[test]
fn each_child_capability_fires_once_at_each_member() {
    let mut driver = with_leaves(&[2, 1]);
    assert_eq!(
        driver
            .operate_named()
            .capability_per_child(&KeyAddress::here(), |mut scope| {
                let mut visited = Vec::new();
                scope.for_each_mut(|&key, Assembled(steps)| {
                    change_and_fire(steps);
                    visited.push(key);
                });
                visited
            }),
        Ok(Some(vec![2, 1])),
    );
    assert_observations(&mut driver, &leaf_at(2));
    assert_observations(&mut driver, &leaf_at(1));
}
