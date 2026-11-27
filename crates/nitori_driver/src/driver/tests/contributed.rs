//! A contributed capability ([`Contributed`]): two parts
//! whose contributions take the same component exclusive, each lent alone
//! for one frame. The protocol part's frame writes the value, ends that
//! borrow, fires a point whose reaction reads it, and may hand a summary to
//! the other part through a second family lent apart; the extension part's
//! frame writes the value itself.
extern crate std;

use alloc::{vec, vec::Vec};
use core::marker::PhantomData;

use frunk_core::{
    HList,
    coproduct::{CNil, Coproduct},
    hlist,
    hlist::HNil,
    hlist_pat,
};

use crate::{
    __private::calls::{Root, StillClock},
    capability::{
        Contribute, Contributed, ContributionNeeds, DispatchRun, DispatchSum, EachRun,
        PartContribution,
    },
    component::{ArgsOf, Build, Component, Part, PartList},
    composition,
    driver::Driver,
    id::Numbered,
    need::{Cap, Mut, Plus, Pos, Ref, View},
    react::{Reaction, ReactionPoint, ReactsTo},
    structure::{KeyAddress, Share},
};

/// The value both parts' frames write.
#[derive(Default, Numbered)]
pub struct Value(u32);
/// What the reaction to [`Changed`] last read of the value.
#[derive(Default, Numbered)]
pub struct Observed(u32);
/// What the extension part was told was acknowledged, and the value it saw
/// then.
#[derive(Default, Numbered)]
pub struct Acked(u32, u32);

/// The protocol part changed the value.
#[derive(Numbered)]
pub struct Changed;
impl ReactionPoint for Changed {
    type Payload<'a> = ();
}
/// Reads the value just written.
pub struct Observe;
impl Reaction<Changed> for Observe {
    type Needs = HList![Ref<Value>, Mut<Observed>];
    fn run<P: Pos>(hlist_pat![value, observed]: View<'_, Self::Needs, P>, (): ()) {
        observed.0 = value.0;
    }
}

/// The protocol part: the value, what was observed, and the reaction.
#[derive(Numbered)]
pub struct Proto;
impl<L> Part<L> for Proto {
    type Args = ();
    type Shares = HList![Share<
        Root,
        HList![Value, Observed, Publisher, StreamQueue],
        HNil,
        HList![ReactsTo<Changed, Observe>],
    >];
}
/// The extension part: what it was told was acknowledged.
#[derive(Numbered)]
pub struct Ext;
impl<L> Part<L> for Ext {
    type Args = ();
    type Shares = HList![Share<Root, HList![Acked, DatagramQueue]>];
}
/// A part after the last frame and plan alternative.
#[derive(Numbered)]
pub struct Trailing;
impl<L> Part<L> for Trailing {
    type Args = ();
}
macro_rules! root_default {
    ($o:ty: $($c:ty),*) => {$(
        impl<L: PartList<L>> Build<$o, L, Root> for $c {
            fn build<P: Pos>(_: &mut (), _: &(), _: &ArgsOf<L>, _: View<'_, HNil, P>) -> Self {
                Self::default()
            }
        }
        impl<L: PartList<L>> Component<$o, L, Root> for $c {}
    )*};
}
root_default!(Proto: Value, Observed, Publisher, StreamQueue);
root_default!(Ext: Acked, DatagramQueue);

/// The family of frames, each dispatched to its part.
#[derive(Numbered)]
pub struct Frames;
/// The protocol part's frame: add to the value, and maybe acknowledge.
pub struct ProtoFrame {
    add: u32,
    acked: Option<u32>,
}
/// The extension part's frame: add to the value.
pub struct ExtFrame(u32);
type FrameSum = Coproduct<ProtoFrame, Coproduct<ExtFrame, CNil>>;

/// The family of acknowledgement summaries, handed back to the part whose
/// frame was acknowledged.
#[derive(Numbered)]
pub struct Summaries;
/// A summary for the extension part.
pub struct ExtSummary(u32);
/// The protocol part has no summaries.
type SummarySum = Coproduct<CNil, Coproduct<ExtSummary, CNil>>;

/// The family every part runs in turn: bump the value, note it.
#[derive(Numbered)]
pub struct Bumps;

/// What the protocol part takes for a frame, one step at a time: the
/// value, the point, and the summaries of every part.
type ProtoSteps<Q> = Plus<HList![Mut<Value>, Cap<Changed>, Contributed<Summaries, Q>]>;
/// The protocol part's frames, in the composition `Q`.
pub struct ProtoFrames<Q>(PhantomData<fn() -> Q>);
impl<Q: ContributionNeeds<Summaries>> Contribute<Frames> for ProtoFrames<Q> {
    type Needs = ProtoSteps<Q>;
}
impl<Q> DispatchRun<Frames, ProtoFrame, (), u32> for ProtoFrames<Q>
where
    Q: DispatchSum<Summaries, SummarySum, (), ()>,
{
    fn dispatch_run<P: Pos>(mut steps: View<'_, Self::Needs, P>, frame: ProtoFrame, (): ()) -> u32 {
        steps.take::<Mut<Value>, _>().0 += frame.add;
        steps.take::<Cap<Changed>, _>().fire(());
        if let Some(acked) = frame.acked {
            steps
                .take::<Contributed<Summaries, Q>, _>()
                .dispatch_sum(Coproduct::Inr(Coproduct::Inl(ExtSummary(acked))), ());
        }
        steps.take::<Mut<Value>, _>().0
    }
}
/// The extension part's frames: the value, exclusive, as the protocol
/// part's.
pub struct ExtFrames;
impl Contribute<Frames> for ExtFrames {
    type Needs = Mut<Value>;
}
impl DispatchRun<Frames, ExtFrame, (), u32> for ExtFrames {
    fn dispatch_run<P: Pos>(value: View<'_, Self::Needs, P>, frame: ExtFrame, (): ()) -> u32 {
        value.0 += frame.0;
        value.0
    }
}
/// The extension part's summaries: what was acknowledged, and the value,
/// exclusive too.
pub struct ExtSummaries;
impl Contribute<Summaries> for ExtSummaries {
    type Needs = HList![Mut<Acked>, Mut<Value>];
}
impl DispatchRun<Summaries, ExtSummary, (), ()> for ExtSummaries {
    fn dispatch_run<P: Pos>(
        hlist_pat![acked, value]: View<'_, Self::Needs, P>,
        summary: ExtSummary,
        (): (),
    ) {
        acked.0 += summary.0;
        acked.1 = value.0;
    }
}
/// Either part's bump: the value, exclusive.
pub struct Bump;
impl Contribute<Bumps> for Bump {
    type Needs = Mut<Value>;
}
impl EachRun<Bumps, Vec<u32>> for Bump {
    fn each_run<P: Pos>(value: View<'_, Self::Needs, P>, seen: &mut Vec<u32>) {
        value.0 += 1;
        seen.push(value.0);
    }
}

/// What both parts' frame writers change: how many times a source said
/// what it has to send changed, and the last source that did.
#[derive(Default, Numbered)]
pub struct Publisher {
    changes: u32,
    last: u8,
}
/// The protocol part's own queue of stream bytes.
#[derive(Default, Numbered)]
pub struct StreamQueue(Vec<u8>);
/// The extension part's own queue of datagrams.
#[derive(Default, Numbered)]
pub struct DatagramQueue(Vec<u8>);
/// The family of frame writers, each picked by a planned item.
#[derive(Numbered)]
pub struct Writers;
/// A planned stream frame: how many bytes to write.
pub struct StreamItem(usize);
/// A planned datagram.
pub struct DatagramItem;
type PlannedItem = Coproduct<StreamItem, Coproduct<DatagramItem, CNil>>;
/// The stream source's writer: its queue, and the publisher, exclusive.
pub struct WriteStream;
impl Contribute<Writers> for WriteStream {
    type Needs = HList![Mut<StreamQueue>, Mut<Publisher>];
}
impl DispatchRun<Writers, StreamItem, &mut Vec<u8>, usize> for WriteStream {
    fn dispatch_run<P: Pos>(
        hlist_pat![queue, publisher]: View<'_, Self::Needs, P>,
        item: StreamItem,
        packet: &mut Vec<u8>,
    ) -> usize {
        let n = item.0.min(queue.0.len());
        packet.extend(queue.0.drain(..n));
        if queue.0.is_empty() {
            publisher.changes += 1;
            publisher.last = 0;
        }
        n
    }
}
/// The datagram source's writer: its queue, and the same publisher,
/// exclusive too.
pub struct WriteDatagram;
impl Contribute<Writers> for WriteDatagram {
    type Needs = HList![Mut<DatagramQueue>, Mut<Publisher>];
}
impl DispatchRun<Writers, DatagramItem, &mut Vec<u8>, usize> for WriteDatagram {
    fn dispatch_run<P: Pos>(
        hlist_pat![queue, publisher]: View<'_, Self::Needs, P>,
        DatagramItem: DatagramItem,
        packet: &mut Vec<u8>,
    ) -> usize {
        let Some(datagram) = queue.0.pop() else {
            return 0;
        };
        packet.push(datagram);
        publisher.changes += 1;
        publisher.last = 1;
        1
    }
}

/// Fill a packet from the planned items, as code generic over the
/// composition: each item lends its part's writer alone.
fn fill<Q, P: Pos>(
    writers: &mut crate::capability::ContributedView<'_, Writers, Q, P>,
    items: impl IntoIterator<Item = PlannedItem>,
) -> Vec<u8>
where
    Q: for<'b> DispatchSum<Writers, PlannedItem, &'b mut Vec<u8>, usize>,
{
    let mut packet = Vec::new();
    for item in items {
        writers.dispatch_sum(item, &mut packet);
    }
    packet
}

/// Its writer has needs but no dispatch rule because there is no item for it.
pub struct TrailingWriter;
impl Contribute<Writers> for TrailingWriter {
    type Needs = Mut<Publisher>;
}

type Contributions = HList![
    PartContribution<Proto, Frames, ProtoFrames<TestComposition>>,
    PartContribution<Ext, Frames, ExtFrames>,
    PartContribution<Ext, Summaries, ExtSummaries>,
    PartContribution<Proto, Bumps, Bump>,
    PartContribution<Ext, Bumps, Bump>,
    PartContribution<Proto, Writers, WriteStream>,
    PartContribution<Ext, Writers, WriteDatagram>,
    PartContribution<Trailing, Writers, TrailingWriter>,
];
pub struct TestComposition;
composition!(impl for TestComposition: Root, HList![Proto, Ext, Trailing], StillClock, u8, Contributions);

#[test]
fn each_frame_lends_its_part_alone_and_the_protocol_part_borrows_in_steps() {
    type Receivers = Contributed<Frames, TestComposition>;
    type Needs = Plus<HList![Receivers, Ref<Observed>]>;
    let mut driver = Driver::<TestComposition>::new(StillClock, (), hlist![(), (), ()], 0);
    let wire: [FrameSum; 5] = [
        Coproduct::Inl(ProtoFrame {
            add: 40,
            acked: None,
        }),
        Coproduct::Inr(Coproduct::Inl(ExtFrame(2))),
        Coproduct::Inl(ProtoFrame {
            add: 1,
            acked: Some(7),
        }),
        Coproduct::Inr(Coproduct::Inl(ExtFrame(5))),
        Coproduct::Inl(ProtoFrame {
            add: 0,
            acked: Some(1),
        }),
    ];
    let seen = driver
        .operate::<Root, Needs, _, _, _>(&KeyAddress::here(), |mut view| {
            let mut seen = Vec::new();
            for frame in wire {
                let value = view.take::<Receivers, _>().dispatch_sum(frame, ());
                seen.push((value, view.take::<Ref<Observed>, _>().0));
            }
            seen
        })
        .unwrap();
    // The reaction sees the protocol part's write, after the extension
    // part's of the frame before; the extension part's frames fire nothing.
    assert_eq!(
        seen,
        Some(vec![(40, 40), (42, 40), (43, 43), (48, 43), (48, 48)])
    );
    let acked = driver
        .operate::<Root, HList![Ref<Acked>], _, _, _>(&KeyAddress::here(), |hlist_pat![a]| {
            (a.0, a.1)
        })
        .unwrap();
    // Each summary saw the value the protocol part had just written.
    assert_eq!(acked, Some((8, 48)));
}

#[test]
fn every_part_runs_in_turn_lent_alone() {
    let mut driver = Driver::<TestComposition>::new(StillClock, (), hlist![(), (), ()], 0);
    let seen = driver
        .operate::<Root, HList![Contributed<Bumps, TestComposition>], _, _, _>(
            &KeyAddress::here(),
            |hlist_pat![mut parts]| {
                let mut seen = Vec::new();
                parts.each_part(&mut seen);
                parts.each_part(&mut seen);
                seen
            },
        )
        .unwrap();
    assert_eq!(seen, Some(vec![1, 2, 3, 4]));
}

#[test]
fn one_part_is_lent_by_name() {
    let mut driver = Driver::<TestComposition>::new(StillClock, (), hlist![(), (), ()], 0);
    let seen = driver
        .operate::<Root, HList![Contributed<Summaries, TestComposition>], _, _, _>(
            &KeyAddress::here(),
            |hlist_pat![mut parts]| {
                let hlist_pat![acked, value] = parts.part::<Ext, _>();
                value.0 = 3;
                acked.1 = value.0;
                acked.1
            },
        )
        .unwrap();
    assert_eq!(seen, Some(3));
}

#[test]
fn each_planned_item_lends_its_writer_alone_both_changing_the_publisher() {
    let mut driver = Driver::<TestComposition>::new(StillClock, (), hlist![(), (), ()], 0);
    let root = KeyAddress::here();
    driver
        .operate::<Root, HList![Mut<StreamQueue>, Mut<DatagramQueue>], _, _, _>(
            &root,
            |hlist_pat![stream, datagrams]| {
                stream.0.extend([1, 2, 3]);
                datagrams.0.extend([9, 8]);
            },
        )
        .unwrap();
    let packet = driver
        .operate::<Root, HList![Contributed<Writers, TestComposition>], _, _, _>(
            &root,
            |hlist_pat![mut writers]| {
                fill(
                    &mut writers,
                    [
                        Coproduct::Inl(StreamItem(2)),
                        Coproduct::Inr(Coproduct::Inl(DatagramItem)),
                        Coproduct::Inl(StreamItem(2)),
                    ],
                )
            },
        )
        .unwrap();
    assert_eq!(packet, Some(vec![1, 2, 8, 3]));
    let publisher = driver
        .operate::<Root, HList![Ref<Publisher>], _, _, _>(&root, |hlist_pat![p]| {
            (p.changes, p.last)
        })
        .unwrap();
    // The datagram, then the stream queue emptied.
    assert_eq!(publisher, Some((2, 0)));
}
