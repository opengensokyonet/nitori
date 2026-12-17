//! Exercises authority-gated external lending via `Driver::lend_public` and
//! `Driver::lend_authorized`.
#![feature(impl_trait_in_assoc_type)]
#![allow(dead_code, reason = "the test exercises selected generated views")]

use core::{
    future::Future,
    pin::Pin,
    task::{Context, Poll, Waker},
    time::Duration,
};
use std::panic::{AssertUnwindSafe, catch_unwind};

use nitori_driver::{
    __private::calls::StillClock,
    capability::Capability,
    component::{ArgsOf, Build, Component, Part, PartList},
    composition,
    driver::{AuthorizedCapability, AuthorizedNeed, Driver, Edit, ExternalAuthority, HandlerFor},
    export_needs,
    id::Numbered,
    need::{
        At, Cap, Clock, EachChild, Fire, Mut, Pos, Ref, Requests, SequentialNeeds, Under, View,
        WakerOf, Wakes,
    },
    nitori_hetero::{List, list, list_pat},
    part,
    react::{NodeStarted, Reaction, ReactionPoint},
    request::{HandleRequest, NodeRequest, UndeliveredReason},
    structure::{KeyAddress, NodeKind, SlotVec},
};

mod domain {
    use super::*;

    #[derive(Clone, Copy)]
    pub struct Authority(());

    impl Authority {
        pub(super) fn grant() -> Self {
            Self(())
        }
    }

    #[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
    pub struct Prio(pub u8);

    impl ExternalAuthority for Prio {
        type Authority = Authority;
    }

    #[derive(Numbered)]
    pub struct Root;

    impl NodeKind for Root {
        type Children = List![SlotVec<u32, Leaf>];
        type Request = AddLeaf;
        type Handler = HandleRoot;
    }

    impl ExternalAuthority for Root {
        type Authority = Authority;
    }

    #[derive(Numbered)]
    pub struct Leaf;

    impl NodeKind for Leaf {
        type Children = List![];
        type Start = u32;
    }

    pub struct AddLeaf {
        pub key: u32,
        pub value: u32,
    }

    pub struct HandleRoot;

    #[export_needs]
    impl HandleRequest<Root, Prio> for HandleRoot {
        type Needs = List![];

        fn handle<P: HandlerFor<Root, Self, Prio>>(mut edit: Edit<'_, Root, P>, add: AddLeaf) {
            edit.add::<Leaf, _>(add.key, add.value).unwrap();
        }

        fn undelivered<R: NodeKind>(_: NodeRequest<R, Root>, _: UndeliveredReason) {}
    }

    #[derive(Numbered)]
    pub struct Changed;

    impl ReactionPoint for Changed {
        type Payload<'a> = u32;
    }

    impl ExternalAuthority for Changed {
        type Authority = Authority;
    }

    #[derive(Numbered)]
    pub struct UnownedRead(pub u32);

    #[derive(Numbered)]
    pub struct OwnedValue(pub u32);

    impl ExternalAuthority for OwnedValue {
        type Authority = Authority;
    }

    #[derive(Numbered)]
    pub struct ReactionLog(pub Vec<u32>);

    #[derive(Numbered)]
    pub struct WakeCounter {
        pub count: u32,
        pub waker: Option<nitori_driver::need::ComponentWaker>,
    }

    #[derive(Numbered)]
    pub struct LeafValue(pub u32);

    impl ExternalAuthority for LeafValue {
        type Authority = Authority;
    }

    #[derive(Numbered)]
    pub struct Extra0(pub u32);
    impl ExternalAuthority for Extra0 {
        type Authority = Authority;
    }
    #[derive(Numbered)]
    pub struct Extra1(pub u32);
    #[derive(Numbered)]
    pub struct Extra2(pub u32);
    #[derive(Numbered)]
    pub struct Extra3(pub u32);
    #[derive(Numbered)]
    pub struct Extra4(pub u32);
    #[derive(Numbered)]
    pub struct Extra5(pub u32);
    #[derive(Numbered)]
    pub struct Extra6(pub u32);
    #[derive(Numbered)]
    pub struct Extra7(pub u32);

    #[derive(Numbered)]
    pub struct DomainPart;

    part! {
        impl<L> Part<L> for DomainPart {
            type Args = ();
            components [
                Root: [
                    UnownedRead,
                    OwnedValue,
                    ReactionLog,
                    WakeCounter,
                    Extra0,
                    Extra1,
                    Extra2,
                    Extra3,
                    Extra4,
                    Extra5,
                    Extra6,
                    Extra7,
                ],
                Leaf: [LeafValue],
            ];
            reactions [Root: [NodeStarted<Root> => CaptureWaker, Changed => RecordChanged]];
        }
    }

    macro_rules! simple_component {
        ($ty:ident, $init:expr) => {
            #[export_needs]
            impl<L: PartList<L>> Build<DomainPart, L, Root> for $ty {
                fn build<P: Pos>(
                    _: &mut (),
                    _: &(),
                    _: &ArgsOf<L>,
                    _: View<'_, Self::BuildNeeds, P>,
                ) -> Self {
                    Self($init)
                }
            }

            #[export_needs]
            impl<L: PartList<L>> Component<DomainPart, L, Root> for $ty {}
        };
    }

    simple_component!(UnownedRead, 10);
    simple_component!(OwnedValue, 20);
    simple_component!(ReactionLog, Vec::new());
    simple_component!(Extra0, 1);
    simple_component!(Extra1, 2);
    simple_component!(Extra2, 3);
    simple_component!(Extra3, 4);
    simple_component!(Extra4, 5);
    simple_component!(Extra5, 6);
    simple_component!(Extra6, 7);
    simple_component!(Extra7, 8);

    #[export_needs]
    impl<L: PartList<L>> Build<DomainPart, L, Root> for WakeCounter {
        fn build<P: Pos>(
            _: &mut (),
            _: &(),
            _: &ArgsOf<L>,
            _: View<'_, Self::BuildNeeds, P>,
        ) -> Self {
            Self {
                count: 0,
                waker: None,
            }
        }
    }

    pub struct CaptureWaker;

    #[export_needs]
    impl Reaction<NodeStarted<Root>> for CaptureWaker {
        type Needs = List![Mut<WakeCounter>, WakerOf<WakeCounter>];

        fn run<P: Pos>(list_pat![counter, waker]: View<'_, Self::Needs, P>, _: ()) {
            counter.waker = Some(waker);
        }
    }

    #[export_needs]
    impl<L: PartList<L>> Component<DomainPart, L, Root> for WakeCounter {
        type Needs = Mut<Self>;

        fn wake<P: Pos>(view: View<'_, Self::Needs, P>) {
            view.count += 1;
        }
    }

    #[export_needs]
    impl<L: PartList<L>> Build<DomainPart, L, Leaf> for LeafValue {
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
    impl<L: PartList<L>> Component<DomainPart, L, Leaf> for LeafValue {}

    pub struct RecordChanged;

    #[export_needs]
    impl Reaction<Changed> for RecordChanged {
        type Needs = Mut<ReactionLog>;

        fn run<P: Pos>(log: View<'_, Self::Needs, P>, payload: u32) {
            log.0.push(payload);
        }
    }

    pub struct ValidCap;

    #[export_needs]
    impl Capability for ValidCap {
        type Needs = List![Mut<OwnedValue>, Ref<UnownedRead>];
        type Object<'t, P: Pos> = (&'t mut OwnedValue, &'t UnownedRead);

        fn assemble<'t, P: Pos>(
            list_pat![owned, read]: View<'t, Self::Needs, P>,
        ) -> Self::Object<'t, P> {
            (owned, read)
        }
    }

    impl AuthorizedCapability for ValidCap {
        fn proof() -> <Self::Needs as AuthorizedNeed>::Proof {
            list![Authority::grant(), ()]
        }
    }

    pub fn grant() -> Authority {
        Authority::grant()
    }
}

use domain::*;

struct Q;

composition! {
    impl for Q: Root, StillClock, Prio;
    parts [DomainPart];
    views {
        RootView for Root;
        LeafView for Leaf under Root key u32;
    }
    handlers [Root: HandleRoot];
    locators { [LeafValue] on [Leaf] => |_root, _from| KeyAddress::<Root, Root>::child::<Leaf, _>(7); }
}

struct PanickingCap;

#[export_needs]
impl Capability for PanickingCap {
    type Needs = Mut<OwnedValue>;
    type Object<'t, P: Pos> = &'t mut OwnedValue;

    fn assemble<'t, P: Pos>(view: View<'t, Self::Needs, P>) -> Self::Object<'t, P> {
        view
    }
}

impl AuthorizedCapability for PanickingCap {
    fn proof() -> <Self::Needs as AuthorizedNeed>::Proof {
        panic!("forged capability proof")
    }
}

struct OuterPanickingCap;

#[export_needs]
impl Capability for OuterPanickingCap {
    type Needs = List![Ref<UnownedRead>, Cap<PanickingCap>];
    type Object<'t, P: Pos> = ();

    fn assemble<'t, P: Pos>(_: View<'t, Self::Needs, P>) -> Self::Object<'t, P> {}
}

impl AuthorizedCapability for OuterPanickingCap {
    fn proof() -> <Self::Needs as AuthorizedNeed>::Proof {
        list![(), ()]
    }
}

#[test]
fn lend_public_borrows_all_public_need_forms_and_multi_segment_lists() {
    let mut driver = Driver::<Q>::new(StillClock, (), list![()], Prio(0));
    let root = KeyAddress::here();

    // Add leaf key 7 via authorized request so Under / At / EachChild all observe it.
    assert_eq!(
        driver.lend_authorized::<Root, Requests<NodeRequest<Root, Root>>, _>(
            &root,
            grant(),
            |requests| {
                requests.push(NodeRequest::new(
                    KeyAddress::here(),
                    AddLeaf { key: 7, value: 42 },
                ));
            },
        ),
        Ok(Some(()))
    );

    // Ref (without ExternalAuthority), Clock, Cap<ValidCap>
    let read = driver.lend_public::<Root, Ref<UnownedRead>, _>(&root, |v| v.0);
    assert_eq!(read, Ok(Some(10)));

    let now = driver.lend_public::<Root, Clock<StillClock>, _>(&root, |clock| clock.now());
    assert_eq!(now, Ok(Some(Duration::ZERO)));

    let bumped = driver.lend_public::<Root, Cap<ValidCap>, _>(&root, |(owned, read)| {
        owned.0 += read.0;
        owned.0
    });
    assert_eq!(bumped, Ok(Some(30)));

    // Under, At, EachChild
    let under = driver.lend_public::<Root, Under<UnownedRead, Ref<LeafValue>>, _>(&root, |view| {
        view.get(&7).map(|leaf| leaf.0)
    });
    assert_eq!(under, Ok(Some(Some(42))));

    let at_leaf =
        driver.lend_public::<Root, At<LeafValue, Ref<LeafValue>>, _>(&root, |leaf| leaf.0);
    assert_eq!(at_leaf, Ok(Some(42)));

    let each_child = driver
        .lend_public::<Root, EachChild<UnownedRead, LeafValue, Ref<LeafValue>>, _>(
            &root,
            |mut scope| {
                let mut vals = Vec::new();
                scope.for_each_mut(|&k, v| vals.push((k, v.0)));
                vals
            },
        );
    assert_eq!(each_child, Ok(Some(vec![(7, 42)])));

    // SequentialNeeds of public needs
    let seq = driver.lend_public::<Root, SequentialNeeds<List![Ref<UnownedRead>, Clock<StillClock>, Cap<ValidCap>]>, _>(
        &root,
        |seq| {
            let (r, seq) = seq.next(|u| u.0);
            let (t, seq) = seq.next(|c| c.now());
            let (sum, _) = seq.next(|(owned, u)| {
                owned.0 += 1;
                owned.0 + u.0
            });
            (r, t, sum)
        },
    );
    assert_eq!(seq, Ok(Some((10, Duration::ZERO, 41))));

    // 8-item multi-segment List!
    let sum8 = driver.lend_public::<Root, List![
        Ref<Extra0>,
        Ref<Extra1>,
        Ref<Extra2>,
        Ref<Extra3>,
        Ref<Extra4>,
        Ref<Extra5>,
        Ref<Extra6>,
        Ref<Extra7>,
    ], _>(&root, |list_pat![e0, e1, e2, e3, e4, e5, e6, e7]| {
        e0.0 + e1.0 + e2.0 + e3.0 + e4.0 + e5.0 + e6.0 + e7.0
    });
    assert_eq!(sum8, Ok(Some(36)));
}

#[test]
fn lend_authorized_borrows_mut_requests_wakes_fire_and_mixed_composites() {
    let mut driver = Driver::<Q>::new(StillClock, (), list![()], Prio(0));
    let root = KeyAddress::here();
    let proof = grant();

    // Mut + Requests + Wakes + Ref + Cap in one mixed list
    assert_eq!(
        driver.lend_authorized::<Root, List![
            Mut<Extra0>,
            Requests<NodeRequest<Root, Root>>,
            Wakes<Prio>,
            Ref<WakeCounter>,
            Cap<ValidCap>,
        ], _>(
            &root,
            list![proof, proof, proof, (), ()],
            |list_pat![extra0, requests, wakes, counter, (owned, read)]| {
                extra0.0 += 5;
                owned.0 += read.0;
                requests.push(NodeRequest::new(
                    KeyAddress::here(),
                    AddLeaf { key: 7, value: 99 },
                ));
                wakes.wake(counter.waker.as_ref().expect("root started"), Prio(1));
            },
        ),
        Ok(Some(()))
    );

    // Poll once so the woken WakeCounter::wake runs
    let waker = Waker::noop();
    let mut cx = Context::from_waker(waker);
    assert_eq!(Pin::new(&mut driver).poll(&mut cx), Poll::Pending);

    assert_eq!(
        driver.lend_public::<Root, List![Ref<Extra0>, Ref<OwnedValue>, Ref<WakeCounter>], _>(
            &root,
            |list_pat![e0, owned, counter]| (e0.0, owned.0, counter.count),
        ),
        Ok(Some((6, 30, 1)))
    );

    // Fire + Mut + Ref in SequentialNeeds
    let fired = driver.lend_authorized::<
        Root,
        SequentialNeeds<List![Mut<OwnedValue>, Fire<Changed>, Ref<ReactionLog>]>,
        _,
    >(
        &root,
        list![proof, proof, ()],
        |seq| {
            let (val, seq) = seq.next(|owned| {
                owned.0 += 5;
                owned.0
            });
            let (_, seq) = seq.next(|mut firing| {
                firing.fire(val);
            });
            let (log, _) = seq.next(|log| log.0.clone());
            log
        },
    );
    assert_eq!(fired, Ok(Some(vec![35])));

    // Under / At / EachChild with Mut
    assert_eq!(
        driver.lend_authorized::<Root, Under<UnownedRead, Mut<LeafValue>>, _>(
            &root,
            proof,
            |mut view| {
                if let Some(leaf) = view.get_mut(&7) {
                    leaf.0 += 1;
                }
            },
        ),
        Ok(Some(()))
    );
    assert_eq!(
        driver.lend_authorized::<Root, At<LeafValue, Mut<LeafValue>>, _>(&root, proof, |leaf| {
            leaf.0 += 10;
            leaf.0
        }),
        Ok(Some(110))
    );
    assert_eq!(
        driver.lend_authorized::<Root, EachChild<UnownedRead, LeafValue, Mut<LeafValue>>, _>(
            &root,
            proof,
            |mut scope| {
                scope.for_each_mut(|_, leaf| leaf.0 += 2);
            },
        ),
        Ok(Some(()))
    );
    assert_eq!(
        driver.lend_public::<Root, At<LeafValue, Ref<LeafValue>>, _>(&root, |leaf| leaf.0),
        Ok(Some(112))
    );
}

#[test]
fn panicking_capability_proof_fails_before_entering_driver_without_poisoning() {
    let mut driver = Driver::<Q>::new(StillClock, (), list![()], Prio(0));
    let root = KeyAddress::here();

    // Direct Cap<PanickingCap> via lend_public
    let mut entered = false;
    let res = catch_unwind(AssertUnwindSafe(|| {
        let _ = driver.lend_public::<Root, Cap<PanickingCap>, _>(&root, |_| {
            entered = true;
        });
    }));
    assert!(res.is_err());
    assert!(!entered);
    assert_eq!(
        driver.lend_public::<Root, Ref<UnownedRead>, _>(&root, |v| v.0),
        Ok(Some(10))
    );

    // Nested Cap<OuterPanickingCap> via lend_public
    let mut entered = false;
    let res = catch_unwind(AssertUnwindSafe(|| {
        let _ = driver.lend_public::<Root, Cap<OuterPanickingCap>, _>(&root, |_| {
            entered = true;
        });
    }));
    assert!(res.is_err());
    assert!(!entered);
    assert_eq!(
        driver.lend_public::<Root, Ref<UnownedRead>, _>(&root, |v| v.0),
        Ok(Some(10))
    );

    // List containing Cap<PanickingCap> via lend_authorized
    let mut entered = false;
    let res = catch_unwind(AssertUnwindSafe(|| {
        let _ = driver.lend_authorized::<Root, List![Mut<Extra0>, Cap<PanickingCap>], _>(
            &root,
            list![grant(), ()],
            |_| {
                entered = true;
            },
        );
    }));
    assert!(res.is_err());
    assert!(!entered);
    assert_eq!(
        driver.lend_public::<Root, Ref<Extra0>, _>(&root, |v| v.0),
        Ok(Some(1))
    );

    // SequentialNeeds containing Cap<PanickingCap> via lend_public
    let mut entered = false;
    let res = catch_unwind(AssertUnwindSafe(|| {
        let _ = driver
            .lend_public::<Root, SequentialNeeds<List![Ref<UnownedRead>, Cap<PanickingCap>]>, _>(
                &root,
                |_| {
                    entered = true;
                },
            );
    }));
    assert!(res.is_err());
    assert!(!entered);
    assert_eq!(
        driver.lend_public::<Root, Ref<UnownedRead>, _>(&root, |v| v.0),
        Ok(Some(10))
    );
}
