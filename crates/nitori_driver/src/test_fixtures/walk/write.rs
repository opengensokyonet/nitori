//! Disjoint loans of selected rows and other members of the tree.

use alloc::vec::Vec;

use crate::{
    call::RootMut,
    driver::{child_key_step, child_storage},
    need::KeyedView,
    nitori_hetero::list_pat,
    structure::KeyAddress,
};

use super::{
    Conn1, Credit, LinkCore, LinkId, LinkPath, LogicalPath, PathKey, Planner, SentRecords,
    WalkComposition,
};

type Root<'a> = RootMut<'a, WalkComposition>;

pub(super) struct LinkWrites<'a> {
    paths: Vec<PathKey>,
    links: Vec<&'a mut LinkCore>,
}

impl LinkWrites<'_> {
    pub(super) fn for_each_path(&mut self, mut f: impl FnMut(PathKey, &mut [&mut LinkCore])) {
        for &path in &self.paths {
            f(path, &mut self.links);
        }
    }
}

pub(super) fn write_links(root: Root<'_>) -> LinkWrites<'_> {
    let paths = child_storage::<Conn1, LogicalPath, _, _>(root.into_parts());
    let mut loan = LinkWrites {
        paths: Vec::new(),
        links: Vec::new(),
    };
    for (key, path) in paths.iter_mut() {
        loan.paths.push(*key);
        let links = child_storage::<LogicalPath, LinkPath, _, _>(path);
        loan.links
            .extend(links.iter_mut().map(|(_, node)| &mut node.data.link_core));
    }
    loan
}

pub(super) struct PathBranches<'a> {
    records: Vec<(PathKey, &'a mut SentRecords)>,
    links: Vec<&'a LinkCore>,
}

impl PathBranches<'_> {
    pub(super) fn for_each_path(
        &mut self,
        mut f: impl FnMut(PathKey, &mut SentRecords, &[&LinkCore]),
    ) {
        for (key, records) in &mut self.records {
            f(*key, records, &self.links);
        }
    }
}

pub(super) fn path_branches(root: Root<'_>) -> PathBranches<'_> {
    let paths = child_storage::<Conn1, LogicalPath, _, _>(root.into_parts());
    let mut loan = PathBranches {
        records: Vec::new(),
        links: Vec::new(),
    };
    for (key, path) in paths.iter_mut() {
        loan.records.push((*key, &mut path.data.sent_records));
        let list_pat![_, links] = path.children.into_read();
        loan.links
            .extend(links.iter().map(|(_, n)| &n.data.link_core));
    }
    loan
}

pub(super) struct OwnFields<'a> {
    pub(super) planner: &'a mut Planner,
    pub(super) records: &'a mut SentRecords,
    pub(super) links: Vec<&'a LinkCore>,
    pub(super) credits: Vec<&'a Credit>,
}

fn link_keys(at: &KeyAddress<Conn1, LinkPath>) -> Option<(PathKey, LinkId)> {
    let path = child_key_step::<Conn1, LogicalPath, _>(at.route())?;
    let link = child_key_step::<LogicalPath, LinkPath, _>(path.below)?;
    Some((*path.key, *link.key))
}

pub(super) fn own_beside_members<'a>(
    root: Root<'a>,
    at: &KeyAddress<Conn1, LinkPath>,
) -> Option<OwnFields<'a>> {
    let (path_key, link_key) = link_keys(at)?;
    let mut selected_planner = None;
    let mut selected_records = None;
    let mut links = Vec::new();
    let mut credits = Vec::new();
    for (key, path) in child_storage::<Conn1, LogicalPath, _, _>(root.into_parts()).iter_mut() {
        let is_path = *key == path_key;
        if is_path {
            selected_records = Some(&mut path.data.sent_records);
        }
        let list_pat![entries, paths] = path.children.into_mut();
        credits.extend(
            entries
                .into_read()
                .iter()
                .map(|(_, entry)| &entry.data.credit),
        );
        for (key, node) in paths.iter_mut() {
            if is_path && *key == link_key {
                selected_planner = Some(&mut node.data.planner);
            }
            links.push(&node.data.link_core);
        }
    }
    Some(OwnFields {
        planner: selected_planner?,
        records: selected_records?,
        links,
        credits,
    })
}

pub(super) struct PlannerAndLinks<'a> {
    planner: &'a mut Planner,
    links: Vec<&'a LinkCore>,
}

impl PlannerAndLinks<'_> {
    pub(super) fn planner(&mut self) -> &mut Planner {
        self.planner
    }

    pub(super) fn links(&self) -> &[&LinkCore] {
        &self.links
    }
}

pub(super) fn planner_and_links<'a>(
    root: Root<'a>,
    at: &KeyAddress<Conn1, LinkPath>,
) -> Option<PlannerAndLinks<'a>> {
    let (path_key, link_key) = link_keys(at)?;
    let mut planner = None;
    let mut links = Vec::new();
    for (at_path, path) in child_storage::<Conn1, LogicalPath, _, _>(root.into_parts()).iter_mut() {
        for (at_link, node) in child_storage::<LogicalPath, LinkPath, _, _>(path).iter_mut() {
            if *at_path == path_key && *at_link == link_key {
                planner = Some(&mut node.data.planner);
            }
            links.push(&node.data.link_core);
        }
    }
    Some(PlannerAndLinks {
        planner: planner?,
        links,
    })
}

pub(super) type LinkMembers<'a> = KeyedView<(PathKey, LinkId), &'a mut LinkCore>;

pub(super) fn links_below_path<'a>(
    root: Root<'a>,
    at: &KeyAddress<Conn1, LogicalPath>,
) -> Option<LinkMembers<'a>> {
    let selected = child_key_step::<Conn1, LogicalPath, _>(at.route())?.key;
    let paths = child_storage::<Conn1, LogicalPath, _, _>(root.into_parts());
    Some(KeyedView::new(
        paths
            .iter_mut()
            .flat_map(|(path_key, path)| {
                let own = path_key == selected;
                child_storage::<LogicalPath, LinkPath, _, _>(path)
                    .iter_mut()
                    .map(move |(key, node)| ((*path_key, *key), &mut node.data.link_core, own))
            })
            .collect(),
    ))
}

pub(super) fn paths_above_link<'a>(
    root: Root<'a>,
    at: &KeyAddress<Conn1, LinkPath>,
) -> Option<KeyedView<PathKey, &'a mut SentRecords>> {
    let (selected, _) = link_keys(at)?;
    let paths = child_storage::<Conn1, LogicalPath, _, _>(root.into_parts());
    Some(KeyedView::new(
        paths
            .iter_mut()
            .map(|(key, node)| (*key, &mut node.data.sent_records, *key == selected))
            .collect(),
    ))
}
