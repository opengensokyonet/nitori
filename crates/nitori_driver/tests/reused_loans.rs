//! Reused loans must select the owning part in each composition.
#![feature(impl_trait_in_assoc_type)]

use nitori_driver::{
    __private::calls::StillClock,
    component::{ArgsOf, Build, Component, Part, PartList},
    composition,
    driver::{Driver, Edit, HandlerFor},
    export_needs,
    id::Numbered,
    need::{FromPart, Mut, Pos, Ref, SequentialNeeds, View},
    nitori_hetero::{List, list, list_pat},
    part,
    react::{NodeStarted, Reaction},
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
struct Active;
part! {
    impl<L> Part<L> for Active {
        type Args = u32;
        components [Root: [Step], Leaf: [Total]];
        reactions [Leaf: [NodeStarted<Leaf> => Advance]];
    }
}

// An index from the smaller composition still selects a field of the right
// type here, but its value belongs to a different part.
#[derive(Numbered)]
struct Spare;
part! {
    impl<L> Part<L> for Spare {
        type Args = u32;
        components [Root: [Step], Leaf: [Total]];
    }
}

macro_rules! field {
    ($name:ident on $node:ident) => {
        #[derive(Numbered)]
        struct $name(u32);

        #[export_needs]
        impl<O: Part<L, Args = u32>, L: PartList<L>> Build<O, L, $node> for $name {
            fn build<P: Pos>(
                _: &mut (),
                initial: &u32,
                _: &ArgsOf<L>,
                _: View<'_, Self::BuildNeeds, P>,
            ) -> Self {
                Self(*initial)
            }
        }

        #[export_needs]
        impl<O: Part<L>, L: PartList<L>> Component<O, L, $node> for $name {}
    };
}

field!(Step on Root);
field!(Total on Leaf);

fn advance_total(list_pat![step, total, again]: List![&Step, &mut Total, &Step]) -> u32 {
    let before = total.0;
    total.0 += step.0 + again.0;
    before
}

struct Advance;
#[export_needs]
impl Reaction<NodeStarted<Leaf>> for Advance {
    type Needs = List![
        FromPart<Active, Ref<Step>>,
        FromPart<Active, Mut<Total>>,
        FromPart<Active, Ref<Step>>,
    ];

    fn run<P: Pos>(view: View<'_, Self::Needs, P>, _: ()) {
        advance_total(view);
    }
}

macro_rules! layout {
    ($module:ident, $($part:ident => $initial:literal),+) => {
        mod $module {
            use super::*;

            struct Q;
            composition! {
                impl for Q: Root, StillClock, ();
                parts [$($part),+];
                views {
                    RootView for Root;
                    LeafView for Leaf under Root key u32;
                }
                handlers [Root: AddLeaf];
                scoped {
                    advance [AdvanceOnce] on [Leaf] needs [List![
                        FromPart<Active, Ref<Step>>,
                        FromPart<Active, Mut<Total>>,
                        FromPart<Active, Ref<Step>>,
                    ]];
                    twice [AdvanceTwice] on [Leaf] needs [SequentialNeeds<List![
                        List![
                            FromPart<Active, Ref<Step>>,
                            FromPart<Active, Mut<Total>>,
                            FromPart<Active, Ref<Step>>,
                        ],
                        List![
                            FromPart<Active, Ref<Step>>,
                            FromPart<Active, Mut<Total>>,
                            FromPart<Active, Ref<Step>>,
                        ],
                    ]>];
                }
            }

            #[test]
            fn flat_lifecycle_keeps_its_named_fields() {
                let step = Step(4);
                let mut total = Total(1);
                let mut loan = LeafViewLifecycle0Loan::from_fields(&step, &mut total);
                let fields: LeafViewLifecycle0Fields0<'_> = loan.lend_0();
                fields.need_1.0 += fields.need_0.0 + fields.need_2.0;
                assert_eq!(total.0, 9);
            }

            #[test]
            fn reaction_and_operations_reborrow_the_active_fields() {
                let mut driver = Driver::<Q>::new(StillClock, (), list![$($initial),+], ());
                let root = KeyAddress::here();
                let leaf = KeyAddress::<Root, Root>::child::<Leaf, _>(7);
                assert_eq!(
                    driver.operate(&root, |view| {
                        view.requests.push(NodeRequest::new(KeyAddress::here(), 7));
                    }),
                    Ok(Some(())),
                );
                assert_eq!(
                    driver.operate_named().twice(&leaf, |sequence| {
                        let (first, sequence) = sequence.next(advance_total);
                        let (second, _) = sequence.next(advance_total);
                        (first, second)
                    }),
                    Ok(Some((9, 15))),
                );
                assert_eq!(
                    driver.operate_named().advance(&leaf, |list_pat![step, total, again]| {
                        total.0 += step.0 + again.0;
                        (step.0, total.0, again.0)
                    }),
                    Ok(Some((3, 27, 3))),
                );
            }
        }
    };
}

layout!(alone, Active => 3);
layout!(shifted, Spare => 101, Active => 3);
