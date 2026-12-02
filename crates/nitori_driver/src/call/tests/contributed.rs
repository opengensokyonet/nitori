//! A contributed capability used by a call generic over the structure,
//! through what a bound of the composition says of the contributions: frames
//! dispatched by the sum of every part's, two parts with frames and one
//! without.
use alloc::format;

use nitori_call::{LentAccess, call};
use nitori_hetero::{List, list, list::List0, list_pat};
use nitori_hetero::{
    list::{FullList, NonEmpty, for_list_shapes},
    sum::{FullSum, Sum, Sum0, Sum2, for_sum_shapes},
};

use super::{
    Q1, Q2, cx, host,
    link::{LinkFields, LinkLoans},
    noop,
};
use crate::{
    call::{
        CallFamily, CallKind, Composition, ContextOf, Declared, LoanNeeds, PartsOf, RootMut,
        RootOf, poll_call, start_calls,
    },
    capability::{Contribute, ContributionOf, DispatchRun, contribution::ContributionTo},
    driver::{ScopedNeed, ScopedOperation, ShortContribution},
    id::Numbered,
    need::{Mut, Pos, View},
    structure::KeyAddress,
    test_fixtures::{
        fixtures::{
            Conn1, Conn2, Core, LinkCore, LinkId, LinkPath, LogicalPath, Loss, PathKey,
            SentRecords, Watch, same_on_both, tree_one_as_two, tree_two,
        },
        parts::{log, take_log},
    },
};

/// The family: frames, each dispatched to its part.
#[derive(Numbered)]
pub struct WireFrames;
/// The core's frame: an acknowledgement.
pub struct Ack(pub u32);
/// The loss part's frame: a loss.
pub struct Lost(pub u32);

/// A frame read off the wire, by its type byte and its value.
pub trait Decode: Sized {
    /// The frame, when the type byte is one of its.
    fn decode(raw: (u8, u32)) -> Option<Self>;
}
impl Decode for Ack {
    fn decode((t, v): (u8, u32)) -> Option<Self> {
        (t == 0).then_some(Ack(v))
    }
}
impl Decode for Lost {
    fn decode((t, v): (u8, u32)) -> Option<Self> {
        (t == 1).then_some(Lost(v))
    }
}
macro_rules! decode_sum {
    (empty $empty:path) => {
        impl Decode for $empty {
            fn decode(_: (u8, u32)) -> Option<Self> {
                None
            }
        }
    };
    (segment $krate:ident::sum::$shape:ident; $tail:ident $tail_variant:ident;
        $(($item:ident $binder:ident $variant:ident))+
    ) => {
        impl<$($item: Decode,)+ $tail: FullSum + Decode> Decode
            for $krate::sum::$shape<$($item,)+ $tail>
        {
            fn decode(raw: (u8, u32)) -> Option<Self> {
                $(
                    if let Some(frame) = $item::decode(raw) {
                        return Some(Self::$variant(frame));
                    }
                )+
                $tail::decode(raw).map(Self::$tail_variant)
            }
        }
    };
}

for_sum_shapes!(decode_sum);

/// The frames of one part, defined once, on the wire's side.
pub trait FramePart {
    /// Its frames before the remaining parts' sum.
    type Frames<Tail: Sum>: Sum;
}
impl FramePart for Core {
    type Frames<Tail: Sum> = Tail::Prepended<Ack>;
}
impl FramePart for Loss {
    type Frames<Tail: Sum> = Tail::Prepended<Lost>;
}
impl FramePart for Watch {
    type Frames<Tail: Sum> = Tail;
}
/// The frames of a list of parts: the sum of every part's.
pub trait FrameSet {
    /// The sum.
    type Sum: Sum;
}
impl FrameSet for List0 {
    type Sum = Sum0;
}
macro_rules! frame_set {
    (empty $empty:path) => {};
    (segment $krate:ident::list::$shape:ident; $tail:ident $value:ident;
        ($first:ident $field:ident) $(($item:ident $slot:ident))*
    ) => {
        impl<$first: FramePart, $($item,)* $tail: FullList, Remaining: FrameSet> FrameSet
            for $krate::list::$shape<$first, $($item,)* $tail>
        where
            Self: NonEmpty<Tail = Remaining>,
        {
            type Sum = <$first as FramePart>::Frames<Remaining::Sum>;
        }
    };
}
for_list_shapes!(frame_set);
impl<Parts: FrameSet, Rows> FrameSet for crate::structure::PartsWithRows<Parts, Rows> {
    type Sum = Parts::Sum;
}
/// The frames of the parts of `Q`.
pub type FramesOf<Q> = <PartsOf<Q> as FrameSet>::Sum;

/// The core's contribution: count what is acknowledged.
pub struct CoreFrames;
impl Contribute<WireFrames> for CoreFrames {
    type Needs = List![Mut<LinkCore>];
}
impl DispatchRun<WireFrames, Ack, (), u32> for CoreFrames {
    fn dispatch_run<P: Pos>(list_pat![core]: View<'_, Self::Needs, P>, ack: Ack, _: ()) -> u32 {
        core.rx += ack.0;
        core.rx
    }
}
/// The loss part's contribution: count what is lost.
pub struct LossFrames;
impl Contribute<WireFrames> for LossFrames {
    type Needs = List![Mut<SentRecords>];
}
impl DispatchRun<WireFrames, Lost, (), u32> for LossFrames {
    fn dispatch_run<P: Pos>(list_pat![sent]: View<'_, Self::Needs, P>, lost: Lost, _: ()) -> u32 {
        sent.acked += lost.0;
        sent.acked
    }
}

/// The two disjoint fields borrowed for one receive poll.
pub struct ReceiveFields<'a> {
    core: &'a mut LinkCore,
    sent: &'a mut SentRecords,
}

/// Dispatches the active frame using the contributions selected by `Q`.
pub trait DispatchFrame<Q>: Sum {
    /// Lends the selected contribution its fields and runs it.
    fn dispatch(self, fields: &mut ReceiveFields<'_>) -> u32;
}

impl<Q> DispatchFrame<Q> for Sum2<Ack, Lost>
where
    Core: ContributionTo<WireFrames, Q>,
    Loss: ContributionTo<WireFrames, Q>,
    ContributionOf<Core, WireFrames, Q>: DispatchRun<WireFrames, Ack, (), u32>
        + Contribute<WireFrames, Needs = List![Mut<LinkCore>]>,
    ContributionOf<Loss, WireFrames, Q>: DispatchRun<WireFrames, Lost, (), u32>
        + Contribute<WireFrames, Needs = List![Mut<SentRecords>]>,
{
    fn dispatch(self, fields: &mut ReceiveFields<'_>) -> u32 {
        match self {
            Sum2::V0(ack) => {
                ShortContribution::<WireFrames, ContributionOf<Core, WireFrames, Q>>::HANDLE
                    .dispatch(list![&mut *fields.core], ack, ())
            }
            Sum2::V1(lost) => {
                ShortContribution::<WireFrames, ContributionOf<Loss, WireFrames, Q>>::HANDLE
                    .dispatch(list![&mut *fields.sent], lost, ())
            }
            Sum2::Next(empty) => match empty {},
        }
    }
}

/// What a call that dispatches frames asks of the composition.
pub trait DispatchesFrames:
    LinkLoans + Composition<Parts: FrameSet<Sum: Decode + DispatchFrame<Self>>>
{
}
impl<Q> DispatchesFrames for Q where
    Q: LinkLoans + Composition<Parts: FrameSet<Sum: Decode + DispatchFrame<Q>>>
{
}

/// The named loan for a receive call.
pub struct ReceivePlan;

impl<Q: LinkLoans> ScopedOperation<Q, LinkPath> for ReceivePlan {
    type View<'a> = ReceiveFields<'a>;

    fn lend<R>(
        root: RootMut<'_, Q>,
        at: &KeyAddress<RootOf<Q>, LinkPath>,
        _: &mut ContextOf<Q>,
        f: impl for<'a> FnOnce(Self::View<'a>) -> R,
    ) -> Option<R> {
        let LinkFields { core, sent, .. } = Q::link_fields(root, at)?;
        Some(f(ReceiveFields { core, sent }))
    }
}

/// A receive: every frame read, dispatched by the sum to its part,
/// and what the contribution answered noted; a type byte no part has is noted as
/// unknown.
impl<Q: DispatchesFrames> CallKind<Q, LinkPath> for Receiving {
    type Needs = ScopedNeed<Q, LinkPath, ReceivePlan>;
    type Plan = Declared<ReceivePlan>;
    type Op = Self;
    fn start(_: &mut u64) -> Self {
        Receiving::new()
    }
}
#[call]
pub async fn receiving<W: CallFamily<C = Receiving, Q: DispatchesFrames, K = LinkPath>>(
    host: &mut impl LentAccess<Family = W>,
) {
    host.with(|mut view| {
        let fields = view.needs();
        for raw in [(0, 5), (1, 2), (9, 9), (0, 3), (1, 4)] {
            match FramesOf::<W::Q>::decode(raw) {
                Some(frame) => log(format!(
                    "{} -> {}",
                    raw.0,
                    <FramesOf<W::Q> as DispatchFrame<W::Q>>::dispatch(frame, fields)
                )),
                None => log(format!("{} unknown", raw.0)),
            }
        }
    });
}

/// What a receive did: the poll, the log, the link's count and the sent
/// records' count.
type Received = (
    Option<bool>,
    alloc::vec::Vec<alloc::string::String>,
    Option<u32>,
    Option<u32>,
);

fn received<Q: LinkLoans>(
    root: RootMut<'_, Q>,
    at: &KeyAddress<RootOf<Q>, LinkPath>,
    polled: Option<bool>,
) -> Received {
    let log = take_log();
    let (rx, acked) = Q::link_fields(root, at).map_or((None, None), |fields| {
        (Some(fields.core.rx), Some(fields.sent.acked))
    });
    (polled, log, rx, acked)
}

#[test]
fn dispatched_through_the_bound() {
    let mut root = tree_one_as_two();
    let mut cx1 = cx::<Q1>();
    let at = nitori_hetero::list![PathKey(10), LinkId(1)];
    let nitori_hetero::list_pat![_, _, _, _, receiving, _] = start_calls::<Q1, LinkPath, _>(&mut 5);
    take_log();
    let mut receiving = core::pin::pin!(receiving);
    let polled = poll_call::<Q1, LinkPath, Receiving, _, _>(
        &mut root,
        &at,
        &mut cx1,
        receiving.as_mut(),
        &mut host(0),
        &mut noop(),
    )
    .map(|p| p.is_ready());
    let route = KeyAddress::<Conn1, Conn1>::below::<LogicalPath, _, _>(
        PathKey(10),
        KeyAddress::child::<LinkPath, _>(LinkId(1)),
    );
    let one = received::<Q1>(root.view_root_mut(), &route, polled);
    let mut root = tree_two();
    let mut cx2 = cx::<Q2>();
    let at = nitori_hetero::list![LinkId(1)];
    let nitori_hetero::list_pat![_, _, _, _, receiving, _] = start_calls::<Q2, LinkPath, _>(&mut 5);
    take_log();
    let mut receiving = core::pin::pin!(receiving);
    let polled = poll_call::<Q2, LinkPath, Receiving, _, _>(
        &mut root,
        &at,
        &mut cx2,
        receiving.as_mut(),
        &mut host(0),
        &mut noop(),
    )
    .map(|p| p.is_ready());
    let route = KeyAddress::<Conn2, Conn2>::child::<LinkPath, _>(LinkId(1));
    let two = received::<Q2>(root.view_root_mut(), &route, polled);
    same_on_both(
        one,
        two,
        (
            Some(true),
            ["0 -> 5", "1 -> 2", "9 unknown", "0 -> 8", "1 -> 6"]
                .map(alloc::string::String::from)
                .to_vec(),
            Some(8),
            Some(6),
        ),
    );
}
