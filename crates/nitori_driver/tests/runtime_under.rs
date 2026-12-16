//! A link borrows the live connection phases beside the keyed path tree.
#![feature(impl_trait_in_assoc_type)]

use nitori_driver::{
    __private::calls::StillClock,
    capability::{Capability, Contribute, Contribution, PartNeeds},
    component::{ArgsOf, Build, Component, Part, PartList},
    composition,
    driver::{Driver, Edit, HandlerFor, ViewField},
    export_needs,
    id::Numbered,
    need::{Cap, Members, Mut, OwnKey, Pos, Ref, Under, View},
    nitori_hetero::{List, list, list_pat},
    part,
    request::{HandleRequest, NodeRequest, UndeliveredReason},
    structure::{AtMostOne, KeyAddress, NodeKind, SlotVec},
};

#[derive(Numbered)]
struct Connection;
impl NodeKind for Connection {
    type Children = List![AtMostOne<BeforeDrain>, SlotVec<u32, Path>];
    type Request = Phase;
    type Handler = Populate;
}

#[derive(Numbered)]
struct BeforeDrain;
impl NodeKind for BeforeDrain {
    type Children = List![AtMostOne<Open>];
}

#[derive(Numbered)]
struct Open;
impl NodeKind for Open {
    type Children = List![AtMostOne<Handshake>, AtMostOne<Established>];
}

#[derive(Numbered)]
struct Handshake;
impl NodeKind for Handshake {
    type Children = List![];
}

#[derive(Numbered)]
struct Established;
impl NodeKind for Established {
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
    type Children = List![AtMostOne<Recovery>];
}

#[derive(Numbered)]
struct Recovery;
impl NodeKind for Recovery {
    type Children = List![];
}

macro_rules! field {
    ($field:ident on $kind:ident, $value:expr) => {
        field!(Fields, $field on $kind, $value);
    };
    ($part:ident, $field:ident on $kind:ident, $value:expr) => {
        #[derive(Numbered)]
        struct $field(u32);

        #[export_needs]
        impl<L: PartList<L>> Build<$part, L, $kind> for $field {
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
        impl<L: PartList<L>> Component<$part, L, $kind> for $field {}
    };
}

field!(Anchor on Connection, 1);
field!(Report on Connection, 0);
field!(Strategy on BeforeDrain, 10);
field!(Publisher on BeforeDrain, 20);
field!(Policy on BeforeDrain, 21);
field!(CryptoSender on Open, 30);
field!(Backend on Open, 40);
field!(Factory on Open, 50);
field!(Cancellation on Open, 60);
field!(Notice on Handshake, 70);
field!(Streams on Established, 80);
field!(Extension, Datagrams on Established, 90);
field!(Limits on Established, 91);
field!(LocalIds on Path, 0);
field!(Journal on Path, 0);
field!(Planner on Link, 0);
field!(Congestion on Recovery, 0);

#[derive(Numbered)]
struct Fields;
part! {
    impl<L> Part<L> for Fields {
        type Args = ();
        components [
            Connection: [Anchor, Report],
            BeforeDrain: [Strategy, Publisher, Policy],
            Open: [CryptoSender, Backend, Factory, Cancellation],
            Handshake: [Notice],
            Established: [Streams, Limits],
            Path: [LocalIds, Journal],
            Link: [Planner],
            Recovery: [Congestion],
        ];
    }
}

#[derive(Clone, Copy, Debug)]
enum Phase {
    Draining,
    Closing,
    Open { handshake: bool, established: bool },
}

struct Populate;
#[export_needs]
impl HandleRequest<Connection, ()> for Populate {
    type Needs = List![];

    fn handle<P: HandlerFor<Connection, Self, ()>>(
        mut edit: Edit<'_, Connection, P>,
        phase: Phase,
    ) {
        for (path, link) in [(1, 7), (2, 8)] {
            edit.add::<Path, _>(path, ()).unwrap();
            let mut path = edit.child::<Path, _>(&path).unwrap();
            path.add::<Link, _>(link, ()).unwrap();
            path.child::<Link, _>(&link)
                .unwrap()
                .add::<Recovery, _>((), ())
                .unwrap();
        }
        if matches!(phase, Phase::Draining) {
            return;
        }
        edit.add::<BeforeDrain, _>((), ()).unwrap();
        let Phase::Open {
            handshake,
            established,
        } = phase
        else {
            return;
        };
        let mut before = edit.child::<BeforeDrain, _>(&()).unwrap();
        before.add::<Open, _>((), ()).unwrap();
        let mut open = before.child::<Open, _>(&()).unwrap();
        if handshake {
            open.add::<Handshake, _>((), ()).unwrap();
        }
        if established {
            open.add::<Established, _>((), ()).unwrap();
        }
    }

    fn undelivered<R: NodeKind>(_: NodeRequest<R, Connection>, reason: UndeliveredReason) {
        panic!("populate request was lost: {reason:?}");
    }
}

struct HandshakePhase;

#[export_needs]
impl Capability for HandshakePhase {
    type Needs = List![Under<Anchor, Ref<Cancellation>>, Under<Anchor, Ref<Notice>>];
    type Object<'a, P: Pos> = View<'a, Self::Needs, P>;

    fn assemble<'a, P: Pos>(view: View<'a, Self::Needs, P>) -> Self::Object<'a, P> {
        view
    }
}

#[derive(Numbered)]
struct Extra;
#[derive(Numbered)]
struct Extension;
struct SendDatagrams;

#[export_needs]
impl Contribute<Extra> for SendDatagrams {
    type Needs = Under<Anchor, Mut<Datagrams>>;
}

part! {
    impl<L> Part<L> for Extension {
        type Args = ();
        type Contributions = List![Contribution<Extra, SendDatagrams>];
        components [Established: [Datagrams]];
    }
}

type Unit = ();

struct Q;
composition! {
    impl for Q: Connection, StillClock, ();
    parts [Fields, Extension];
    views {
        ConnectionView for Connection;
        BeforeDrainView for BeforeDrain under Connection key ();
        OpenView for Open under BeforeDrain key Unit;
        HandshakeView for Handshake under Open;
        EstablishedView for Established under Open;
        PathView for Path under Connection key u32;
        LinkView for Link under Path key u32;
        RecoveryView for Recovery under Link;
    }
    handlers [Connection: Populate];
    scoped {
        // The two deeper views share Open without borrowing any of its fields.
        inspect [Inspect] on [Path] needs [List![
            Under<Anchor, Ref<Notice>>,
            Under<Anchor, Mut<Publisher>>,
            Under<Anchor, Ref<Streams>>,
        ]];
        // Interleave phases and keep independent requests for the same node.
        send [SendPacket] on [Link] needs [List![
            Under<Anchor, Mut<Streams>>,
            Under<Anchor, List![Mut<CryptoSender>, Ref<Backend>]>,
            Mut<Report>,
            Under<Anchor, List![Mut<Strategy>, Mut<Publisher>]>,
            Cap<HandshakePhase>,
            Mut<Journal>,
            Under<Anchor, Mut<Factory>>,
            Under<Anchor, List![
                OwnKey<u32>, Mut<LocalIds>,
                Under<LocalIds, List![
                    OwnKey<u32>, Mut<Planner>, Under<Planner, Mut<Congestion>>,
                ]>,
            ]>,
            PartNeeds<Extra, Q, Extension>,
            Under<Anchor, Ref<Limits>>,
            Under<Anchor, Ref<Policy>>,
        ]];
    }
}

fn link_at(path: u32, link: u32) -> KeyAddress<Connection, Link> {
    KeyAddress::below::<Path, _, Link>(path, KeyAddress::child::<Link, _>(link))
}

fn exercise(phase: Phase) {
    let mut driver = Driver::<Q>::new(StillClock, (), list![(), ()], ());
    assert_eq!(
        driver.operate(&KeyAddress::here(), |view| {
            assert_eq!(ViewField::<Anchor>::field(&view).0, 1);
            view.requests
                .push(NodeRequest::new(KeyAddress::here(), phase));
        }),
        Ok(Some(()))
    );

    let before = usize::from(!matches!(phase, Phase::Draining));
    let open = usize::from(matches!(phase, Phase::Open { .. }));
    let handshake = usize::from(matches!(
        phase,
        Phase::Open {
            handshake: true,
            ..
        }
    ));
    let established = usize::from(matches!(
        phase,
        Phase::Open {
            established: true,
            ..
        }
    ));

    // Reborrow to observe every write, including the columns contributed separately.
    for round in 0..2 {
        let result = driver.operate_named().send(&link_at(1, 7), |view| {
            let list_pat![
                streams,
                crypto,
                report,
                strategy,
                list_pat![cancellation, notices],
                journal,
                factories,
                mut paths,
                datagrams,
                limits,
                policy
            ] = view;
            assert_eq!(policy.map(|value| value.0), (before == 1).then_some(21));
            assert_eq!(
                limits.map(|value| value.0),
                (established == 1).then_some(91)
            );
            assert_eq!(strategy.len(), before);
            assert_eq!(crypto.len(), open);
            assert_eq!(factories.len(), open);
            assert_eq!(cancellation.len(), open);
            assert_eq!(notices.len(), handshake);
            assert_eq!(streams.len(), established);
            assert_eq!(datagrams.len(), established);

            if let Some(list_pat![core, publisher]) = strategy {
                assert_eq!((core.0, publisher.0), (10 + round, 20 + 2 * round));
                core.0 += 1;
                publisher.0 += 2;
            }
            if let Some(list_pat![sender, backend]) = crypto {
                assert_eq!((sender.0, backend.0), (30 + 40 * round, 40));
                sender.0 += backend.0;
            }
            if let Some(factory) = factories {
                assert_eq!(factory.0, 50 + 3 * round);
                factory.0 += 3;
            }
            if let Some(value) = cancellation {
                assert_eq!(value.0, 60);
            }
            if let Some(notice) = notices {
                assert_eq!(notice.0, 70);
            }
            if let Some(value) = streams {
                assert_eq!(value.0, 80 + 4 * round);
                value.0 += 4;
            }
            if let Some(value) = datagrams {
                assert_eq!(value.0, 90 + 5 * round);
                value.0 += 5;
            }

            report.0 += 1;
            journal.0 += 1;
            assert_eq!(paths.len(), 2);
            for ((key, list_pat![path, ids, links]), expected) in paths.iter_mut().zip([1, 2]) {
                assert_eq!((*key, *path), (expected, expected));
                ids.0 += *path;
                assert_eq!(links.len(), 1);
                for (_, list_pat![link, planner, recoveries]) in links.iter_mut() {
                    planner.0 += *link;
                    assert_eq!(recoveries.len(), 1);
                    if let Some(congestion) = recoveries {
                        congestion.0 += 10 * *path + *link;
                    }
                }
            }
        });
        assert_eq!(result, Ok(Some(())), "{phase:?}");
    }

    let observed = driver.operate_named().inspect(
        &KeyAddress::child::<Path, _>(2),
        |list_pat![notice, publisher, streams]| {
            (
                notice.map(|n| n.0),
                publisher.map(|p| p.0),
                streams.map(|s| s.0),
            )
        },
    );
    assert_eq!(
        observed,
        Ok(Some((
            (handshake == 1).then_some(70),
            (before == 1).then_some(24),
            (established == 1).then_some(88)
        )))
    );

    for (path, link, journal) in [(1, 7, 2), (2, 8, 0)] {
        let recovery = KeyAddress::<Connection, Connection>::below::<Path, _, Recovery>(
            path,
            KeyAddress::below::<Link, _, Recovery>(link, KeyAddress::child::<Recovery, _>(())),
        );
        assert_eq!(
            driver.operate(&recovery, |view| {
                assert_eq!(ViewField::<Report>::field(&view).0, 2);
                assert_eq!(ViewField::<Journal>::field(&view).0, journal);
                assert_eq!(ViewField::<LocalIds>::field(&view).0, 2 * path);
                assert_eq!(ViewField::<Planner>::field(&view).0, 2 * link);
                assert_eq!(
                    ViewField::<Congestion>::field(&view).0,
                    2 * (10 * path + link)
                );
            }),
            Ok(Some(()))
        );
    }
}

#[test]
fn the_handshake_and_established_children_are_independently_optional() {
    for handshake in [false, true] {
        for established in [false, true] {
            exercise(Phase::Open {
                handshake,
                established,
            });
        }
    }
}

#[test]
fn closing_keeps_only_the_strategy_and_publisher() {
    exercise(Phase::Closing);
}

#[test]
fn draining_keeps_the_root_and_keyed_paths() {
    exercise(Phase::Draining);
}
