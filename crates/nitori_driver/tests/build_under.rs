//! Constructors on a keyed path borrow an optional branch of the connection.
#![feature(impl_trait_in_assoc_type)]

use nitori_driver::{
    __private::calls::StillClock,
    component::{ArgsOf, Build, Component, Part, PartList},
    composition,
    driver::{Driver, Edit, HandlerFor, ViewField},
    export_needs,
    id::Numbered,
    need::{Members, Mut, OwnKey, Pos, Ref, Under, View},
    nitori_hetero::{List, list, list_pat},
    part,
    request::{HandleRequest, NodeRequest, UndeliveredReason},
    structure::{AtMostOne, KeyAddress, NodeKind, SlotVec},
};

#[derive(Numbered)]
struct Root;
impl NodeKind for Root {
    type Children = List![AtMostOne<Connection>];
    type Request = ();
    type Handler = Populate;
}

#[derive(Numbered)]
struct Connection;
impl NodeKind for Connection {
    type Children = List![AtMostOne<BeforeDrain>, SlotVec<u32, Path>];
}

#[derive(Numbered)]
struct BeforeDrain;
impl NodeKind for BeforeDrain {
    type Children = List![AtMostOne<Open>];
}

#[derive(Numbered)]
struct Open;
impl NodeKind for Open {
    type Children = List![AtMostOne<Handshake>];
}

#[derive(Numbered)]
struct Handshake;
impl NodeKind for Handshake {
    type Children = List![];
}

#[derive(Numbered)]
struct Path;
impl NodeKind for Path {
    type Children = List![SlotVec<u32, Link>];
}

#[derive(Numbered)]
struct Link;
impl NodeKind for Link {
    type Children = List![];
    type Start = u32;
}

#[derive(Numbered)]
struct Fields;
part! {
    impl<L> Part<L> for Fields {
        type Args = ();
        constructors [
            Root: [One<RootAnchor>],
            Connection: [One<Anchor>],
            BeforeDrain: [One<Strategy>],
            Open: [One<Factory>, One<Parameters>],
            Handshake: [One<Initial>, One<Peer>],
            Path: [One<PathKey>],
            Link: [
                One<Before>, Group<BuildRecovery> => [Recovery, Delay],
                One<SendSide>, One<After>, One<registration::Registration>,
            ],
        ];
    }
}

macro_rules! field {
    ($field:ident on $kind:ident, $value:expr) => {
        #[derive(Numbered)]
        struct $field(u32);

        #[export_needs]
        impl<L: PartList<L>> Build<Fields, L, $kind> for $field {
            fn build<P: Pos>(
                _: &mut (),
                _: &(),
                _: &ArgsOf<L>,
                _: View<'_, Self::BuildNeeds, P>,
            ) -> Self {
                Self($value)
            }
        }

        #[export_needs]
        impl<L: PartList<L>> Component<Fields, L, $kind> for $field {}
    };
}

field!(RootAnchor on Root, 1);
field!(Anchor on Connection, 1);
field!(Strategy on BeforeDrain, 7);
field!(Factory on Open, 10);
field!(Parameters on Open, 20);
field!(Initial on Handshake, 30);
field!(Peer on Handshake, 40);

#[derive(Numbered)]
struct PathKey(u32);

#[export_needs]
impl<L: PartList<L>> Build<Fields, L, Path> for PathKey {
    type BuildNeeds = OwnKey<u32>;

    fn build<P: Pos>(
        _: &mut (),
        _: &(),
        _: &ArgsOf<L>,
        key: View<'_, Self::BuildNeeds, P>,
    ) -> Self {
        Self(key)
    }
}

#[export_needs]
impl<L: PartList<L>> Component<Fields, L, Path> for PathKey {}

// Flat constructors on both sides of a tree loan must not retain the
// earlier parent view when the tree is reborrowed.
macro_rules! count_build {
    ($field:ident) => {
        #[derive(Numbered)]
        struct $field(u32);
        #[export_needs]
        impl<L: PartList<L>> Build<Fields, L, Link> for $field {
            type BuildNeeds = Mut<Anchor>;
            fn build<P: Pos>(
                _: &mut u32,
                _: &(),
                _: &ArgsOf<L>,
                anchor: View<'_, Self::BuildNeeds, P>,
            ) -> Self {
                anchor.0 += 1;
                Self(anchor.0)
            }
        }
        #[export_needs]
        impl<L: PartList<L>> Component<Fields, L, Link> for $field {}
    };
}

count_build!(Before);
count_build!(After);

mod registration {
    use super::*;
    use nitori_driver::need::{Clock, FromPart, WakerOf, Wakes};

    type LocalClock = StillClock;
    type Priority = ();

    #[derive(Numbered)]
    pub(super) struct Registration(pub(super) Option<u32>);

    #[export_needs]
    impl<L: PartList<L>> Build<Fields, L, Link> for Registration {
        type BuildNeeds = List![
            Under<Anchor, FromPart<Fields, Ref<Factory>>>,
            Ref<PathKey>,
            OwnKey<u32>,
            Clock<LocalClock>,
            Wakes<Priority>,
            WakerOf<Anchor>,
        ];

        fn build<P: Pos>(
            _: &mut u32,
            _: &(),
            _: &ArgsOf<L>,
            list_pat![factories, path, link, _, _, _]: View<'_, Self::BuildNeeds, P>,
        ) -> Self {
            Self(factories.iter().next().map(|(_, f)| f.0 + path.0 + link))
        }
    }

    #[export_needs]
    impl<L: PartList<L>> Component<Fields, L, Link> for Registration {}
}

#[derive(Numbered)]
struct Recovery(Option<u32>);
#[derive(Numbered)]
struct Delay(u32);

#[export_needs]
impl<L: PartList<L>> Component<Fields, L, Link> for Recovery {}
#[export_needs]
impl<L: PartList<L>> Component<Fields, L, Link> for Delay {}

struct BuildRecovery;
#[export_needs]
impl<L: PartList<L>> Build<Fields, L, Link> for BuildRecovery {
    type BuildNeeds = Under<Anchor, Mut<Factory>>;
    type Output = List![Recovery, Delay];

    fn build<P: Pos>(
        delay: &mut u32,
        _: &(),
        _: &ArgsOf<L>,
        mut factories: View<'_, Self::BuildNeeds, P>,
    ) -> Self::Output {
        let serial = factories.iter_mut().next().map(|(_, factory)| {
            factory.0 += 1;
            factory.0
        });
        list![Recovery(serial), Delay(*delay)]
    }
}

#[derive(Numbered)]
struct SendSide {
    path: u32,
    link: u32,
    serial: Option<u32>,
    parameters: Option<u32>,
    initial: Option<u32>,
    peer: Option<u32>,
}

#[export_needs]
impl<L: PartList<L>> Build<Fields, L, Link> for SendSide {
    type BuildNeeds = List![
        OwnKey<u32>,
        Ref<PathKey>,
        Under<Anchor, Ref<Strategy>>,
        // The anchor is above the point where the paths diverge.
        Under<RootAnchor, Mut<Factory>>,
        Under<Anchor, Ref<Parameters>>,
        Under<Anchor, Ref<Initial>>,
        Under<Anchor, Mut<Peer>>,
        Under<Anchor, List![Ref<Parameters>, Ref<Parameters>]>,
    ];

    fn build<P: Pos>(
        _: &mut u32,
        _: &(),
        _: &ArgsOf<L>,
        view: View<'_, Self::BuildNeeds, P>,
    ) -> Self {
        let list_pat![
            link,
            path,
            strategies,
            mut factories,
            parameters,
            initial,
            mut peers,
            shared
        ] = view;
        assert_eq!(strategies.iter().next().map(|(_, s)| s.0), Some(7));
        let parameters = parameters.iter().next().map(|(_, value)| *value);
        let pair = shared.iter().next().map(|(_, list_pat![a, b])| {
            assert!(core::ptr::eq(*a, *b));
            *a
        });
        assert_eq!(
            parameters.map(core::ptr::from_ref),
            pair.map(core::ptr::from_ref)
        );
        Self {
            path: path.0,
            link,
            serial: factories.iter_mut().next().map(|(_, factory)| {
                factory.0 += 1;
                factory.0
            }),
            parameters: parameters.map(|value| value.0),
            initial: initial.iter().next().map(|(_, value)| value.0),
            peer: peers.iter_mut().next().map(|(_, peer)| {
                peer.0 += link;
                peer.0
            }),
        }
    }
}

#[export_needs]
impl<L: PartList<L>> Component<Fields, L, Link> for SendSide {}

const PATH: u32 = 9;
struct Populate;
#[export_needs]
impl HandleRequest<Root, ()> for Populate {
    type Needs = List![];

    fn handle<P: HandlerFor<Root, Self, ()>>(mut edit: Edit<'_, Root, P>, (): ()) {
        edit.add::<Connection, _>((), ()).unwrap();
        let mut edit = edit.child::<Connection, _>(&()).unwrap();
        edit.add::<Path, _>(PATH, ()).unwrap();
        edit.add::<BeforeDrain, _>((), ()).unwrap();
        macro_rules! add_link {
            ($key:expr) => {
                edit.child::<Path, _>(&PATH)
                    .unwrap()
                    .add::<Link, _>($key, 100 + $key)
                    .unwrap()
            };
        }
        add_link!(1);
        edit.child::<BeforeDrain, _>(&())
            .unwrap()
            .add::<Open, _>((), ())
            .unwrap();
        let mut before = edit.child::<BeforeDrain, _>(&()).unwrap();
        before
            .child::<Open, _>(&())
            .unwrap()
            .add::<Handshake, _>((), ())
            .unwrap();
        add_link!(2);
        add_link!(3);
        edit.child::<BeforeDrain, _>(&())
            .unwrap()
            .child::<Open, _>(&())
            .unwrap()
            .end::<Handshake, _>(&(), ());
        add_link!(4);
    }

    fn undelivered<R: NodeKind>(_: NodeRequest<R, Root>, reason: UndeliveredReason) {
        panic!("populate request was lost: {reason:?}");
    }
}

struct Q;
composition! {
    impl for Q: Root, StillClock, ();
    parts [Fields];
    views {
        RootView for Root;
        ConnectionView for Connection under Root;
        BeforeDrainView for BeforeDrain under Connection;
        OpenView for Open under BeforeDrain;
        HandshakeView for Handshake under Open;
        PathView for Path under Connection key u32;
        LinkView for Link under Path key u32;
    }
    handlers [Root: Populate];
}

#[test]
fn constructors_reborrow_the_factory_and_see_only_the_live_phases() {
    let mut driver = Driver::<Q>::new(StillClock, (), list![()], ());
    assert_eq!(
        driver.operate(&KeyAddress::here(), |view| {
            assert_eq!(ViewField::<RootAnchor>::field(&view).0, 1);
            view.requests.push(NodeRequest::new(KeyAddress::here(), ()));
        }),
        Ok(Some(()))
    );

    for (key, recovery, serial, parameters, initial, peer) in [
        (1, None, None, None, None, None),
        (2, Some(11), Some(12), Some(20), Some(30), Some(42)),
        (3, Some(13), Some(14), Some(20), Some(30), Some(45)),
        (4, Some(15), Some(16), Some(20), None, None),
    ] {
        let link = KeyAddress::<Root, Root>::below::<Connection, _, Link>(
            (),
            KeyAddress::below::<Path, _, Link>(PATH, KeyAddress::child::<Link, _>(key)),
        );
        assert_eq!(
            driver.operate(&link, |view| {
                assert_eq!(ViewField::<Before>::field(&view).0, 2 * key);
                assert_eq!(ViewField::<After>::field(&view).0, 2 * key + 1);
                assert_eq!(
                    ViewField::<registration::Registration>::field(&view).0,
                    serial.map(|n| n + PATH + key)
                );
                assert_eq!(ViewField::<Delay>::field(&view).0, 100 + key);
                assert_eq!(ViewField::<Recovery>::field(&view).0, recovery);
                let send = ViewField::<SendSide>::field(&view);
                assert_eq!((send.path, send.link), (PATH, key));
                assert_eq!((send.serial, send.parameters), (serial, parameters));
                assert_eq!((send.initial, send.peer), (initial, peer));
            }),
            Ok(Some(()))
        );
    }
}
