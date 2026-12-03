//! Keyed lending of an optional child below a nested anchor.
#![feature(impl_trait_in_assoc_type)]

use nitori_driver::{
    __private::calls::StillClock,
    component::{ArgsOf, Build, Component, Part, PartList},
    composition,
    driver::{Driver, Edit, HandlerFor, ViewField},
    export_needs,
    id::Numbered,
    need::{EachChild, Mut, Pos, View},
    nitori_hetero::{List, list},
    part,
    request::{HandleRequest, NodeRequest, UndeliveredReason},
    structure::{AtMostOne, KeyAddress, NodeKind, SlotVec},
};

const EMPTY_BRANCH: u32 = 3;
const OCCUPIED_BRANCH: u32 = 7;
const ANCHOR_KEY: u32 = 11;

#[derive(Numbered)]
struct Root;
impl NodeKind for Root {
    type Children = List![SlotVec<u32, Branch>];
    type Request = ();
    type Handler = Populate;
}

#[derive(Numbered)]
struct Branch;
impl NodeKind for Branch {
    type Children = List![SlotVec<u32, Anchor>];
}

#[derive(Numbered)]
struct Anchor;
impl NodeKind for Anchor {
    type Children = List![AtMostOne<Leaf>];
}

#[derive(Numbered)]
struct Leaf;
impl NodeKind for Leaf {
    type Children = List![];
    type Start = u32;
}

struct Populate;
#[export_needs]
impl HandleRequest<Root, ()> for Populate {
    type Needs = List![];

    fn handle<P: HandlerFor<Root, Self, ()>>(mut edit: Edit<'_, Root, P>, (): ()) {
        // Both anchors use the same key in their respective branches.
        for key in [EMPTY_BRANCH, OCCUPIED_BRANCH] {
            edit.add::<Branch, _>(key, ()).unwrap();
            edit.child::<Branch, _>(&key)
                .unwrap()
                .add::<Anchor, _>(ANCHOR_KEY, ())
                .unwrap();
        }
        edit.child::<Branch, _>(&OCCUPIED_BRANCH)
            .unwrap()
            .child::<Anchor, _>(&ANCHOR_KEY)
            .unwrap()
            .add::<Leaf, _>((), 20)
            .unwrap();
    }

    fn undelivered<R: NodeKind>(_: NodeRequest<R, Root>, reason: UndeliveredReason) {
        panic!("the root must receive the request to populate the tree: {reason:?}");
    }
}

#[derive(Numbered)]
struct Fields;
part! {
    impl<L> Part<L> for Fields {
        type Args = ();
        components [Anchor: [AnchorMark], Leaf: [LeafValue]];
    }
}

#[derive(Numbered)]
struct AnchorMark;

#[export_needs]
impl<L: PartList<L>> Build<Fields, L, Anchor> for AnchorMark {
    fn build<P: Pos>(_: &mut (), _: &(), _: &ArgsOf<L>, _: View<'_, Self::BuildNeeds, P>) -> Self {
        Self
    }
}

#[export_needs]
impl<L: PartList<L>> Component<Fields, L, Anchor> for AnchorMark {}

#[derive(Numbered)]
struct LeafValue(u32);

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
    impl for Q: Root, StillClock, ();
    parts [Fields];
    views {
        RootView for Root;
        BranchView for Branch under Root key u32;
        AnchorView for Anchor under Branch key u32;
        LeafView for Leaf under Anchor;
    }
    handlers [Root: Populate];
    scoped {
        leaf [LeafScope] on [Anchor] needs [EachChild<AnchorMark, LeafValue, Mut<LeafValue>>];
    }
}

fn below_branch<T>(branch: u32, at: KeyAddress<Anchor, T>) -> KeyAddress<Root, T> {
    KeyAddress::<Root, Root>::below::<Branch, _, T>(
        branch,
        KeyAddress::<Branch, Branch>::below::<Anchor, _, T>(ANCHOR_KEY, at),
    )
}

#[test]
fn with_unit_key_lends_the_optional_child_of_a_nested_anchor() {
    let mut driver = Driver::<Q>::new(StillClock, (), list![()], ());
    let root = KeyAddress::here();
    assert_eq!(
        driver.operate(&root, |view| {
            view.requests.push(NodeRequest::new(KeyAddress::here(), ()));
        }),
        Ok(Some(()))
    );

    let empty = below_branch(EMPTY_BRANCH, KeyAddress::here());
    let occupied = below_branch(OCCUPIED_BRANCH, KeyAddress::here());
    assert_eq!(
        driver.operate_named().leaf(&empty, |mut scope| {
            scope.with_key(&(), |_| panic!("the optional child is absent"))
        }),
        Ok(Some(None::<()>))
    );
    assert_eq!(
        driver.operate_named().leaf(&occupied, |mut scope| {
            scope.with_key(&(), |value| {
                let before = value.0;
                value.0 += 5;
                before
            })
        }),
        Ok(Some(Some(20)))
    );

    let leaf = below_branch(OCCUPIED_BRANCH, KeyAddress::child::<Leaf, _>(()));
    assert_eq!(
        driver.operate(&leaf, |view| ViewField::<LeafValue>::field(&view).0),
        Ok(Some(25))
    );
}
