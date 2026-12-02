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
    driver::{
        Driver, Projection, ReactionPlan, ScopedProjection, ShortContribution, ShortReaction,
        ViewField, check_reactions, compile_loans,
    },
    export_needs,
    id::Numbered,
    need::{EmptyPos, Mut, Need, Pos, Ref, View},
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

/// The fields for the protocol receiver's successive short loans.
struct ProtoSteps;
impl Need for ProtoSteps {
    type View<'a, P: Pos> = ProtoFrameFields<'a>;
}

/// The protocol part's frames.
struct ProtoFrames;
impl Contribute<Frames> for ProtoFrames {
    type Needs = ProtoSteps;
}
impl DispatchRun<Frames, ProtoFrame, (), u32> for ProtoFrames {
    fn dispatch_run<P: Pos>(steps: View<'_, Self::Needs, P>, frame: ProtoFrame, (): ()) -> u32 {
        let ProtoFrameFields {
            value,
            observed,
            acked,
            ..
        } = steps;
        value.0 += frame.add;
        ShortReaction::<RunChanged>::HANDLE.fire(ChangedLoan::from_fields(&*value, observed), ());
        if let Some(summary) = frame.acked {
            Branch::<Ext, Summaries>::HANDLE.dispatch(
                list![acked, &mut *value],
                ExtSummary(summary),
                (),
            );
        }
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

struct PlanningAndWriters<'a> {
    planned: &'a mut Value,
    writers: WriterLoans<'a>,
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

compile_loans! {
    ChangedLoan [] {
        read ChangedFields { ref value: Value, mut observed: Observed }
    }
}

struct RunChanged;
impl ReactionPlan for RunChanged {
    type Point = Changed;
    type Loan<'a> = ChangedLoan<'a>;

    fn run(loan: &mut Self::Loan<'_>, (): ()) {
        check_reactions::<TestComposition, Root, Changed, List![Observe]>();
        let fields = loan.read();
        Observe::run::<EmptyPos>(list![fields.value, fields.observed], ());
    }
}

compile_loans! {
    FrameLoans [] {
        proto ProtoFrameFields { mut value: Value, mut observed: Observed, mut acked: Acked }
        ext ExtFrameFields { mut value: Value }
        observed FrameObserved { ref observed: Observed }
    }
}
compile_loans! {
    BumpLoans [] {
        value BumpFields { mut value: Value }
    }
}
compile_loans! {
    SummaryLoans [] {
        ext ExtSummaryFields { mut acked: Acked, mut value: Value }
    }
}
compile_loans! {
    WriterLoans [] {
        stream StreamWriterFields { mut stream: StreamQueue, mut publisher: Publisher }
        datagram DatagramWriterFields { mut datagrams: DatagramQueue, mut publisher: Publisher }
    }
}

macro_rules! operations {
    (operations [$($callback:tt)+] ($($state:tt)*) ()) => {
        $($callback)+! { $($state)* => [
            scoped receive_frames [ReceiveFrames] [FrameLoans<'a>] on [Root] {
                |root, at, context| {
                    let list_pat![value, observed, acked] =
                        <TestComposition as ScopedProjection<Root, FrameFields>>::project(
                            Projection { root, at, context },
                        )?;
                    Some(FrameLoans::from_fields(value, observed, acked))
                }
            }
            scoped bump [RunBump] [BumpLoans<'a>] on [Root] {
                |root, at, context| {
                    let value = <TestComposition as ScopedProjection<Root, BumpValue>>::project(
                        Projection { root, at, context },
                    )?;
                    Some(BumpLoans::from_fields(value))
                }
            }
            scoped summaries [SummariesByPart] [SummaryLoans<'a>] on [Root] {
                |root, at, context| {
                    let list_pat![acked, value] =
                        <TestComposition as ScopedProjection<Root, SummaryFields>>::project(
                            Projection { root, at, context },
                        )?;
                    Some(SummaryLoans::from_fields(acked, value))
                }
            }
            scoped writers [WritersByPart] [WriterLoans<'a>] on [Root] {
                |root, at, context| {
                    let list_pat![stream, publisher, datagrams] =
                        <TestComposition as ScopedProjection<Root, WriterFields>>::project(
                            Projection { root, at, context },
                        )?;
                    Some(WriterLoans::from_fields(stream, publisher, datagrams))
                }
            }
            scoped fill_while_planning [FillWhilePlanning] [PlanningAndWriters<'a>] on [Root] {
                |root, at, context| {
                    let list_pat![value, stream, publisher, datagrams] =
                        <TestComposition as ScopedProjection<Root, PlanningFields>>::project(
                            Projection { root, at, context },
                        )?;
                    Some(PlanningAndWriters {
                        planned: value,
                        writers: WriterLoans::from_fields(stream, publisher, datagrams),
                    })
                }
            }
        ] }
    };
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
        [FrameFields] on [Root] needs [List![Mut<Value>, Mut<Observed>, Mut<Acked>]];
        [BumpValue] on [Root] needs [Mut<Value>];
        [SummaryFields] on [Root] needs [List![Mut<Acked>, Mut<Value>]];
        [WriterFields] on [Root] needs [List![Mut<StreamQueue>, Mut<Publisher>, Mut<DatagramQueue>]];
        [PlanningFields] on [Root] needs [
            List![Mut<Value>, Mut<StreamQueue>, Mut<Publisher>, Mut<DatagramQueue>]
        ];
    }
    operations Operations { [operations]() }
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

impl DispatchBranch<FrameLoans<'_>, ProtoFrame, (), u32> for ReceiveProto {
    fn run(loan: &mut FrameLoans<'_>, frame: ProtoFrame, (): ()) -> u32 {
        Branch::<Proto, Frames>::HANDLE.dispatch(loan.proto(), frame, ())
    }
}

impl DispatchBranch<FrameLoans<'_>, ExtFrame, (), u32> for ReceiveExt {
    fn run(loan: &mut FrameLoans<'_>, frame: ExtFrame, (): ()) -> u32 {
        Branch::<Ext, Frames>::HANDLE.dispatch(loan.ext().value, frame, ())
    }
}

struct BumpBranch<Owner>(core::marker::PhantomData<fn() -> Owner>);
type BumpBranches = List![BumpBranch<Proto>, BumpBranch<Ext>, EmptyBranch<Trailing>];
impl<Owner> BranchOwner for BumpBranch<Owner> {
    type Part = Owner;
}

impl<Owner> DispatchBranch<BumpLoans<'_>, (), &mut Vec<u32>, ()> for BumpBranch<Owner>
where
    Owner: crate::capability::contribution::ContributionTo<Bumps, TestComposition, Contribution = Bump>,
{
    fn run(loan: &mut BumpLoans<'_>, (): (), seen: &mut Vec<u32>) {
        Branch::<Owner, Bumps>::HANDLE.each(loan.value().value, seen);
    }
}

impl SummaryLoans<'_> {
    fn ext_summary(&mut self) -> View<'_, ExtSummaryNeeds, EmptyPos> {
        let fields = self.ext();
        list![fields.acked, fields.value]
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

impl DispatchBranch<WriterLoans<'_>, StreamItem, &mut Vec<u8>, usize> for StreamBranch {
    fn run(loan: &mut WriterLoans<'_>, item: StreamItem, packet: &mut Vec<u8>) -> usize {
        let fields = loan.stream();
        Branch::<Proto, Writers>::HANDLE.dispatch(
            list![fields.stream, fields.publisher],
            item,
            packet,
        )
    }
}

impl DispatchBranch<WriterLoans<'_>, DatagramItem, &mut Vec<u8>, usize> for DatagramBranch {
    fn run(loan: &mut WriterLoans<'_>, item: DatagramItem, packet: &mut Vec<u8>) -> usize {
        let fields = loan.datagram();
        Branch::<Ext, Writers>::HANDLE.dispatch(
            list![fields.datagrams, fields.publisher],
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
            let mut seen = Vec::new();
            for frame in wire {
                let value = FrameBranches::dispatch(&mut view, frame, ());
                seen.push((value, view.observed().observed.0));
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
        .bump(&KeyAddress::here(), |mut parts| {
            let mut seen = Vec::new();
            BumpBranches::each(&mut parts, &mut seen);
            BumpBranches::each(&mut parts, &mut seen);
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
        .summaries(&KeyAddress::here(), |mut parts| {
            let list_pat![acked, value] = parts.ext_summary();
            value.0 = 3;
            acked.1 = value.0;
            acked.1
        })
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
        .writers(&root, |mut writers| {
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
    let readback = driver.operate_named().fill_while_planning(&root, |loan| {
        let PlanningAndWriters {
            planned,
            mut writers,
        } = loan;
        planned.0 += 1;
        let mut packet = Vec::new();
        let result = WriterBranches::dispatch(
            &mut writers,
            inject::<_, _, PlannedItem>(StreamItem(1)),
            &mut packet,
        );
        planned.0 += result as u32;
        (planned.0, packet)
    });
    assert_eq!(readback, Ok(Some((2, vec![13]))));
}
