//! The concrete access paths used by calls shared between driver fixtures.

use nitori_hetero::list_pat;

use crate::{
    call::{ContextOf, RootMut, RootOf},
    driver::{ScopedOperation, operation_step, root_context},
    need::RequestBox,
    request::NodeRequest,
    structure::{KeyAddress, resolve_node},
    test_fixtures::fixtures::{
        Congestion, Conn1, Conn2, Keys, LinkCore, LinkId, LinkPath, LogicalPath, PathKey, Planner,
        SentRecords,
    },
};

use super::{Q1, Q2, calls::ClosesConn};

pub(super) fn one_address(path: PathKey, link: LinkId) -> KeyAddress<Conn1, LinkPath> {
    KeyAddress::below::<LogicalPath, _, _>(path, KeyAddress::child::<LinkPath, _>(link))
}

pub(super) fn two_address(link: LinkId) -> KeyAddress<Conn2, LinkPath> {
    KeyAddress::child::<LinkPath, _>(link)
}

pub struct LinkFields<'a> {
    pub(crate) key: LinkId,
    pub(crate) planner: &'a mut Planner,
    pub(crate) core: &'a mut LinkCore,
    pub(crate) sent: &'a mut SentRecords,
    pub(crate) keys: &'a Keys,
    pub(crate) congestion: Option<&'a mut Congestion>,
}

pub(crate) trait LinkLoans: ClosesConn {
    fn link_fields<'a>(
        root: RootMut<'a, Self>,
        at: &KeyAddress<RootOf<Self>, LinkPath>,
    ) -> Option<LinkFields<'a>>;
}

impl LinkLoans for Q1 {
    fn link_fields<'a>(
        root: RootMut<'a, Self>,
        at: &KeyAddress<Conn1, LinkPath>,
    ) -> Option<LinkFields<'a>> {
        let address = resolve_node(&root, at.route())?;
        let path = operation_step::<Conn1, LogicalPath, _, _>(root.into_parts(), address, false)?;
        let link = operation_step::<LogicalPath, LinkPath, _, _>(path.child, path.below, true)?;
        let list_pat![nitori_hetero::list_pat![_, keys], _, _] = path.data;
        let list_pat![_, nitori_hetero::list_pat![sent], _] = link.data;
        let list_pat![nitori_hetero::list_pat![core, planner], _, _] = link.child.data;
        let list_pat![recovery] = link.child.children.into_mut();
        let congestion = recovery.as_mut().map(|node| &mut node.data.1.0);
        Some(LinkFields {
            key: link.key?,
            planner,
            core,
            sent,
            keys,
            congestion,
        })
    }
}

impl LinkLoans for Q2 {
    fn link_fields<'a>(
        root: RootMut<'a, Self>,
        at: &KeyAddress<Conn2, LinkPath>,
    ) -> Option<LinkFields<'a>> {
        let address = resolve_node(&root, at.route())?;
        let link = operation_step::<Conn2, LinkPath, _, _>(root.into_parts(), address, true)?;
        let list_pat![
            nitori_hetero::list_pat![_, keys],
            nitori_hetero::list_pat![sent, _],
            _
        ] = link.data;
        let list_pat![nitori_hetero::list_pat![core, planner], _, _] = link.child.data;
        let list_pat![recovery] = link.child.children.into_mut();
        let congestion = recovery.as_mut().map(|node| &mut node.data.1.0);
        Some(LinkFields {
            key: link.key?,
            planner,
            core,
            sent,
            keys,
            congestion,
        })
    }
}

pub struct SendLoan;
impl<Q: LinkLoans> ScopedOperation<Q, LinkPath> for SendLoan {
    type View<'a> = LinkFields<'a>;

    fn lend<R>(
        root: RootMut<'_, Q>,
        at: &KeyAddress<RootOf<Q>, LinkPath>,
        _: &mut ContextOf<Q>,
        f: impl for<'a> FnOnce(Self::View<'a>) -> R,
    ) -> Option<R> {
        Q::link_fields(root, at).map(f)
    }
}

pub struct PlanBudget;
impl<Q: LinkLoans> ScopedOperation<Q, LinkPath> for PlanBudget {
    type View<'a> = &'a mut Planner;

    fn lend<R>(
        root: RootMut<'_, Q>,
        at: &KeyAddress<RootOf<Q>, LinkPath>,
        _: &mut ContextOf<Q>,
        f: impl for<'a> FnOnce(Self::View<'a>) -> R,
    ) -> Option<R> {
        Some(f(Q::link_fields(root, at)?.planner))
    }
}

pub struct PlanWait;
impl<Q: LinkLoans> ScopedOperation<Q, LinkPath> for PlanWait {
    type View<'a> = &'a mut LinkCore;

    fn lend<R>(
        root: RootMut<'_, Q>,
        at: &KeyAddress<RootOf<Q>, LinkPath>,
        _: &mut ContextOf<Q>,
        f: impl for<'a> FnOnce(Self::View<'a>) -> R,
    ) -> Option<R> {
        Some(f(Q::link_fields(root, at)?.core))
    }
}

pub struct CloseLoan;
impl<Q: LinkLoans> ScopedOperation<Q, LinkPath> for CloseLoan {
    type View<'a> = (LinkId, RequestBox<'a, NodeRequest<RootOf<Q>, RootOf<Q>>>);

    fn lend<R>(
        root: RootMut<'_, Q>,
        at: &KeyAddress<RootOf<Q>, LinkPath>,
        context: &mut ContextOf<Q>,
        f: impl for<'a> FnOnce(Self::View<'a>) -> R,
    ) -> Option<R> {
        let key = Q::link_fields(root, at)?.key;
        Some(f((key, root_context::<Q>(context).requests)))
    }
}
