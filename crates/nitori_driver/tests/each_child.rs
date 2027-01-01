//! Borrow a shared ancestor exclusively in successive child visits.
#![allow(missing_docs)]
#![feature(impl_trait_in_assoc_type)]
#![allow(dead_code, reason = "the test exercises selected generated views")]

use nitori_driver::{
    clock::NoClock,
    component::{ArgsOf, Build, Component, Part, PartList},
    composition,
    driver::{Driver, Edit, HandlerFor, ViewField},
    export_needs,
    id::Numbered,
    need::{At, EachChild, Mut, Pos, Ref, SequentialNeeds, Under, View},
    nitori_hetero::{List, list, list_pat},
    part,
    request::{HandleRequest, NodeRequest, UndeliveredReason},
    structure::{KeyAddress, NodeKind, SlotVec},
};

#[derive(Numbered)]
pub struct Root;
impl NodeKind for Root {
    type Children = List![SlotVec<u32, Leaf>];
    type Request = Add;
    type Handler = AddLeaf;
}

#[derive(Numbered)]
pub struct Leaf;
impl NodeKind for Leaf {
    type Children = List![];
    type Start = u32;
}

pub struct Add {
    key: u32,
    value: u32,
}

pub struct AddLeaf;
#[export_needs]
impl HandleRequest<Root, u8> for AddLeaf {
    type Needs = List![];

    fn handle<P: HandlerFor<Root, Self, u8>>(mut edit: Edit<'_, Root, P>, add: Add) {
        edit.add::<Leaf, _>(add.key, add.value).unwrap();
    }

    fn undelivered<R: NodeKind>(_: NodeRequest<R, Root>, _: UndeliveredReason) {}
}

#[derive(Numbered)]
pub struct Fields;
part! {
    impl<L> Part<L> for Fields {
        type Args = ();
        components [Root: [RootMark], Leaf: [LeafValue]];
    }
}

#[derive(Numbered)]
pub struct RootMark(u32);

#[export_needs]
impl<L: PartList<L>> Build<Fields, L, Root> for RootMark {
    fn build<P: Pos>(_: &mut (), _: &(), _: &ArgsOf<L>, _: View<'_, Self::BuildNeeds, P>) -> Self {
        Self(10)
    }
}

#[export_needs]
impl<L: PartList<L>> Component<Fields, L, Root> for RootMark {}

#[derive(Numbered)]
pub struct LeafValue(u32);

#[export_needs]
impl<L: PartList<L>> Build<Fields, L, Leaf> for LeafValue {
    fn build<P: Pos>(
        value: &mut u32,
        _: &(),
        _: &ArgsOf<L>,
        _: View<'_, Self::BuildNeeds, P>,
    ) -> Self {
        Self(*value)
    }
}

#[export_needs]
impl<L: PartList<L>> Component<Fields, L, Leaf> for LeafValue {}

struct Q;
composition! {
    impl for Q: Root, NoClock, u8;
    parts [Fields];
    views {
        // Public views and kinds do not make the private composition public.
        pub RootView for Root;
        pub LeafView for Leaf under Root key u32;
    }
    handlers [Root: AddLeaf];
    locators { [RootMark] on [Root] => |_root, _from| KeyAddress::here(); }
    scoped {
        ordered [Ordered] on [Root] needs [SequentialNeeds<List![
            Under<RootMark, Ref<RootMark>>,
            At<RootMark, Mut<RootMark>>,
            EachChild<RootMark, LeafValue, List![Mut<RootMark>, Mut<LeafValue>]>
        ]>];
        leaves [Leaves] on [Root]
            needs [EachChild<RootMark, LeafValue, List![Mut<RootMark>, Mut<LeafValue>]>];
    }
}

#[test]
fn each_child_reborrows_the_same_ancestor_in_storage_order() {
    let mut driver = Driver::<Q>::new(NoClock, (), list![()], 0);
    let root = KeyAddress::here();

    assert_eq!(
        driver.operate_named().leaves(&root, |mut scope| {
            assert!(scope.keys().next().is_none());
            scope.for_each_mut(|_, _| panic!("the root has no leaves"));
        }),
        Ok(Some(()))
    );
    assert_eq!(
        driver.operate(&root, |view| ViewField::<RootMark>::field(&view).0),
        Ok(Some(10))
    );

    assert_eq!(
        driver.operate(&root, |view| {
            view.requests.push(NodeRequest::new(
                KeyAddress::here(),
                Add { key: 9, value: 3 },
            ));
            view.requests.push(NodeRequest::new(
                KeyAddress::here(),
                Add { key: 3, value: 5 },
            ));
        }),
        Ok(Some(()))
    );
    let result = driver.operate_named().leaves(&root, |mut scope| {
        let keys: Vec<u32> = scope.keys().copied().collect();
        let mut before = Vec::new();
        scope.for_each_mut(|&key, list_pat![root, leaf]| {
            before.push((key, root.0, leaf.0));
            root.0 += leaf.0;
            leaf.0 += root.0;
        });
        (keys, before)
    });
    assert_eq!(result, Ok(Some((vec![9, 3], vec![(9, 10, 3), (3, 13, 5)]))));
    assert_eq!(
        driver.operate(&root, |view| ViewField::<RootMark>::field(&view).0),
        Ok(Some(18))
    );
    for (key, expected) in [(9, 16), (3, 23)] {
        let leaf = KeyAddress::<Root, Root>::child::<Leaf, _>(key);
        assert_eq!(
            driver.operate(&leaf, |view| ViewField::<LeafValue>::field(&view).0),
            Ok(Some(expected))
        );
    }
}

#[test]
fn branches_can_borrow_under_at_and_each_child_in_order() {
    let mut driver = Driver::<Q>::new(NoClock, (), list![()], 0);
    let root = KeyAddress::here();
    assert_eq!(
        driver.operate(&root, |view| {
            view.requests.push(NodeRequest::new(
                KeyAddress::here(),
                Add { key: 4, value: 3 },
            ));
        }),
        Ok(Some(()))
    );
    let seen = driver.operate_named().ordered(&root, |sequence| {
        let (initial, sequence) = sequence.next(|root| root.into_inner().0);
        let (_, sequence) = sequence.next(|root| root.0 += 5);
        let (at_child, _) = sequence.next(|mut children| {
            let mut seen = None;
            children.for_each_mut(|&key, list_pat![root, leaf]| {
                root.0 += leaf.0;
                seen = Some((key, root.0));
            });
            seen
        });
        (initial, at_child)
    });
    assert_eq!(seen, Ok(Some((10, Some((4, 18))))));
}
