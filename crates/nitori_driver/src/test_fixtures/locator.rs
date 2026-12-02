//! Static projections of keyed members in two trees and across siblings.

use alloc::{vec, vec::Vec};
use nitori_hetero::{List, list};

use super::fixtures::*;
use crate::{
    component::Part,
    driver::{child_key_step, child_storage_ref},
    id::Numbered,
    structure::{
        ChildEntry, End, KeyAddress, Node, NodeKind, Share, SlotVec, Store, StoreOf, insert,
        resolve_node,
    },
};

type Entries = StoreOf<<SlotVec<LinkId, Entry> as ChildEntry>::Storage, Node<Entry, Parts>>;
type Links = StoreOf<<SlotVec<LinkId, LinkPath> as ChildEntry>::Storage, Node<LinkPath, Parts>>;

struct Selection<'a> {
    keys: &'a Keys,
    entries: &'a mut Entries,
    planner: &'a mut Planner,
    link: LinkId,
}

impl Selection<'_> {
    fn exact(&mut self, offset: u32) -> (&mut Credit, &LinkLimit) {
        self.maybe(offset)
            .expect("the required entry locator picked none of its candidates")
    }

    fn maybe(&mut self, offset: u32) -> Option<(&mut Credit, &LinkLimit)> {
        let key = LinkId(self.link.0 + offset);
        let entry = self.entries.get_mut(self.entries.find(&key)?)?;
        let nitori_hetero::list_pat![credit, limit] = &mut entry.data.0;
        Some((credit, limit))
    }
}

fn select<'a>(
    keys: &'a Keys,
    entries: &'a mut Entries,
    links: &'a mut Links,
    link: LinkId,
) -> Option<Selection<'a>> {
    let planner = &mut links.get_mut(links.find(&link)?)?.data.0.1;
    Some(Selection {
        keys,
        entries,
        planner,
        link,
    })
}

fn at_path(root: &mut Node<Conn1, Parts>, path: PathKey, link: LinkId) -> Option<Selection<'_>> {
    let keys = &root.data.0.1;
    let paths = &mut root.children.0;
    let path = paths.get_mut(paths.find(&path)?)?;
    select(keys, &mut path.children.0, &mut path.children.1, link)
}

fn at_conn(root: &mut Node<Conn2, Parts>, link: LinkId) -> Option<Selection<'_>> {
    select(
        &root.data.0.1,
        &mut root.children.0,
        &mut root.children.1,
        link,
    )
}

#[test]
fn matching_entry_lends_credit_and_limit() {
    let mut root = tree_one();
    let mut one = at_path(&mut root, PathKey(10), LinkId(2)).unwrap();
    assert!(one.keys.epoch > 0);
    one.planner.next_pn += 1;
    let (credit, limit) = one.exact(0);
    credit.available += 1;
    assert_eq!((credit.available, limit.max), (21, 200));

    let mut root = tree_two_raw();
    let mut two = at_conn(&mut root, LinkId(1)).unwrap();
    let (credit, limit) = two.exact(0);
    assert_eq!((credit.available, limit.max), (10, 100));
}

#[test]
fn entry_lookup_preserves_missing_keys() {
    let mut root = tree_one();
    let some = at_path(&mut root, PathKey(10), LinkId(1))
        .map(|mut selected| selected.maybe(1).map(|(credit, _)| credit.available));
    assert_eq!(some, Some(Some(20)));
    let absent =
        at_path(&mut root, PathKey(10), LinkId(2)).map(|mut selected| selected.maybe(1).is_none());
    assert_eq!(absent, Some(true));

    let mut root = tree_two_raw();
    let absent = at_conn(&mut root, LinkId(2)).map(|mut selected| selected.maybe(1).is_none());
    assert_eq!(absent, Some(true));
}

#[test]
fn stored_entry_keys_are_local_to_each_path() {
    let root = tree_one();
    let got: Vec<_> = root
        .children
        .0
        .iter()
        .map(|(key, path)| {
            let entries = &path.children.0;
            let credit = entries
                .find(&LinkId(1))
                .and_then(|handle| entries.get(handle))
                .map(|entry| entry.data.0.0.available);
            (*key, credit)
        })
        .collect();
    assert_eq!(got, vec![(PathKey(10), Some(10)), (PathKey(20), None)]);
}

#[derive(Numbered)]
struct Conn3;
impl NodeKind for Conn3 {
    type Children = List![SlotVec<LinkId, Entry>, SlotVec<PathKey, LinkPath>];
}

#[derive(Numbered)]
struct CrossBranch;
impl<L> Part<L> for CrossBranch {
    type Args = ();
    type Shares = List![
        Share<Conn3, List![ConnCore]>,
        Share<Entry, List![Credit]>,
        Share<LinkPath, List![Planner]>,
    ];
}

fn cross_branch_tree() -> Node<Conn3, List![CrossBranch]> {
    let mut root = Node::new(list![nitori_hetero::list![ConnCore::default()]]);
    for (key, available) in [(LinkId(1), 10), (LinkId(2), 20)] {
        insert(
            &mut root,
            End,
            key,
            Node::<Entry, _>::new(list![nitori_hetero::list![Credit { available }]]),
        )
        .ok()
        .expect("the entry key is free");
    }
    insert(
        &mut root,
        End,
        PathKey(2),
        Node::<LinkPath, _>::new(list![nitori_hetero::list![Planner::default()]]),
    )
    .ok()
    .expect("the link path key is free");
    root
}

#[test]
fn stores_with_distinct_key_types_lend_separate_members() {
    let mut root = cross_branch_tree();
    let (entries, paths) = (&mut root.children.0, &mut root.children.1);
    let path = paths.get_mut(paths.find(&PathKey(2)).unwrap()).unwrap();
    let found = entries.find(&LinkId(2)).unwrap();
    let credit = &mut entries.get_mut(found).unwrap().data.0.0;
    let planner = &mut path.data.0.0;
    credit.available += 1;
    planner.next_pn += 1;
    assert_eq!((credit.available, planner.next_pn), (21, 1));

    let first = entries.get(entries.find(&LinkId(1)).unwrap()).unwrap();
    let second = entries.get(entries.find(&LinkId(2)).unwrap()).unwrap();
    assert_eq!(
        (first.data.0.0.available, second.data.0.0.available),
        (10, 21)
    );
}

#[test]
fn building_a_recovery_locates_an_entry_using_its_parents_key() {
    let root = cross_branch_tree();
    let at = KeyAddress::<Conn3, Conn3>::below::<LinkPath, _, _>(
        PathKey(2),
        KeyAddress::child::<Recovery, _>(()),
    );
    assert!(resolve_node(&root, at.route()).is_none());

    let built = (|| {
        let parent = child_key_step::<Conn3, LinkPath, _>(at.route())?;
        let parent_at = KeyAddress::<Conn3, Conn3>::child::<LinkPath, _>(*parent.key);
        resolve_node(&root, parent_at.route())?;
        let entries = child_storage_ref::<Conn3, Entry, _, _>(&root);
        let entry = entries
            .find(&LinkId(parent.key.0))
            .and_then(|handle| entries.get(handle))
            .expect("the parent path has a matching entry");
        Some(entry.data.0.0.available)
    })();
    assert_eq!(built, Some(20));
}
