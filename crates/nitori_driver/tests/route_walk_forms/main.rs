//! The generic route walker behind tree needs with an `Under`: every form the
//! composition macros hand to it, checked for the values borrowed, the nodes
//! written and the nodes left alone.
//!
//! The tree is a `Conn` root with `Path` children, `Link` children of paths,
//! and `Entry` children of the root; an entry is kept under the key of the
//! link it belongs to. The test modules share it through the crate root.
#![feature(impl_trait_in_assoc_type)]
#![allow(dead_code, reason = "the test exercises selected generated views")]

mod addresses;
mod at_in_under;
mod exclusive;
mod missing_target;

use nitori_driver::{
    __private::calls::StillClock,
    component::{ArgsOf, Build, Component, Part, PartList},
    composition,
    driver::{Driver, Edit, HandlerFor, ViewField, child_key_step},
    export_needs,
    id::Numbered,
    need::{At, Mut, OwnAddress, OwnKey, Pos, Ref, Under, View},
    nitori_hetero::{List, list},
    part,
    request::{HandleRequest, NodeRequest, UndeliveredReason},
    structure::{KeyAddress, KeyRoute, NodeKind, SlotVec},
};

#[derive(Numbered)]
struct Conn;
impl NodeKind for Conn {
    type Children = List![SlotVec<u32, Path>, SlotVec<u32, Entry>];
    type Request = AddUnderConn;
    type Handler = AddConnChild;
}

#[derive(Numbered)]
struct Path;
impl NodeKind for Path {
    type Children = List![SlotVec<u32, Link>];
    type Request = (u32, u32);
    type Handler = AddLink;
}

#[derive(Numbered)]
struct Link;
impl NodeKind for Link {
    type Children = List![];
    type Start = u32;
}

#[derive(Numbered)]
struct Entry;
impl NodeKind for Entry {
    type Children = List![];
    type Start = u32;
}

enum AddUnderConn {
    Path(u32),
    Entry(u32, u32),
}

struct AddConnChild;
#[export_needs]
impl HandleRequest<Conn, ()> for AddConnChild {
    type Needs = List![];

    fn handle<P: HandlerFor<Conn, Self, ()>>(mut edit: Edit<'_, Conn, P>, add: AddUnderConn) {
        match add {
            AddUnderConn::Path(key) => edit.add::<Path, _>(key, ()).unwrap(),
            AddUnderConn::Entry(key, value) => edit.add::<Entry, _>(key, value).unwrap(),
        }
    }

    fn undelivered<R: NodeKind>(_: NodeRequest<R, Conn>, _: UndeliveredReason) {}
}

struct AddLink;
#[export_needs]
impl HandleRequest<Path, ()> for AddLink {
    type Needs = List![];

    fn handle<P: HandlerFor<Path, Self, ()>>(
        mut edit: Edit<'_, Path, P>,
        (key, value): (u32, u32),
    ) {
        edit.add::<Link, _>(key, value).unwrap();
    }

    fn undelivered<R: NodeKind>(_: NodeRequest<R, Path>, _: UndeliveredReason) {}
}

macro_rules! field {
    ($field:ident on $kind:ident, $start:ty, $initial:expr) => {
        #[derive(Numbered)]
        pub struct $field(u32);

        #[export_needs]
        impl<L: PartList<L>> Build<Fields, L, $kind> for $field {
            fn build<P: Pos>(
                start: &mut $start,
                _: &(),
                _: &ArgsOf<L>,
                _: View<'_, Self::BuildNeeds, P>,
            ) -> Self {
                Self(($initial)(start))
            }
        }

        #[export_needs]
        impl<L: PartList<L>> Component<Fields, L, $kind> for $field {}
    };
}

field!(RootMark on Conn, (), |_| 0);
field!(Report on Conn, (), |_| 0);
field!(PathMark on Path, (), |_| 0);
field!(LinkValue on Link, u32, |value: &mut u32| *value);
field!(LinkNote on Link, u32, |value: &mut u32| *value * 10);
field!(EntryValue on Entry, u32, |value: &mut u32| *value);

#[derive(Numbered)]
struct Fields;
part! {
    impl<L> Part<L> for Fields {
        type Args = ();
        components [
            Conn: [RootMark, Report],
            Path: [PathMark],
            Link: [LinkValue, LinkNote],
            Entry: [EntryValue],
        ];
    }
}

/// The path of a lend point at or below a path.
fn path_of(from: &KeyRoute<Conn>) -> KeyAddress<Conn, Path> {
    let path = child_key_step::<Conn, Path, _>(from).expect("the lend point is below a path");
    KeyAddress::<Conn, Conn>::child::<Path, _>(*path.key)
}

/// The entry kept under the key of the lend point's link.
fn entry_of(from: &KeyRoute<Conn>) -> KeyAddress<Conn, Entry> {
    let path = child_key_step::<Conn, Path, _>(from).expect("the lend point is below a path");
    let link = child_key_step::<Path, Link, _>(path.below).expect("the lend point is a link");
    KeyAddress::<Conn, Conn>::child::<Entry, _>(*link.key)
}

struct Q;
composition! {
    impl for Q: Conn, StillClock, ();
    parts [Fields];
    views {
        ConnView for Conn;
        PathView for Path under Conn key u32;
        LinkView for Link under Path key u32;
        EntryView for Entry under Conn key u32;
    }
    handlers [Conn: AddConnChild, Path: AddLink];
    locators {
        [RootMark] on [Conn] => |_, _| KeyAddress::here();
        [PathMark] on [Path] => |_, from| path_of(from);
        [EntryValue] on [Entry] => |_, from| entry_of(from);
    }
    scoped {
        // At inside Under, shared.
        link_paths [LinkPaths] on [Conn] needs [
            Under<RootMark, List![OwnKey<u32>, At<PathMark, OwnKey<u32>>, Ref<LinkValue>]>
        ];
        // At inside Under reading a component at the selected node.
        link_entries [LinkEntries] on [Conn] needs [
            Under<RootMark, List![OwnKey<u32>, Ref<LinkValue>, At<EntryValue, Ref<EntryValue>>]>
        ];
        // At inside Under next to an exclusive borrow.
        add_path_keys [AddPathKeys] on [Conn] needs [List![
            Mut<Report>,
            Under<RootMark, List![At<PathMark, OwnKey<u32>>, OwnKey<u32>, Mut<LinkValue>]>,
        ]];
        // Several exclusive borrows: the lend route's rows, the links below the
        // root (through the lend point's path), and the entries beside it.
        write_all [WriteAll] on [Link] needs [List![
            Mut<RootMark>,
            Mut<PathMark>,
            Mut<LinkNote>,
            Under<RootMark, List![OwnKey<u32>, Mut<LinkValue>]>,
            Under<RootMark, List![OwnKey<u32>, Mut<EntryValue>]>,
            At<PathMark, OwnKey<u32>>,
        ]];
        // A shared row of an At target beside the exclusive borrows.
        entry_beside [EntryBeside] on [Link] needs [List![
            Mut<LinkNote>,
            Under<RootMark, Mut<LinkValue>>,
            At<EntryValue, List![OwnKey<u32>, Ref<EntryValue>]>,
            At<RootMark, Ref<RootMark>>,
        ]];
        // The same route lent twice, with a row of the lend route on top.
        write_twice [WriteTwice] on [Path] needs [List![
            Mut<PathMark>,
            Under<RootMark, Mut<LinkValue>>,
            Under<RootMark, Ref<LinkNote>>,
        ]];
        // Addresses: of the lend point, of each member, and of an At target.
        addresses [Addresses] on [Link] needs [List![
            OwnAddress,
            Under<RootMark, List![OwnAddress<KeyAddress<Conn, Link>>, Ref<LinkValue>]>,
            At<PathMark, OwnAddress<KeyAddress<Conn, Path>>>,
        ]];
        // Addresses of members next to an exclusive borrow.
        addresses_mut [AddressesMut] on [Path] needs [List![
            Mut<PathMark>,
            OwnAddress,
            Under<PathMark, List![OwnAddress, Mut<LinkValue>]>,
        ]];
        // At targets that the needs read nothing from, or only the root row:
        // the selected node must still be live. Shared, from the lend point.
        entry_address [EntryAddress] on [Link] needs [List![
            Under<RootMark, Ref<LinkValue>>,
            At<EntryValue, OwnAddress<KeyAddress<Conn, Entry>>>,
        ]];
        entry_root [EntryRoot] on [Link] needs [List![
            Under<RootMark, Ref<LinkValue>>,
            At<EntryValue, Ref<RootMark>>,
        ]];
        // Shared, from each member.
        member_entry_address [MemberEntryAddress] on [Conn] needs [
            Under<RootMark, List![OwnKey<u32>, Ref<LinkValue>, At<EntryValue, OwnAddress<KeyAddress<Conn, Entry>>>]>
        ];
        member_entry_root [MemberEntryRoot] on [Conn] needs [
            Under<RootMark, List![OwnKey<u32>, Ref<LinkValue>, At<EntryValue, Ref<RootMark>>]>
        ];
        // Exclusive, from the lend point.
        write_entry_address [WriteEntryAddress] on [Link] needs [List![
            Mut<LinkNote>,
            Under<RootMark, Mut<LinkValue>>,
            At<EntryValue, OwnAddress<KeyAddress<Conn, Entry>>>,
        ]];
        write_entry_root [WriteEntryRoot] on [Link] needs [List![
            Mut<LinkNote>,
            Under<RootMark, Mut<LinkValue>>,
            At<EntryValue, Ref<RootMark>>,
        ]];
        // Exclusive, from each member.
        write_member_entry_address [WriteMemberEntryAddress] on [Conn] needs [List![
            Mut<Report>,
            Under<RootMark, List![At<EntryValue, OwnAddress<KeyAddress<Conn, Entry>>>, Mut<LinkValue>]>,
        ]];
    }
}

fn new_driver() -> Driver<Q> {
    Driver::<Q>::new(StillClock, (), list![()], ())
}

fn path_at(key: u32) -> KeyAddress<Conn, Path> {
    KeyAddress::<Conn, Conn>::child::<Path, _>(key)
}

fn link_at(path: u32, key: u32) -> KeyAddress<Conn, Link> {
    KeyAddress::below::<Path, _, Link>(path, KeyAddress::<Path, Path>::child::<Link, _>(key))
}

fn entry_at(key: u32) -> KeyAddress<Conn, Entry> {
    KeyAddress::<Conn, Conn>::child::<Entry, _>(key)
}

/// Paths 1 and 2; links 7 (value 2) and 8 (value 4) under path 1, link 9
/// (value 5) under path 2; entries under the keys in `entries`.
fn tree(entries: &[u32]) -> Driver<Q> {
    let mut driver = new_driver();
    assert_eq!(
        driver.operate(&KeyAddress::here(), |view| {
            view.requests
                .push(NodeRequest::new(KeyAddress::here(), AddUnderConn::Path(1)));
            view.requests
                .push(NodeRequest::new(KeyAddress::here(), AddUnderConn::Path(2)));
            for &key in entries {
                view.requests.push(NodeRequest::new(
                    KeyAddress::here(),
                    AddUnderConn::Entry(key, key * 100),
                ));
            }
        }),
        Ok(Some(()))
    );
    for (path, links) in [(1, &[(8, 4), (7, 2)][..]), (2, &[(9, 5)][..])] {
        assert_eq!(
            driver.operate(&path_at(path), |view| {
                for &link in links {
                    view.requests.push(NodeRequest::new(path_at(path), link));
                }
            }),
            Ok(Some(()))
        );
    }
    driver
}

fn link_value(driver: &mut Driver<Q>, path: u32, key: u32) -> u32 {
    driver
        .operate(&link_at(path, key), |view| {
            ViewField::<LinkValue>::field(&view).0
        })
        .unwrap()
        .unwrap()
}
