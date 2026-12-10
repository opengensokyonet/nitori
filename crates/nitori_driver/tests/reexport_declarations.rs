//! Integration coverage for `#[nitori_driver::reexport_declarations]`.
#![feature(impl_trait_in_assoc_type)]
#![allow(clippy::type_complexity)]

use core::{
    marker::PhantomData,
    pin::Pin,
    task::{Context, Poll, Waker},
};

use nitori_call::{LentAccess, call};
use nitori_driver::{
    __private::calls::StillClock,
    call::{CallFamily, CallKind, Composition, Declared, LoanNeeds},
    capability::{Capability, Contribute, Contribution, PartNeeds},
    component::{ArgsOf, Build, Component, Part, PartList},
    composition,
    driver::{Driver, Edit, HandlerFor, ViewField},
    export_needs,
    id::Numbered,
    need::{Cap, Fire, Mut, Pos, Ref, View},
    nitori_hetero::{List, list, list_pat},
    part,
    react::{Reaction, ReactionPoint},
    reexport_declarations,
    request::{HandleRequest, NodeRequest, UndeliveredReason},
    structure::{AtMostOne, KeyAddress, NodeKind},
};

#[derive(Numbered)]
pub struct Root;

impl NodeKind for Root {
    type Children = List![AtMostOne<Child>];
    type Request = u32;
    type Handler = crate::facade::RootHandler;
}

#[derive(Numbered)]
pub struct Child;

impl NodeKind for Child {
    type Children = List![];
}

#[derive(Numbered)]
pub struct Tick;

impl ReactionPoint for Tick {
    type Payload<'a> = u32;
}

#[derive(Numbered)]
pub struct Family;

#[derive(Numbered)]
pub struct Tag;

mod inner {
    use super::*;

    #[derive(Numbered)]
    pub struct Single(pub u32);

    #[export_needs(export)]
    impl<O: Part<L>, L: PartList<L>> Build<O, L, Root> for Single {
        fn build<P: Pos>(_: &mut (), _: &O::Args, _: &ArgsOf<L>, _: View<'_, List![], P>) -> Self {
            Self(7)
        }
    }

    #[export_needs(export)]
    impl<O: Part<L>, L: PartList<L>> Component<O, L, Root> for Single {}

    #[derive(Numbered)]
    pub struct GroupA(pub u32);

    #[export_needs(export)]
    impl<O: Part<L>, L: PartList<L>> Build<O, L, Root> for GroupA {
        fn build<P: Pos>(_: &mut (), _: &O::Args, _: &ArgsOf<L>, _: View<'_, List![], P>) -> Self {
            Self(11)
        }
    }

    #[export_needs(export)]
    impl<O: Part<L>, L: PartList<L>> Component<O, L, Root> for GroupA {}

    #[derive(Numbered)]
    pub struct GroupB(pub u32);

    #[export_needs(export)]
    impl<O: Part<L>, L: PartList<L>> Build<O, L, Root> for GroupB {
        fn build<P: Pos>(_: &mut (), _: &O::Args, _: &ArgsOf<L>, _: View<'_, List![], P>) -> Self {
            Self(13)
        }
    }

    #[export_needs(export)]
    impl<O: Part<L>, L: PartList<L>> Component<O, L, Root> for GroupB {}

    #[derive(Numbered)]
    pub struct InnerGeneric<T>(pub u32, pub PhantomData<fn() -> T>);

    #[export_needs(export)]
    impl<O: Part<L>, L: PartList<L>, T: Numbered + 'static> Build<O, L, Child> for InnerGeneric<T> {
        type BuildNeeds = List![Ref<crate::inner::Single>];

        fn build<P: Pos>(
            _: &mut (),
            _: &O::Args,
            _: &ArgsOf<L>,
            view: View<'_, Self::BuildNeeds, P>,
        ) -> Self {
            let list_pat![single] = view;
            Self(single.0 + 1, PhantomData)
        }
    }

    #[export_needs(export)]
    impl<O: Part<L>, L: PartList<L>, T: Numbered + 'static> Component<O, L, Child> for InnerGeneric<T> {}

    // Same-module type alias re-exporting macro + type namespaces via `self::`.
    #[reexport_declarations(Build, Component)]
    pub type SameModAlias<T> = InnerGeneric<T>;

    #[export_needs(export)]
    impl<Q: Composition<Root = Root>> CallKind<Q, Child> for InnerCall {
        type Needs = List![Mut<crate::inner::Single>];
        type Plan = Declared<Self>;
        type Op = Self;

        fn start(_: &mut ()) -> Self {
            Self::new()
        }
    }

    #[call]
    pub async fn inner_call<
        W: CallFamily<C = InnerCall, K = Child, Q: Composition<Root = Root>>,
    >(
        host: &mut impl LentAccess<Family = W>,
    ) {
        host.with(|mut view| {
            let list_pat![single] = view.needs();
            single.0 += 5;
        });
    }

    pub struct InnerReaction;

    #[export_needs(export)]
    impl Reaction<Tick> for InnerReaction {
        type Needs = Mut<crate::inner::GroupA>;

        fn run<P: Pos>(group_a: View<'_, Self::Needs, P>, delta: u32) {
            group_a.0 += delta;
        }
    }

    pub struct InnerHandler;

    #[export_needs(export)]
    impl HandleRequest<Root, ()> for InnerHandler {
        type Needs = List![Mut<crate::inner::Single>];

        fn handle<P: HandlerFor<Root, Self, ()>>(mut edit: Edit<'_, Root, P>, request: u32) {
            if request == 0 {
                edit.add::<Child, _>((), ()).unwrap();
                return;
            }
            edit.lend(|list_pat![single]| {
                single.0 += request;
            });
        }

        fn undelivered<R: NodeKind>(_: NodeRequest<R, Root>, _: UndeliveredReason) {}
    }

    pub struct InnerCap;

    #[export_needs(export)]
    impl Capability for InnerCap {
        type Needs = List![Ref<crate::inner::Single>, Ref<crate::inner::GroupB>];
        type Object<'a, P: Pos> = u32;

        fn assemble<P: Pos>(
            list_pat![single, group_b]: View<'_, Self::Needs, P>,
        ) -> Self::Object<'_, P> {
            single.0 + group_b.0
        }
    }

    pub struct InnerContribution;

    #[export_needs(export)]
    impl Contribute<Family> for InnerContribution {
        type Needs = Ref<crate::inner::GroupA>;
    }

    #[derive(Numbered)]
    pub struct DeclaredPart;

    part! {
        pub impl<L> Part<L> for DeclaredPart {
            type Args = ();
            type Contributions = List![Contribution<Family, crate::inner::InnerContribution>];
            components [
                Root: [crate::inner::Single, crate::inner::GroupA, crate::inner::GroupB],
                Child: [crate::inner::SameModAlias<Tag>],
            ];
            calls [Child: [crate::inner::InnerCall]];
            reactions [Root: [Tick => crate::inner::InnerReaction]];
        }
    }

    pub mod type_only {
        pub use super::{GroupA, InnerGeneric};
    }
}

mod facade {
    use super::*;

    #[reexport_declarations(Build, Component)]
    pub use super::inner::Single;

    #[reexport_declarations(Build, Component)]
    pub use super::inner::{GroupA, GroupB as RenamedB};

    #[reexport_declarations(Build, Component)]
    pub use super::inner::SameModAlias;

    #[reexport_declarations(CallKind)]
    pub type CallAlias = super::inner::InnerCall;

    #[reexport_declarations(Reaction)]
    pub(crate) use super::inner::InnerReaction as TickReaction;

    #[reexport_declarations(HandleRequest)]
    pub use super::inner::InnerHandler as RootHandler;

    #[reexport_declarations(Capability)]
    pub(super) use super::inner::InnerCap as SumCap;

    #[reexport_declarations(Contribute)]
    pub use super::inner::InnerContribution as ExposedContribution;

    #[reexport_declarations(part)]
    pub use super::inner::DeclaredPart as ExposedPart;

    // `from = ...` overrides the source module when `type_only` did not export callbacks.
    #[reexport_declarations(Build, Component, from = super::inner)]
    pub use super::inner::type_only::GroupA as FromOverrideA;

    #[reexport_declarations(Build, Component, from = super::inner)]
    pub type FromOverrideAlias<T> = super::inner::type_only::InnerGeneric<T>;
}

mod consumer {
    use super::*;

    #[reexport_declarations(Build, Component)]
    use super::facade::{FromOverrideAlias, SameModAlias};

    #[reexport_declarations(part)]
    use super::facade::ExposedPart;

    // Exercise a private `use` item re-exporting callbacks into this module.
    #[reexport_declarations(Capability)]
    use super::facade::SumCap;

    pub struct Q;

    composition! {
        impl for Q: Root, StillClock, ();
        parts [ExposedPart];
        views {
            pub RootView for Root;
            pub ChildView for Child under Root;
        }
        handlers [Root: crate::facade::RootHandler];
        scoped {
            read_sum [ReadSum] on [Root] needs [Cap<SumCap>];
            read_contrib [ReadContrib] on [Root] needs [PartNeeds<Family, Q, ExposedPart>];
        }
    }

    pub fn verify_same_mod_alias_types_match() {
        let _same_type: Option<SameModAlias<Tag>> = None;
        let _override_type: Option<FromOverrideAlias<Tag>> = None;
    }
}

#[test]
fn reexported_declarations_compose_and_run_end_to_end() {
    consumer::verify_same_mod_alias_types_match();
    let mut driver = Driver::<consumer::Q>::new(StillClock, (), list![()], ());

    // Add the child node via `RootHandler`.
    driver
        .operate(&KeyAddress::here(), |view| {
            view.requests.push(NodeRequest::new(KeyAddress::here(), 0));
        })
        .unwrap()
        .unwrap();

    // Poll once so `InnerCall` increments `Single` (7 + 5 = 12).
    assert!(matches!(
        Pin::new(&mut driver).poll(&mut Context::from_waker(Waker::noop())),
        Poll::Pending
    ));

    // Read capability (`Single` 12 + `RenamedB` 13 = 25).
    assert_eq!(
        driver
            .operate_named()
            .read_sum(&KeyAddress::here(), |sum| sum),
        Ok(Some(25)),
    );

    // Read contribution (`GroupA` = 11).
    assert_eq!(
        driver
            .operate_named()
            .read_contrib(&KeyAddress::here(), |val| val.0),
        Ok(Some(11)),
    );

    let child_addr = KeyAddress::<Root, Root>::child::<Child, _>(());
    let alias_val = driver
        .operate(&child_addr, |view| {
            ViewField::<facade::SameModAlias<Tag>>::field(&view).0
        })
        .unwrap()
        .unwrap();
    // `SameModAlias<Tag>` was built before `InnerCall` ran: 7 + 1 = 8.
    assert_eq!(alias_val, 8);

    // Push request via `RootHandler` (`Single`: 12 + 4 = 16), inspect `GroupA` (11), `RenamedB` (13).
    let (group_a_val, renamed_b_val) = driver
        .operate(&KeyAddress::here(), |view| {
            view.requests.push(NodeRequest::new(KeyAddress::here(), 4));
            (
                ViewField::<facade::FromOverrideA>::field(&view).0,
                ViewField::<facade::RenamedB>::field(&view).0,
            )
        })
        .unwrap()
        .unwrap();
    assert_eq!((group_a_val, renamed_b_val), (11, 13));

    // Confirm request handler mutated `Single` (12 + 4 = 16 -> capability sum = 16 + 13 = 29).
    assert_eq!(
        driver
            .operate_named()
            .read_sum(&KeyAddress::here(), |sum| sum),
        Ok(Some(29)),
    );
}

mod alias_consumer {
    use super::*;

    #[derive(Numbered)]
    pub struct AliasPart;

    // Directly register re-exported `type` aliases, `from = ...` overrides, and renamed `use` items.
    part! {
        impl<L> Part<L> for AliasPart {
            type Args = ();
            type Contributions = List![Contribution<Family, crate::facade::ExposedContribution>];
            components [
                Root: [crate::facade::Single, crate::facade::GroupA, crate::facade::RenamedB],
                Child: [crate::facade::SameModAlias<Tag>],
            ];
            calls [Child: [crate::facade::CallAlias]];
            reactions [Root: [Tick => crate::facade::TickReaction]];
        }
    }

    pub struct QAlias;

    composition! {
        impl for QAlias: Root, StillClock, ();
        parts [AliasPart];
        views {
            pub AliasRootView for Root;
            pub AliasChildView for Child under Root;
        }
        handlers [Root: crate::facade::RootHandler];
        scoped {
            fire_tick [FireTick] on [Root] needs [Fire<Tick>];
            read_alias [ReadAlias] on [Child] needs [Ref<crate::facade::SameModAlias<Tag>>];
            read_contrib [ReadAliasContrib] on [Root] needs [PartNeeds<Family, QAlias, AliasPart>];
        }
    }

    #[test]
    fn part_and_composition_consume_reexported_type_aliases_and_renames() {
        let mut driver = Driver::<QAlias>::new(StillClock, (), list![()], ());
        driver
            .operate(&KeyAddress::here(), |view| {
                view.requests.push(NodeRequest::new(KeyAddress::here(), 0));
            })
            .unwrap()
            .unwrap();

        assert!(matches!(
            Pin::new(&mut driver).poll(&mut Context::from_waker(Waker::noop())),
            Poll::Pending
        ));

        driver
            .operate_named()
            .fire_tick(&KeyAddress::here(), |mut firing| firing.fire(9))
            .unwrap()
            .unwrap();

        let child_addr = KeyAddress::<Root, Root>::child::<Child, _>(());
        let alias_val = driver
            .operate_named()
            .read_alias(&child_addr, |val| val.0)
            .unwrap()
            .unwrap();
        let group_a_val = driver
            .operate(&KeyAddress::here(), |view| {
                ViewField::<facade::GroupA>::field(&view).0
            })
            .unwrap()
            .unwrap();
        let contrib_val = driver
            .operate_named()
            .read_contrib(&KeyAddress::here(), |val| val.0)
            .unwrap()
            .unwrap();

        assert_eq!(alias_val, 8);
        assert_eq!(group_a_val, 20);
        assert_eq!(contrib_val, 20);
    }
}

mod override_consumer {
    use super::*;

    #[derive(Numbered)]
    pub struct OverridePart;

    part! {
        impl<L> Part<L> for OverridePart {
            type Args = ();
            components [
                Root: [crate::facade::Single, crate::facade::FromOverrideA],
                Child: [crate::facade::FromOverrideAlias<Tag>],
            ];
        }
    }

    pub struct QOverride;

    composition! {
        impl for QOverride: Root, StillClock, ();
        parts [OverridePart];
        views {
            pub OverrideRootView for Root;
            pub OverrideChildView for Child under Root;
        }
        handlers [Root: crate::facade::RootHandler];
    }

    #[test]
    fn from_override_composes_without_type_only_callbacks() {
        let mut driver = Driver::<QOverride>::new(StillClock, (), list![()], ());
        driver
            .operate(&KeyAddress::here(), |view| {
                view.requests.push(NodeRequest::new(KeyAddress::here(), 0));
            })
            .unwrap()
            .unwrap();
        let child_addr = KeyAddress::<Root, Root>::child::<Child, _>(());
        let val = driver
            .operate(&child_addr, |view| {
                ViewField::<facade::FromOverrideAlias<Tag>>::field(&view).0
            })
            .unwrap()
            .unwrap();
        assert_eq!(val, 8);
    }
}
