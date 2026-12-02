//! Shared projections below a walk operation's declared anchor.

use alloc::vec::Vec;
use core::ops::Range;

use super::{
    Conn1, LinkCore, LinkId, LinkPath, LogicalPath, PathKey, Planner, SentRecords, WalkComposition,
};
use crate::{
    call::{PartsOf, RootMut},
    driver::{child_key_step, child_storage, child_storage_ref},
    structure::{ChildEntry, ChildRef, KeyAddress, Node, SlotVec},
};

type PathNode = Node<LogicalPath, PartsOf<WalkComposition>>;
type LinkNode = Node<LinkPath, PartsOf<WalkComposition>>;
type NearLinks<'a, T> = Vec<(&'a LinkId, &'a T)>;
type LinkMember<'a, T> = ((&'a PathKey, &'a LinkId), &'a T);
pub(super) type AllLinks<'a, T> = Vec<LinkMember<'a, T>>;

pub(super) type Paths<'a> = ChildRef<
    'a,
    <SlotVec<PathKey, LogicalPath> as ChildEntry>::Storage,
    LogicalPath,
    PartsOf<WalkComposition>,
>;

pub(super) fn paths(root: RootMut<'_, WalkComposition>) -> Paths<'_> {
    child_storage::<Conn1, LogicalPath, _, _>(root.into_parts()).into_read()
}

fn links(path: &PathNode) -> impl Iterator<Item = (&LinkId, &LinkNode)> {
    child_storage_ref::<LogicalPath, LinkPath, _, _>(path).iter()
}

pub(super) fn path_at<'a>(
    paths: Paths<'a>,
    at: &KeyAddress<Conn1, LinkPath>,
) -> Option<&'a PathNode> {
    let path = child_key_step::<Conn1, LogicalPath, _>(at.route())?;
    let link = child_key_step::<LogicalPath, LinkPath, _>(path.below)?;
    if link.below.below_here().is_some() {
        return None;
    }
    let path = paths.get(paths.find(path.key)?)?;
    let links = child_storage_ref::<LogicalPath, LinkPath, _, _>(path);
    links.get(links.find(link.key)?)?;
    Some(path)
}

fn all_links<'a, T>(
    paths: Paths<'a>,
    field: impl Fn(&'a LinkNode) -> &'a T + Copy,
) -> AllLinks<'a, T> {
    paths
        .iter()
        .flat_map(|(path_key, path)| {
            links(path).map(move |(link_key, link)| ((path_key, link_key), field(link)))
        })
        .collect()
}

pub(super) fn all_planners(paths: Paths<'_>) -> AllLinks<'_, Planner> {
    all_links(paths, |link| &link.data.planner)
}

pub(super) fn all_link_cores(paths: Paths<'_>) -> AllLinks<'_, LinkCore> {
    all_links(paths, |link| &link.data.link_core)
}

pub(super) struct TwoAnchors<'a> {
    pub(super) near: NearLinks<'a, Planner>,
    pub(super) all: AllLinks<'a, Planner>,
}

pub(super) fn two_anchors<'a>(
    paths: Paths<'a>,
    at: &KeyAddress<Conn1, LinkPath>,
) -> Option<TwoAnchors<'a>> {
    let path = path_at(paths, at)?;
    Some(TwoAnchors {
        near: links(path)
            .map(|(key, link)| (key, &link.data.planner))
            .collect(),
        all: all_planners(paths),
    })
}

pub(super) struct AnchorInside<'a> {
    pub(super) near: NearLinks<'a, LinkCore>,
    pub(super) all: AllLinks<'a, Planner>,
}

pub(super) fn anchor_inside<'a>(
    paths: Paths<'a>,
    at: &KeyAddress<Conn1, LinkPath>,
) -> Option<AnchorInside<'a>> {
    let path = path_at(paths, at)?;
    Some(AnchorInside {
        near: links(path)
            .map(|(key, link)| (key, &link.data.link_core))
            .collect(),
        all: all_planners(paths),
    })
}

pub(super) struct PlannersAndRecords<'a> {
    pub(super) planners: AllLinks<'a, Planner>,
    pub(super) records: Vec<(&'a PathKey, &'a SentRecords)>,
}

pub(super) fn planners_and_records(paths: Paths<'_>) -> PlannersAndRecords<'_> {
    let mut planners = Vec::new();
    let mut records = Vec::new();
    for (path_key, path) in paths.iter() {
        records.push((path_key, &path.data.sent_records));
        planners
            .extend(links(path).map(|(link_key, link)| ((path_key, link_key), &link.data.planner)));
    }
    PlannersAndRecords { planners, records }
}

struct PathRange<'a> {
    key: &'a PathKey,
    records: &'a SentRecords,
    links: Range<usize>,
}

pub(super) struct PathRead<'a> {
    paths: Vec<PathRange<'a>>,
    all: AllLinks<'a, LinkCore>,
}

pub(super) struct PathMember<'a> {
    pub(super) key: &'a PathKey,
    pub(super) records: &'a SentRecords,
    pub(super) all: &'a [LinkMember<'a, LinkCore>],
    near: &'a [LinkMember<'a, LinkCore>],
}

impl<'a> PathMember<'a> {
    pub(super) fn near(&self) -> impl ExactSizeIterator<Item = (&'a LinkId, &'a LinkCore)> {
        self.near.iter().map(|&((_, key), core)| (key, core))
    }
}

impl<'a> PathRead<'a> {
    pub(super) fn new(paths: Paths<'a>) -> Self {
        let mut groups = Vec::new();
        let mut all = Vec::new();
        for (key, path) in paths.iter() {
            let start = all.len();
            all.extend(links(path).map(|(id, link)| ((key, id), &link.data.link_core)));
            groups.push(PathRange {
                key,
                records: &path.data.sent_records,
                links: start..all.len(),
            });
        }
        Self { paths: groups, all }
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = PathMember<'_>> {
        self.paths.iter().map(|path| PathMember {
            key: path.key,
            records: path.records,
            all: &self.all,
            near: &self.all[path.links.clone()],
        })
    }
}
