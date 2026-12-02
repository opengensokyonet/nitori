//! A contributed capability with two parts
//! whose contributions take the same component exclusive, each lent alone
//! for one frame. The protocol part's frame writes the value, ends that
//! borrow, fires a point whose reaction reads it, and may hand a summary to
//! the other part through a second family lent apart; the extension part's
//! frame writes the value itself.
#![allow(
    dead_code,
    reason = "the generated views also expose fields outside the contribution plans"
)]

use alloc::{vec, vec::Vec};

use nitori_hetero::{List, Sum, list, list::List0, list_pat, sum::inject};

use crate::{
    __private::calls::{Item, Root, StillClock},
    call::PartsOf,
    capability::{
        BranchOwner, BranchParts, Contribute, ContributionOf, DispatchBranch, DispatchByPart,
        DispatchRun, EachByPart, EachRun, EmptyBranch, PartContribution,
    },
    component::{ArgsOf, Build, Component, Part, PartList, PartSequenceOf},
    composition,
    driver::{Driver, ScopedProjection, ShortContribution, ViewField},
    export_needs,
    id::Numbered,
    need::{EmptyPos, Fire, Mut, Pos, Ref, SequentialNeeds, View},
    part,
    react::{Reaction, ReactionPoint},
    structure::KeyAddress,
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
#[crate::export_needs]
impl Reaction<Changed> for Observe {
    type Needs = List![Ref<Value>, Mut<Observed>];
    fn run<P: Pos>(list_pat![value, observed]: View<'_, Self::Needs, P>, (): ()) {
        observed.0 = value.0;
    }
}

/// The protocol part: the value, what was observed, and the reaction.
#[derive(Numbered)]
pub struct Proto;
part! {
    impl<L> Part<L> for Proto {
        type Args = ();
        components [Root: [Value, Observed, Publisher, StreamQueue]];
        reactions [Root: [Changed => Observe]];
    }
}
/// The extension part: what it was told was acknowledged.
#[derive(Numbered)]
pub struct Ext;
part! {
    impl<L> Part<L> for Ext {
        type Args = ();
        components [Root: [Acked, DatagramQueue]];
    }
}
/// A part after the last frame and plan alternative.
#[derive(Numbered)]
pub struct Trailing;
part! {
    impl<L> Part<L> for Trailing {
        type Args = ();
        components [];
    }
}
macro_rules! root_default {
    ($o:ty: $($c:ident),*) => {$(
        #[export_needs]
        impl<L: PartList<L>> Build<$o, L, Root> for $c {

            fn build<P: Pos>(_: &mut (), _: &(), _: &ArgsOf<L>, _: View<'_, List0, P>) -> Self {
                Self::default()
            }
        }
        #[export_needs]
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
type FrameSum = Sum![ProtoFrame, ExtFrame, nitori_hetero::sum::Sum0];

/// The family of acknowledgement summaries, handed back to the part whose
/// frame was acknowledged.
#[derive(Numbered)]
pub struct Summaries;
/// A summary for the extension part.
pub struct ExtSummary(u32);
/// The family every part runs in turn: bump the value, note it.
#[derive(Numbered)]
pub struct Bumps;

/// The protocol part's frames.
struct ProtoFrames;
impl Contribute<Frames> for ProtoFrames {
    type Needs = Mut<Value>;
}
impl DispatchRun<Frames, ProtoFrame, (), u32> for ProtoFrames {
    fn dispatch_run<P: Pos>(value: View<'_, Self::Needs, P>, frame: ProtoFrame, (): ()) -> u32 {
        value.0 += frame.add;
        value.0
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
    type Needs = List![Mut<Acked>, Mut<Value>];
}
impl DispatchRun<Summaries, ExtSummary, (), ()> for ExtSummaries {
    fn dispatch_run<P: Pos>(
        list_pat![acked, value]: View<'_, Self::Needs, P>,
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
type PlannedItem = Sum![StreamItem, DatagramItem, nitori_hetero::sum::Sum0];
/// The stream source's writer: its queue, and the publisher, exclusive.
pub struct WriteStream;
impl Contribute<Writers> for WriteStream {
    type Needs = List![Mut<StreamQueue>, Mut<Publisher>];
}
impl DispatchRun<Writers, StreamItem, &mut Vec<u8>, usize> for WriteStream {
    fn dispatch_run<P: Pos>(
        list_pat![queue, publisher]: View<'_, Self::Needs, P>,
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
    type Needs = List![Mut<DatagramQueue>, Mut<Publisher>];
}
impl DispatchRun<Writers, DatagramItem, &mut Vec<u8>, usize> for WriteDatagram {
    fn dispatch_run<P: Pos>(
        list_pat![queue, publisher]: View<'_, Self::Needs, P>,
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

/// Fill a packet by calling the selected writer for each planned item.
fn fill(
    items: impl IntoIterator<Item = PlannedItem>,
    mut write: impl FnMut(PlannedItem, &mut Vec<u8>),
) -> Vec<u8> {
    let mut packet = Vec::new();
    for item in items {
        write(item, &mut packet);
    }
    packet
}

/// Its writer has needs but no dispatch rule because there is no item for it.
pub struct TrailingWriter;
impl Contribute<Writers> for TrailingWriter {
    type Needs = Mut<Publisher>;
}

type Contributions = List![
    PartContribution<Proto, Frames, ProtoFrames>,
    PartContribution<Ext, Frames, ExtFrames>,
    PartContribution<Ext, Summaries, ExtSummaries>,
    PartContribution<Proto, Bumps, Bump>,
    PartContribution<Ext, Bumps, Bump>,
    PartContribution<Proto, Writers, WriteStream>,
    PartContribution<Ext, Writers, WriteDatagram>,
    PartContribution<Trailing, Writers, TrailingWriter>,
];

type Branch<Owner, Family> =
    ShortContribution<Family, ContributionOf<Owner, Family, TestComposition>>;
type ExtSummaryNeeds =
    <ContributionOf<Ext, Summaries, TestComposition> as Contribute<Summaries>>::Needs;

struct WritersView<'a> {
    stream: &'a mut StreamQueue,
    publisher: &'a mut Publisher,
    datagrams: &'a mut DatagramQueue,
}

struct TestComposition;
composition! {
    impl for TestComposition: Root, StillClock, u8, Contributions;
    parts [Proto, Ext, Trailing];
    views {
        RootView for Root;
        ItemView for Item under Root key u32;
    }
    scoped {
        receive_frames [FrameFields] on [Root] needs [SequentialNeeds<List![
            Mut<Value>, Fire<Changed>, List![Mut<Acked>, Mut<Value>], Ref<Observed>
        ]>];
        bump [BumpValue] on [Root] needs [Mut<Value>];
        summaries [SummaryFields] on [Root] needs [List![Mut<Acked>, Mut<Value>]];
        writers [WriterFields] on [Root] needs [List![Mut<StreamQueue>, Mut<Publisher>, Mut<DatagramQueue>]];
        fill_while_planning [PlanningFields] on [Root] needs [
            List![Mut<Value>, Mut<StreamQueue>, Mut<Publisher>, Mut<DatagramQueue>]
        ];
    }
}

struct ReceiveProto;
struct ReceiveExt;
type FrameBranches = List![ReceiveProto, ReceiveExt, EmptyBranch<Trailing>];
impl BranchOwner for ReceiveProto {
    type Part = Proto;
}
impl BranchOwner for ReceiveExt {
    type Part = Ext;
}

type FrameLoan<'a> = <TestComposition as ScopedProjection<Root, FrameFields>>::Loan<'a>;
type SeenFrame = (u32, u32);

impl DispatchBranch<FrameLoan<'_>, ProtoFrame, (), SeenFrame> for ReceiveProto {
    fn run(loan: &mut FrameLoan<'_>, frame: ProtoFrame, (): ()) -> SeenFrame {
        let summary = frame.acked;
        let (value, steps) = loan
            .reborrow()
            .next(|value| Branch::<Proto, Frames>::HANDLE.dispatch(value, frame, ()));
        let (_, steps) = steps.next(|mut firing| firing.fire(()));
        let steps = if let Some(summary) = summary {
            steps
                .next(|list_pat![acked, value]| {
                    Branch::<Ext, Summaries>::HANDLE.dispatch(
                        list![acked, value],
                        ExtSummary(summary),
                        (),
                    );
                })
                .1
        } else {
            steps.skip()
        };
        let (observed, _) = steps.next(|observed| observed.0);
        (value, observed)
    }
}

impl DispatchBranch<FrameLoan<'_>, ExtFrame, (), SeenFrame> for ReceiveExt {
    fn run(loan: &mut FrameLoan<'_>, frame: ExtFrame, (): ()) -> SeenFrame {
        let (value, steps) = loan
            .reborrow()
            .next(|value| Branch::<Ext, Frames>::HANDLE.dispatch(value, frame, ()));
        let (observed, _) = steps.skip().skip().next(|observed| observed.0);
        (value, observed)
    }
}

struct BumpBranch<Owner>(core::marker::PhantomData<fn() -> Owner>);
type BumpBranches = List![BumpBranch<Proto>, BumpBranch<Ext>, EmptyBranch<Trailing>];
impl<Owner> BranchOwner for BumpBranch<Owner> {
    type Part = Owner;
}

impl<Owner> DispatchBranch<&mut Value, (), &mut Vec<u32>, ()> for BumpBranch<Owner>
where
    Owner: crate::capability::contribution::ContributionTo<Bumps, TestComposition, Contribution = Bump>,
{
    fn run(loan: &mut &mut Value, (): (), seen: &mut Vec<u32>) {
        Branch::<Owner, Bumps>::HANDLE.each(loan, seen);
    }
}

struct StreamBranch;
struct DatagramBranch;
type WriterBranches = List![StreamBranch, DatagramBranch, EmptyBranch<Trailing>];
impl BranchOwner for StreamBranch {
    type Part = Proto;
}
impl BranchOwner for DatagramBranch {
    type Part = Ext;
}

impl DispatchBranch<WritersView<'_>, StreamItem, &mut Vec<u8>, usize> for StreamBranch {
    fn run(loan: &mut WritersView<'_>, item: StreamItem, packet: &mut Vec<u8>) -> usize {
        Branch::<Proto, Writers>::HANDLE.dispatch(
            list![&mut *loan.stream, &mut *loan.publisher],
            item,
            packet,
        )
    }
}

impl DispatchBranch<WritersView<'_>, DatagramItem, &mut Vec<u8>, usize> for DatagramBranch {
    fn run(loan: &mut WritersView<'_>, item: DatagramItem, packet: &mut Vec<u8>) -> usize {
        Branch::<Ext, Writers>::HANDLE.dispatch(
            list![&mut *loan.datagrams, &mut *loan.publisher],
            item,
            packet,
        )
    }
}

const _: () = {
    const fn check<B: BranchParts<Parts = PartSequenceOf<PartsOf<TestComposition>>>>() {}
    check::<FrameBranches>();
    check::<BumpBranches>();
    check::<WriterBranches>();
};

#[test]
fn each_frame_lends_its_part_alone_and_the_protocol_part_borrows_in_steps() {
    let mut driver = Driver::<TestComposition>::new(StillClock, (), list![(), (), ()], 0);
    let wire: [FrameSum; 5] = [
        inject(ProtoFrame {
            add: 40,
            acked: None,
        }),
        inject(ExtFrame(2)),
        inject(ProtoFrame {
            add: 1,
            acked: Some(7),
        }),
        inject(ExtFrame(5)),
        inject(ProtoFrame {
            add: 0,
            acked: Some(1),
        }),
    ];
    let seen = driver
        .operate_named()
        .receive_frames(&KeyAddress::here(), |mut view| {
            wire.into_iter()
                .map(|frame| FrameBranches::dispatch(&mut view, frame, ()))
                .collect::<Vec<_>>()
        })
        .unwrap();
    // The reaction sees the protocol part's write, after the extension
    // part's of the frame before; the extension part's frames fire nothing.
    assert_eq!(
        seen,
        Some(vec![(40, 40), (42, 40), (43, 43), (48, 43), (48, 48)])
    );
    let acked = driver
        .operate(&KeyAddress::here(), |view| {
            let acked = ViewField::<Acked>::field(&view);
            (acked.0, acked.1)
        })
        .unwrap();
    // Each summary saw the value the protocol part had just written.
    assert_eq!(acked, Some((8, 48)));
}

#[test]
fn every_part_runs_in_turn_lent_alone() {
    let mut driver = Driver::<TestComposition>::new(StillClock, (), list![(), (), ()], 0);
    let seen = driver
        .operate_named()
        .bump(&KeyAddress::here(), |mut value| {
            let mut seen = Vec::new();
            BumpBranches::each(&mut value, &mut seen);
            BumpBranches::each(&mut value, &mut seen);
            seen
        })
        .unwrap();
    assert_eq!(seen, Some(vec![1, 2, 3, 4]));
}

#[test]
fn one_part_is_lent_by_name() {
    let mut driver = Driver::<TestComposition>::new(StillClock, (), list![(), (), ()], 0);
    let seen = driver
        .operate_named()
        .summaries(
            &KeyAddress::here(),
            |inputs: View<'_, ExtSummaryNeeds, EmptyPos>| {
                let list_pat![acked, value] = inputs;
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
    let mut driver = Driver::<TestComposition>::new(StillClock, (), list![(), (), ()], 0);
    let root = KeyAddress::here();
    driver
        .operate(&root, |mut view| {
            ViewField::<StreamQueue>::field_mut(&mut view)
                .0
                .extend([1, 2, 3]);
            ViewField::<DatagramQueue>::field_mut(&mut view)
                .0
                .extend([9, 8]);
        })
        .unwrap();
    let packet = driver
        .operate_named()
        .writers(&root, |list_pat![stream, publisher, datagrams]| {
            let mut writers = WritersView {
                stream,
                publisher,
                datagrams,
            };
            fill(
                [
                    inject(StreamItem(2)),
                    inject(DatagramItem),
                    inject(StreamItem(2)),
                ],
                |item, packet| {
                    WriterBranches::dispatch(&mut writers, item, packet);
                },
            )
        })
        .unwrap();
    assert_eq!(packet, Some(vec![1, 2, 8, 3]));
    let publisher = driver
        .operate(&root, |view| {
            let publisher = ViewField::<Publisher>::field(&view);
            (publisher.changes, publisher.last)
        })
        .unwrap();
    // The datagram, then the stream queue emptied.
    assert_eq!(publisher, Some((2, 0)));
}

#[test]
fn packet_writer_reborrows_its_fields_while_the_planner_is_live() {
    let mut driver = Driver::<TestComposition>::new(StillClock, (), list![(), (), ()], 0);
    let root = KeyAddress::here();
    driver
        .operate(&root, |mut view| {
            ViewField::<StreamQueue>::field_mut(&mut view).0.push(13)
        })
        .unwrap();
    let readback = driver.operate_named().fill_while_planning(
        &root,
        |list_pat![planned, stream, publisher, datagrams]| {
            let mut writers = WritersView {
                stream,
                publisher,
                datagrams,
            };
            planned.0 += 1;
            let mut packet = Vec::new();
            let result = WriterBranches::dispatch(
                &mut writers,
                inject::<_, _, PlannedItem>(StreamItem(1)),
                &mut packet,
            );
            planned.0 += result as u32;
            (planned.0, packet)
        },
    );
    assert_eq!(readback, Ok(Some((2, vec![13]))));
}
