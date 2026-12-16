use crate::client::*;
use nitori_driver::{
    __private::calls::StillClock,
    component::{ArgsOf, Build, Component, Part, PartList},
    composition,
    driver::{Driver, Edit, HandlerFor},
    export_needs,
    id::Numbered,
    need::{Mut, OwnSplit, Pos, Ref, Requests, Under, View},
    nitori_hetero::{List, list},
    part,
    request::{HandleRequest, NodeRequest, UndeliveredReason},
    structure::{KeyAddress, NodeKind, SlotVec},
};

mod local {
    use crate::client::*;
    use nitori_driver::{
        __private::calls::StillClock,
        component::{ArgsOf, Build, Component, Part, PartList},
        composition,
        driver::{Driver, OperateError},
        export_needs,
        id::Numbered,
        need::{Pos, View},
        nitori_hetero::list,
        part,
        structure::KeyAddress,
    };

    #[derive(Numbered)]
    struct LocalCounter;

    #[export_needs]
    impl<L: PartList<L>> Build<LocalCounter, L, Leaf> for Counter {
        fn build<P: Pos>(
            start: &mut u32,
            _: &(),
            _: &ArgsOf<L>,
            _: View<'_, Self::BuildNeeds, P>,
        ) -> Self {
            Self(*start)
        }
    }

    #[export_needs]
    impl<L: PartList<L>> Component<LocalCounter, L, Leaf> for Counter {}

    part! {
        impl<L> Part<L> for LocalCounter {
            type Args = ();
            components [Leaf: [Counter]];
            reactions [Leaf: [Changed => Apply]];
        }
    }

    struct Local;

    composition! {
        impl for Local: Leaf, StillClock, ();
        parts [LocalCounter];
        views { LocalView for Leaf; }
    }

    pub(super) fn bump_local_counter() -> Result<Option<u32>, OperateError> {
        let mut driver = Driver::<Local>::new(StillClock, 11, list![()], ());
        bump_and_fire(&mut driver, &KeyAddress::here())
    }
}

mod gauged {
    #![allow(
        clippy::type_complexity,
        reason = "the generated loan names the exported needs as written in the part crate"
    )]

    use crate::client::*;
    use nitori_driver::{
        __private::calls::StillClock,
        composition,
        driver::{Driver, OperateError},
        need::Mut,
        nitori_hetero::list,
        structure::KeyAddress,
    };

    struct Gauged;

    composition! {
        impl for Gauged: Leaf, StillClock, ();
        parts [GaugePart];
        views { GaugedView for Leaf; }
    }

    /// Lends a component whose exported needs name a path of the part crate.
    pub(super) fn lend_gauge() -> Result<Option<u32>, OperateError> {
        let mut driver = Driver::<Gauged>::new(StillClock, 5, list![()], ());
        driver.lend::<Leaf, Mut<Gauge>, _>(&KeyAddress::here(), |gauge| {
            gauge.0 += 1;
            gauge.0
        })
    }
}

#[derive(Numbered)]
struct Root;

impl NodeKind for Root {
    type Children = List![SlotVec<u32, Leaf>];
    type Request = AddLeaf;
    type Handler = InsertLeaf;
}

struct AddLeaf {
    key: u32,
    value: u32,
}

struct InsertLeaf;

#[export_needs]
impl HandleRequest<Root, ()> for InsertLeaf {
    type Needs = List![];

    fn handle<P: HandlerFor<Root, Self, ()>>(mut edit: Edit<'_, Root, P>, request: AddLeaf) {
        edit.add::<Leaf, _>(request.key, request.value).unwrap();
    }

    fn undelivered<R: NodeKind>(_: NodeRequest<R, Root>, _: UndeliveredReason) {}
}

#[derive(Numbered)]
struct AncestorCounter;

#[export_needs]
impl<L: PartList<L>> Build<AncestorCounter, L, Root> for Counter {
    fn build<P: Pos>(_: &mut (), _: &(), _: &ArgsOf<L>, _: View<'_, Self::BuildNeeds, P>) -> Self {
        Self(20)
    }
}

#[export_needs]
impl<L: PartList<L>> Component<AncestorCounter, L, Root> for Counter {}

#[export_needs]
impl<L: PartList<L>> Build<AncestorCounter, L, Leaf> for LeafValue {
    fn build<P: Pos>(
        start: &mut u32,
        _: &(),
        _: &ArgsOf<L>,
        _: View<'_, Self::BuildNeeds, P>,
    ) -> Self {
        Self(*start)
    }
}

#[export_needs]
impl<L: PartList<L>> Component<AncestorCounter, L, Leaf> for LeafValue {}

part! {
    impl<L> Part<L> for AncestorCounter {
        type Args = ();
        components [Root: [Counter], Leaf: [LeafValue]];
        reactions [Leaf: [Changed => Apply]];
    }
}

struct Nested;

composition! {
    impl for Nested: Root, StillClock, ();
    parts [AncestorCounter];
    views {
        RootView for Root;
        LeafView for Leaf under Root key u32;
    }
    handlers [Root: InsertLeaf];
    locators { [LeafValue] on [Leaf] => |_, _| KeyAddress::<Root, Root>::child::<Leaf, _>(4_u32); }
}

#[test]
fn a_generic_client_lends_a_local_or_ancestor_counter() {
    let mut nested = Driver::<Nested>::new(StillClock, (), list![()], ());
    let root = KeyAddress::here();
    let child = KeyAddress::<Root, Root>::child::<Leaf, _>(4_u32);
    let sibling = KeyAddress::<Root, Root>::child::<Leaf, _>(9_u32);

    assert_eq!(local::bump_local_counter(), Ok(Some(16)));
    assert_eq!(bump_and_fire(&mut nested, &child), Ok(None));

    assert_eq!(
        nested.lend::<Root, Requests<NodeRequest<Root, Root>>, _>(&root, |requests| {
            requests.push(NodeRequest::new(root.clone(), AddLeaf { key: 4, value: 7 }));
            requests.push(NodeRequest::new(root.clone(), AddLeaf { key: 9, value: 3 }));
        }),
        Ok(Some(()))
    );
    assert_eq!(bump_and_fire(&mut nested, &child), Ok(Some(25)));
    assert_eq!(bump_and_fire(&mut nested, &sibling), Ok(Some(30)));

    assert_eq!(
        read_selected(&mut nested, &root),
        Ok(Some(SelectedValues {
            leaf: 7,
            counter: 30,
            shared_slot: true,
        }))
    );
}

#[test]
fn each_child_reborrows_an_ancestor_and_under_preserves_branch_keys() {
    let mut driver = Driver::<Nested>::new(StillClock, (), list![()], ());
    let root = KeyAddress::here();
    let child = KeyAddress::<Root, Root>::child::<Leaf, _>(4_u32);
    let sibling = KeyAddress::<Root, Root>::child::<Leaf, _>(9_u32);

    assert_eq!(
        driver.lend::<Root, Children, _>(&root, |scope| scope.keys().count()),
        Ok(Some(0))
    );
    assert_eq!(
        driver.lend::<Root, Requests<NodeRequest<Root, Root>>, _>(&root, |requests| {
            requests.push(NodeRequest::new(root.clone(), AddLeaf { key: 4, value: 7 }));
            requests.push(NodeRequest::new(root.clone(), AddLeaf { key: 9, value: 3 }));
        }),
        Ok(Some(()))
    );
    assert_eq!(
        update_children(&mut driver, &child),
        Ok(Some(vec![(4, 20), (9, 27)]))
    );

    type Members = Under<Counter, Mut<LeafValue>>;
    assert_eq!(
        driver.lend::<Leaf, Members, _>(&child, |mut view| {
            let OwnSplit {
                mut own,
                others: other,
            } = view.split_own();
            assert_eq!(own.keys().copied().collect::<Vec<_>>(), [4]);
            assert_eq!(other.get(&9).unwrap().0, 33);
            let own = own.get_mut(&4).unwrap();
            own.0 += 1;
            own.0
        }),
        Ok(Some(35))
    );
    assert_eq!(
        read_members(&mut driver, &sibling),
        Ok(Some(vec![(4, 35), (9, 33)]))
    );
    assert_eq!(
        driver.lend::<Root, Ref<Counter>, _>(&root, |counter| counter.0),
        Ok(Some(30))
    );
}

#[test]
fn a_component_exported_by_the_part_crate_lends_through_its_own_aliases() {
    assert_eq!(gauged::lend_gauge(), Ok(Some(6)));
}

mod optional {
    #![allow(
        clippy::type_complexity,
        reason = "the generated loan names the exported needs as written in the part crate"
    )]

    use crate::client::*;
    use core::marker::PhantomData;
    use nitori_driver::{
        __private::calls::StillClock,
        composition,
        driver::Driver,
        id::{False, True},
        need::{Fire, Ref},
        nitori_hetero::list,
        structure::KeyAddress,
    };

    struct Gauged<C: GaugeChoices>(PhantomData<C>);
    composition! {
        impl<C: GaugeChoices> for Gauged<C>: Leaf, StillClock, ();
        parts [GaugePart, WatchGauge<C>];
        views { GaugeView for Leaf; }
        scoped {
            change [ChangeGauge] on [Leaf] needs [Fire<Changed>];
            read [ReadGauge] on [Leaf] needs [Ref<Gauge>];
        }
    }

    fn change<C: GaugeChoices>() -> u32 {
        let mut driver = Driver::<Gauged<C>>::new(StillClock, 5, list![(), ()], ());
        let leaf = KeyAddress::here();
        driver
            .operate_named()
            .change(&leaf, |mut fire| fire.fire(3))
            .unwrap()
            .unwrap();
        driver
            .operate_named()
            .read(&leaf, |gauge| gauge.0)
            .unwrap()
            .unwrap()
    }

    #[test]
    fn exported_condition_uses_the_consumers_choice() {
        struct On;
        impl GaugeChoices for On {
            type Watch = True;
        }
        struct Off;
        impl GaugeChoices for Off {
            type Watch = False;
        }
        assert_eq!(change::<On>(), 8);
        assert_eq!(change::<Off>(), 5);
    }
}
