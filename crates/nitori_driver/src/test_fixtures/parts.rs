//! What the parts of the two structures do: their arguments, the
//! operations of their components, and their reaction points and
//! reactions. Every reaction and operation that does something notes it in
//! one log, so that a test can compare what ran, in which order.
extern crate std;

use alloc::{format, string::String, vec::Vec};
use core::cell::RefCell;

use nitori_hetero::{List, list_pat};

use super::fixtures::*;
use crate::call::tests::contributed::Receiving;
use crate::{
    call::tests::{BudgetA, BudgetB, Closing, Sending, Waiting, contributed as wire},
    capability::Contribution,
    component::{
        ArgsOf, Build, Component, ComponentView, EndCause, FindArgs, Held, Part, PartList,
        part_args,
    },
    export_needs,
    id::Numbered,
    need::{Members, Mut, OwnKey, Pos, Ref, Under, View},
    react::{NodeEnding, NodeStarted, Reaction, ReactionPoint},
    structure::NodeKind,
};

std::thread_local! {
    static LOG: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}
/// Note `line` in the log.
pub fn log(line: String) {
    LOG.with(|l| l.borrow_mut().push(line));
}
/// What was noted since the last time, leaving the log empty.
pub fn take_log() -> Vec<String> {
    LOG.with(|l| core::mem::take(&mut *l.borrow_mut()))
}

// ------------------------------------------------------------------ arguments

/// The core's arguments: nothing.
pub struct CoreArgs;
/// The loss part's arguments: the window a link starts with.
pub struct LossArgs {
    pub window: u32,
}
/// The watch's arguments: nothing.
pub struct WatchArgs;
crate::part! {
    impl<L> Part<L> for Core {
        type Args = CoreArgs;
        type Contributions = List![Contribution<wire::WireFrames, wire::CoreFrames>];
        components [Conn1: [ConnCore, Keys], Conn2: [ConnCore, Keys], Entry: [Credit, LinkLimit], LinkPath: [LinkCore, Planner]];
        calls [LinkPath: [Sending, BudgetA, Waiting, Closing, Receiving]];
        reactions [
            Conn1: [NodeStarted<LinkPath> => StartedAtConn, NodeEnding<LinkPath> => EndingAtConn],
            Conn2: [NodeStarted<LinkPath> => StartedAtConn, NodeEnding<LinkPath> => EndingAtConn],
            LinkPath: [PacketsSent => RA1, NodeStarted<LinkPath> => StartedAtLink, NodeEnding<LinkPath> => EndingAtLink],
        ];
    }
}
crate::part! {
    impl<L> Part<L> for Loss {
        type Args = LossArgs;
        type Contributions = List![Contribution<wire::WireFrames, wire::LossFrames>];
        components [Conn1: [RecoveryFactory], Conn2: [SentRecords, RecoveryFactory], LogicalPath: [SentRecords], LinkPath: [], Recovery: [Congestion]];
        calls [LinkPath: [BudgetB]];
        reactions [Conn1: [PacketsSent => RA2], Conn2: [PacketsSent => RA2]];
    }
}
crate::part! {
    impl<L> Part<L> for Watch {
        type Args = WatchArgs;
        components [LinkPath: [Held<Rtt>]];
    }
}
// ------------------------------------------------------------------ components

macro_rules! from_default {
    ($($c:ident),*) => {$(
        #[export_needs]
        impl<O: Part<L>, L: PartList<L>, K: NodeKind> Build<O, L, K> for $c {
            fn build<P: Pos>(
                _: &mut K::Start,
                _: &O::Args,
                _: &ArgsOf<L>,
                _: View<'_, Self::BuildNeeds, P>,
            ) -> Self {
                Self::default()
            }
        }

        #[export_needs]
        impl<O: Part<L>, L: PartList<L>, K: NodeKind> Component<O, L, K> for $c {}
    )*};
}
from_default!(
    ConnCore,
    Keys,
    Credit,
    LinkLimit,
    SentRecords,
    RecoveryFactory
);

/// A link core starts with the window of the loss part, when the list of
/// parts has it, and counts the key epoch when woken.
#[export_needs]
impl<O: Part<L>, L, K: NodeKind> Build<O, L, K> for LinkCore
where
    L: PartList<L> + FindArgs<Loss, L>,
{
    fn build<P: Pos>(
        _: &mut K::Start,
        _: &O::Args,
        args: &ArgsOf<L>,
        _: View<'_, Self::BuildNeeds, P>,
    ) -> Self {
        LinkCore {
            rx: part_args::<Loss, L>(args).map_or(0, |a| a.window),
        }
    }
}

#[export_needs]
impl<O: Part<L>, L, K: NodeKind> Component<O, L, K> for LinkCore
where
    L: PartList<L> + FindArgs<Loss, L>,
{
    type Needs = List![Ref<Keys>, Mut<RecoveryFactory>];
    fn wake<P: Pos>(view: ComponentView<'_, Self, Self::Needs, P>) {
        let ComponentView {
            state: me,
            needs: list_pat![keys, factory],
        } = view;
        me.rx += keys.epoch;
        factory.made += 1;
    }
}

/// A planner counts from the start of its link, its key and the key epoch,
/// and takes one of the start for the next component; it notes how it
/// ends.
#[export_needs]
impl<L: PartList<L>> Build<Core, L, LinkPath> for Planner {
    type BuildNeeds = List![OwnKey<LinkId>, Ref<Keys>, Mut<RecoveryFactory>];
    fn build<P: Pos>(
        start: &mut u64,
        _: &CoreArgs,
        _: &ArgsOf<L>,
        view: View<'_, Self::BuildNeeds, P>,
    ) -> Self {
        let list_pat![key, keys, factory] = view;
        factory.made += 1;
        let next_pn = *start + 100 * u64::from(key.0) + u64::from(keys.epoch);
        *start += 1;
        Planner { next_pn }
    }
}

#[export_needs]
impl<L: PartList<L>> Component<Core, L, LinkPath> for Planner {
    type Needs = List![Ref<LinkCore>];
    fn end<P: Pos>(view: ComponentView<'_, Self, Self::Needs, P>, cause: EndCause<'_, u8>) {
        let ComponentView {
            state: me,
            needs: list_pat![core],
        } = view;
        log(format!("end {cause:?} pn={} rx={}", me.next_pn, core.rx));
    }
}

/// A recovery's congestion starts with what its link's planner is at.
#[export_needs]
impl<L: PartList<L>> Build<Loss, L, Recovery> for Congestion {
    type BuildNeeds = List![Ref<Planner>, OwnKey<()>];
    fn build<P: Pos>(
        _: &mut (),
        _: &LossArgs,
        _: &ArgsOf<L>,
        view: View<'_, Self::BuildNeeds, P>,
    ) -> Self {
        let list_pat![planner, ()] = view;
        Congestion {
            in_flight: u32::try_from(planner.next_pn).unwrap_or(u32::MAX),
        }
    }
}

#[export_needs]
impl<L: PartList<L>> Component<Loss, L, Recovery> for Congestion {}

/// An estimator the host chooses: a bare type parameter, so it is held.
pub trait Estimator {
    fn new() -> Self;
}
#[derive(Debug, Default, PartialEq, Eq, Numbered)]
pub struct Rtt {
    pub samples: u32,
}
impl Estimator for Rtt {
    fn new() -> Self {
        Rtt { samples: 1 }
    }
}
#[export_needs]
impl<X: Estimator + Numbered + 'static, L: PartList<L>, K: NodeKind> Build<Watch, L, K>
    for Held<X>
{
    fn build<P: Pos>(
        _: &mut K::Start,
        _: &WatchArgs,
        _: &ArgsOf<L>,
        _: View<'_, Self::BuildNeeds, P>,
    ) -> Self {
        Held(X::new())
    }
}

#[export_needs]
impl<X: Estimator + Numbered + 'static, L: PartList<L>, K: NodeKind> Component<Watch, L, K>
    for Held<X>
{
}

// ------------------------------------------------------------------ reaction points

/// What a send tells: how many packets.
pub struct SentBatch {
    pub count: u32,
}
/// The core's point: packets were sent.
#[derive(Numbered)]
pub struct PacketsSent;
impl ReactionPoint for PacketsSent {
    type Payload<'a> = &'a SentBatch;
}
// ------------------------------------------------------------------ reactions

/// The core, at a link path, to packets sent: the link counts them, and so
/// does its recovery's congestion, where there is one.
pub struct RA1;
#[export_needs]
impl Reaction<PacketsSent> for RA1 {
    type Needs = List![Mut<LinkCore>, Under<LinkCore, Mut<Congestion>>];
    fn run<Q: Pos>(view: View<'_, Self::Needs, Q>, payload: &SentBatch) {
        let list_pat![link, mut congestion] = view;
        link.rx += payload.count;
        for (_, c) in congestion.iter_mut() {
            c.in_flight += payload.count;
        }
        log(format!(
            "RA1 count={} congestion={}",
            payload.count,
            congestion.len()
        ));
    }
}
/// The loss part, at the connection, to packets sent: it reads the key
/// epoch and the sent records.
pub struct RA2;
#[export_needs]
impl Reaction<PacketsSent> for RA2 {
    type Needs = List![Ref<Keys>, Ref<SentRecords>];
    fn run<Q: Pos>(view: View<'_, Self::Needs, Q>, payload: &SentBatch) {
        let list_pat![keys, sent] = view;
        log(format!(
            "RA2 epoch={} sent={} count={}",
            keys.epoch,
            sent.sent.len(),
            payload.count
        ));
    }
}
/// The core, at the connection, to a link path added: the connection
/// counts it.
pub struct StartedAtConn;
#[export_needs]
impl Reaction<NodeStarted<LinkPath>> for StartedAtConn {
    type Needs = List![Mut<ConnCore>, OwnKey<LinkId>];
    fn run<Q: Pos>(view: View<'_, Self::Needs, Q>, _: ()) {
        let list_pat![core, key] = view;
        core.rx += 1;
        log(format!("started@conn {}", key.0));
    }
}
/// The core, at the link path itself, to it being added.
pub struct StartedAtLink;
#[export_needs]
impl Reaction<NodeStarted<LinkPath>> for StartedAtLink {
    type Needs = List![Ref<Planner>];
    fn run<Q: Pos>(view: View<'_, Self::Needs, Q>, _: ()) {
        let list_pat![planner] = view;
        log(format!("started@link {}", planner.next_pn));
    }
}
/// The core, at the connection, to a link path ending.
pub struct EndingAtConn;
#[export_needs]
impl Reaction<NodeEnding<LinkPath>> for EndingAtConn {
    type Needs = List![Ref<LinkCore>, Mut<ConnCore>];
    fn run<Q: Pos>(view: View<'_, Self::Needs, Q>, _: ()) {
        let list_pat![link, core] = view;
        core.rx += 100;
        log(format!("ending@conn {}", link.rx));
    }
}
/// The core, at the link path itself, to it ending.
pub struct EndingAtLink;
#[export_needs]
impl Reaction<NodeEnding<LinkPath>> for EndingAtLink {
    type Needs = List![Ref<Planner>];
    fn run<Q: Pos>(view: View<'_, Self::Needs, Q>, _: ()) {
        let list_pat![planner] = view;
        log(format!("ending@link {}", planner.next_pn));
    }
}

#[allow(
    unused_imports,
    reason = "shared by compositions of the same fixture parts"
)]
#[allow(
    clippy::single_component_path_imports,
    reason = "other fixture modules need the macro callbacks"
)]
pub(crate) use {
    __nitori_Build_Congestion, __nitori_Build_ConnCore, __nitori_Build_Credit, __nitori_Build_Held,
    __nitori_Build_Keys, __nitori_Build_LinkCore, __nitori_Build_LinkLimit, __nitori_Build_Planner,
    __nitori_Build_RecoveryFactory, __nitori_Build_SentRecords, __nitori_Component_Congestion,
    __nitori_Component_ConnCore, __nitori_Component_Credit, __nitori_Component_Held,
    __nitori_Component_Keys, __nitori_Component_LinkCore, __nitori_Component_LinkLimit,
    __nitori_Component_Planner, __nitori_Component_RecoveryFactory, __nitori_Component_SentRecords,
    __nitori_Reaction_EndingAtConn, __nitori_Reaction_EndingAtLink, __nitori_Reaction_RA1,
    __nitori_Reaction_RA2, __nitori_Reaction_StartedAtConn, __nitori_Reaction_StartedAtLink,
    __nitori_part_Core, __nitori_part_Loss, __nitori_part_Watch,
};
