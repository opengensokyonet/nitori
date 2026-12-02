//! The concrete access paths used by calls shared between driver fixtures.

use crate::{
    call::{RootMut, RootOf},
    structure::KeyAddress,
    test_fixtures::fixtures::{
        Congestion, Conn1, Conn2, LinkCore, LinkId, LinkPath, LogicalPath, PathKey, Planner,
        SentRecords,
    },
};

use super::calls::ClosesConn;

pub(super) fn one_address(path: PathKey, link: LinkId) -> KeyAddress<Conn1, LinkPath> {
    KeyAddress::below::<LogicalPath, _, _>(path, KeyAddress::child::<LinkPath, _>(link))
}

pub(super) fn two_address(link: LinkId) -> KeyAddress<Conn2, LinkPath> {
    KeyAddress::child::<LinkPath, _>(link)
}

pub struct LinkFields<'a> {
    pub(crate) planner: &'a mut Planner,
    pub(crate) core: &'a mut LinkCore,
    pub(crate) sent: &'a mut SentRecords,
    pub(crate) congestion: Option<&'a mut Congestion>,
}

pub(crate) trait LinkLoans: ClosesConn {
    fn link_fields<'a>(
        root: RootMut<'a, Self>,
        at: &KeyAddress<RootOf<Self>, LinkPath>,
    ) -> Option<LinkFields<'a>>;
}
