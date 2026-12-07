//! The generic route walker behind tree needs with an `Under`: every form the
//! composition macros hand to it, checked for the values borrowed, the nodes
//! written and the nodes left alone.
//!
//! The tree is a `Conn` root with `Path` children, `Link` and `Stamp`
//! children of paths, `Tail` children of links, and `Entry` children of the
//! root; an entry is kept under the key of the link it belongs to. The test modules share it through the crate root.
#![feature(impl_trait_in_assoc_type)]
#![allow(dead_code, reason = "the test exercises selected generated views")]

mod addresses;
mod at_holds_under;
mod at_in_under;
mod exclusive;
mod forks;
mod member_waker;
mod members;
mod missing_lend;
mod missing_target;
mod nested;
mod no_under;
mod owned_at_lend;
mod tails;
mod write_at;

use nitori_driver::{
    __private::calls::StillClock,
    capability::Capability,
    component::{ArgsOf, Build, Component, Part, PartList},
    composition,
    driver::{Driver, Edit, HandlerFor, ViewField, child_key_step},
    export_needs,
    id::Numbered,
    need::{
        At, Cap, Clock, Mut, OwnAddress, OwnKey, Pos, Ref, Requests, Under, View, WakerOf, Wakes,
    },
    nitori_hetero::{List, list, list_pat},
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
    type Children = List![SlotVec<u32, Link>, SlotVec<u32, Stamp>];
    type Request = AddUnderPath;
    type Handler = AddLink;
}

#[derive(Numbered)]
struct Link;
impl NodeKind for Link {
    type Children = List![SlotVec<u32, Tail>];
    type Request = (u32, u32);
    type Handler = AddTail;
    type Start = u32;
}

#[derive(Numbered)]
struct Stamp;
impl NodeKind for Stamp {
    type Children = List![];
    type Start = u32;
}

#[derive(Numbered)]
struct Tail;
impl NodeKind for Tail {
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

enum AddUnderPath {
    Link(u32, u32),
    Stamp(u32, u32),
}

struct AddLink;
#[export_needs]
impl HandleRequest<Path, ()> for AddLink {
    type Needs = List![];

    fn handle<P: HandlerFor<Path, Self, ()>>(mut edit: Edit<'_, Path, P>, add: AddUnderPath) {
        match add {
            AddUnderPath::Link(key, value) => edit.add::<Link, _>(key, value).unwrap(),
            AddUnderPath::Stamp(key, value) => edit.add::<Stamp, _>(key, value).unwrap(),
        }
    }

    fn undelivered<R: NodeKind>(_: NodeRequest<R, Path>, _: UndeliveredReason) {}
}

struct AddTail;
#[export_needs]
impl HandleRequest<Link, ()> for AddTail {
    type Needs = List![];

    fn handle<P: HandlerFor<Link, Self, ()>>(
        mut edit: Edit<'_, Link, P>,
        (key, value): (u32, u32),
    ) {
        edit.add::<Tail, _>(key, value).unwrap();
    }

    fn undelivered<R: NodeKind>(_: NodeRequest<R, Link>, _: UndeliveredReason) {}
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
field!(LinkTag on Link, u32, |value: &mut u32| *value + 100);
field!(StampValue on Stamp, u32, |value: &mut u32| *value);
field!(TailValue on Tail, u32, |value: &mut u32| *value);
field!(TailNote on Tail, u32, |value: &mut u32| *value * 10);
field!(EntryValue on Entry, u32, |value: &mut u32| *value);

#[derive(Numbered)]
struct Fields;
part! {
    impl<L> Part<L> for Fields {
        type Args = ();
        components [
            Conn: [RootMark, Report],
            Path: [PathMark],
            Link: [LinkValue, LinkNote, LinkTag],
            Stamp: [StampValue],
            Tail: [TailValue, TailNote],
            Entry: [EntryValue],
        ];
    }
}

/// A capability over one member's value and note, read-only.
struct ReadBoth;
struct BothRead<'a>(&'a LinkValue, &'a LinkNote);

#[export_needs]
impl Capability for ReadBoth {
    type Needs = List![Ref<LinkValue>, Ref<LinkNote>];
    type Object<'a, P: Pos> = BothRead<'a>;

    fn assemble<'a, P: Pos>(list_pat![value, note]: View<'a, Self::Needs, P>) -> BothRead<'a> {
        BothRead(value, note)
    }
}

/// A capability over one member that writes its value.
struct Bump;
struct Bumper<'a>(&'a mut LinkValue, &'a LinkNote);

#[export_needs]
impl Capability for Bump {
    type Needs = List![Mut<LinkValue>, Ref<LinkNote>];
    type Object<'a, P: Pos> = Bumper<'a>;

    fn assemble<'a, P: Pos>(list_pat![value, note]: View<'a, Self::Needs, P>) -> Bumper<'a> {
        Bumper(value, note)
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

/// A capability over the root's mark and one member's value, which it writes.
struct BumpRoot;
struct RootBumper<'a>(&'a RootMark, &'a mut LinkValue);

#[export_needs]
impl Capability for BumpRoot {
    type Needs = List![Ref<RootMark>, Mut<LinkValue>];
    type Object<'a, P: Pos> = RootBumper<'a>;

    fn assemble<'a, P: Pos>(list_pat![root, value]: View<'a, Self::Needs, P>) -> RootBumper<'a> {
        RootBumper(root, value)
    }
}

/// The tail of the member link that a plan below picks: the second tail of
/// link 7, the tail of link 8, and tail 5 of every other link.
fn tail_of(from: &KeyRoute<Conn>) -> KeyAddress<Conn, Tail> {
    let path = child_key_step::<Conn, Path, _>(from).expect("the member is below a path");
    let link = child_key_step::<Path, Link, _>(path.below).expect("the member is a link");
    let key = match *link.key {
        7 => 2,
        8 => 3,
        _ => 5,
    };
    tail_at(*path.key, *link.key, key)
}

/// The tail that a plan picks for the other of links 7 and 8, which is
/// outside the member.
fn tail_outside(from: &KeyRoute<Conn>) -> KeyAddress<Conn, Tail> {
    let path = child_key_step::<Conn, Path, _>(from).expect("the member is below a path");
    let link = child_key_step::<Path, Link, _>(path.below).expect("the member is a link");
    match *link.key {
        7 => tail_at(*path.key, 8, 3),
        8 => tail_at(*path.key, 7, 2),
        _ => tail_at(*path.key, *link.key, 5),
    }
}

/// The link that contains the lend point (or is it).
fn link_of(from: &KeyRoute<Conn>) -> KeyAddress<Conn, Link> {
    let path = child_key_step::<Conn, Path, _>(from).expect("the lend point is below a path");
    let link = child_key_step::<Path, Link, _>(path.below).expect("the lend point is a link");
    link_at(*path.key, *link.key)
}

/// The link beside the lend point's link in its path, whose key differs
/// from it by the bits of 15.
fn other_link_of(from: &KeyRoute<Conn>) -> KeyAddress<Conn, Link> {
    let path = child_key_step::<Conn, Path, _>(from).expect("the lend point is below a path");
    let link = child_key_step::<Path, Link, _>(path.below).expect("the lend point is a link");
    link_at(*path.key, *link.key ^ 15)
}

struct Q;
composition! {
    impl for Q: Conn, StillClock, ();
    parts [Fields];
    views {
        ConnView for Conn;
        PathView for Path under Conn key u32;
        LinkView for Link under Path key u32;
        TailView for Tail under Link key u32;
        StampView for Stamp under Path key u32;
        EntryView for Entry under Conn key u32;
    }
    handlers [Conn: AddConnChild, Path: AddLink, Link: AddTail];
    locators {
        [RootMark] on [Conn] => |_, _| KeyAddress::here();
        [PathMark] on [Path] => |_, from| path_of(from);
        [EntryValue] on [Entry] => |_, from| entry_of(from);
        [LinkValue] on [Link] => |_, from| link_of(from);
        [LinkTag] on [Link] => |_, from| other_link_of(from);
        [TailValue] on [Tail] => |_, from| tail_of(from);
        [TailNote] on [Tail] => |_, from| tail_outside(from);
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
        // Contexts and capabilities in the member values.
        member_context [MemberContext] on [Conn] needs [
            Under<RootMark, List![OwnKey<u32>, Clock<StillClock>, Wakes<()>, Ref<LinkValue>]>
        ];
        member_cap [MemberCap] on [Conn] needs [
            Under<RootMark, List![Ref<LinkTag>, Cap<ReadBoth>]>
        ];
        write_member_cap [WriteMemberCap] on [Conn] needs [List![
            Mut<Report>,
            Under<RootMark, List![OwnKey<u32>, Ref<LinkTag>, Cap<Bump>]>,
        ]];
        write_member_context [WriteMemberContext] on [Path] needs [List![
            Mut<PathMark>,
            Under<RootMark, List![Clock<StillClock>, Mut<LinkValue>]>,
        ]];
        // The key of an anchor that is its own member.
        anchor_key [AnchorKey] on [Link] needs [
            Under<PathMark, List![OwnKey<u32>, Ref<PathMark>]>
        ];
        write_anchor_key [WriteAnchorKey] on [Link] needs [List![
            Mut<LinkNote>,
            Under<PathMark, List![OwnKey<u32>, Mut<PathMark>]>,
        ]];
        // An Under anchored at the enclosing member itself.
        degenerate_under [DegenerateUnder] on [Link] needs [List![
            Mut<Report>,
            Under<RootMark, List![OwnKey<u32>, Under<PathMark, Mut<PathMark>>]>,
        ]];
        // Three Unders deep: the third is anchored at the second's anchor.
        three_deep [ThreeDeep] on [Conn] needs [
            Under<RootMark, Under<PathMark, List![Ref<LinkNote>, Under<PathMark, Ref<TailValue>>]>>
        ];
        // An Under in an At, shared.
        at_under [AtUnder] on [Link] needs [
            At<PathMark, Under<PathMark, List![OwnKey<u32>, Ref<LinkValue>]>>
        ];
        // A nested Under anchored above the anchor of the Under that holds it.
        nested_above_anchor [NestedAboveAnchor] on [Link] needs [
            Under<PathMark, List![OwnKey<u32>, Ref<LinkNote>, Under<RootMark, List![OwnKey<u32>, Ref<PathMark>]>]>
        ];
        // Wakers of the members of an exclusive Under, and of the lend point.
        write_member_waker [WriteMemberWaker] on [Link] needs [List![
            Mut<Report>,
            Under<RootMark, List![OwnKey<u32>, WakerOf<LinkNote>, Mut<LinkValue>]>,
        ]];
        own_waker [OwnWaker] on [Link] needs [WakerOf<LinkNote>];
        // An Under in the value of an Under member.
        nested_links [NestedLinks] on [Conn] needs [
            Under<RootMark, List![OwnKey<u32>, Under<PathMark, List![OwnKey<u32>, Ref<LinkValue>]>]>
        ];
        // The nested Under takes the enclosing member as its lend point.
        nested_above [NestedAbove] on [Conn] needs [
            Under<RootMark, List![OwnKey<u32>, Ref<PathMark>, Under<RootMark, Ref<LinkValue>>]>
        ];
        nested_above_mut [NestedAboveMut] on [Conn] needs [
            Under<RootMark, List![OwnKey<u32>, Mut<PathMark>, Under<RootMark, Ref<LinkValue>>]>
        ];
        write_nested_above [WriteNestedAbove] on [Link] needs [List![
            Mut<Report>,
            Under<RootMark, List![Mut<PathMark>, Under<RootMark, List![OwnKey<u32>, Ref<LinkValue>]>]>,
        ]];
        write_nested [WriteNested] on [Link] needs [List![
            Mut<LinkNote>,
            Under<RootMark, List![OwnKey<u32>, Under<LinkValue, Mut<TailValue>>]>,
        ]];
        // A walk whose member is the anchor of another Under.
        write_tails [WriteTails] on [Link] needs [List![
            Mut<PathMark>,
            Mut<LinkNote>,
            Under<RootMark, Mut<LinkValue>>,
            Under<LinkValue, List![OwnKey<u32>, Mut<TailValue>]>,
        ]];
        write_deep_tails [WriteDeepTails] on [Tail] needs [List![
            Mut<TailNote>,
            Mut<LinkNote>,
            Under<RootMark, Mut<LinkValue>>,
            Under<LinkValue, Mut<TailValue>>,
        ]];
        // The same route lent three times.
        write_thrice [WriteThrice] on [Path] needs [List![
            Mut<PathMark>,
            Under<RootMark, Mut<LinkValue>>,
            Under<RootMark, Mut<LinkNote>>,
            Under<RootMark, Ref<LinkTag>>,
        ]];
        // Addresses of members next to an exclusive borrow.
        addresses_mut [AddressesMut] on [Path] needs [List![
            Mut<PathMark>,
            OwnAddress,
            Under<PathMark, List![OwnAddress, Mut<LinkValue>]>,
        ]];
        // Routes that share their first edge and part below it: a member
        // and the members below it; the nodes beside the lend route.
        fork_member_and_below [ForkMemberAndBelow] on [Conn] needs [List![
            Under<RootMark, List![OwnKey<u32>, Mut<PathMark>]>,
            Under<RootMark, List![OwnKey<u32>, Mut<LinkValue>]>,
        ]];
        fork_on_route [ForkOnRoute] on [Link] needs [List![
            Mut<LinkNote>,
            Mut<PathMark>,
            Under<RootMark, List![OwnKey<u32>, Mut<LinkValue>]>,
            Under<RootMark, List![OwnKey<u32>, Mut<StampValue>]>,
        ]];
        fork_link_and_tail [ForkLinkAndTail] on [Link] needs [List![
            Mut<LinkNote>,
            Under<RootMark, List![OwnKey<u32>, Mut<LinkValue>]>,
            Under<RootMark, List![OwnKey<u32>, Mut<TailValue>]>,
        ]];
        fork_shared [ForkShared] on [Conn] needs [List![
            Under<RootMark, List![OwnKey<u32>, Ref<PathMark>]>,
            Under<RootMark, List![OwnKey<u32>, Ref<LinkValue>]>,
            Under<RootMark, List![OwnKey<u32>, Ref<StampValue>]>,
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
        // Plans without an Under: shared.
        no_under_shared [NoUnderShared] on [Link] needs [List![
            OwnKey<u32>,
            Ref<LinkValue>,
            OwnAddress,
            At<PathMark, List![OwnKey<u32>, Ref<PathMark>, OwnAddress<KeyAddress<Conn, Path>>]>,
            At<EntryValue, List![Ref<EntryValue>, Ref<RootMark>]>,
        ]];
        no_under_other [NoUnderOther] on [Link] needs [
            At<LinkTag, List![OwnKey<u32>, Ref<LinkValue>, Ref<PathMark>]>
        ];
        no_under_cap [NoUnderCap] on [Link] needs [List![
            Cap<ReadBoth>,
            Clock<StillClock>,
            Wakes<()>,
            Requests<NodeRequest<Conn, Conn>>,
        ]];
        // Plans without an Under: exclusive rows of the lend point's route.
        no_under_mut [NoUnderMut] on [Link] needs [List![
            Mut<RootMark>,
            Ref<PathMark>,
            Mut<LinkNote>,
            OwnKey<u32>,
            OwnAddress,
        ]];
        // An exclusive borrow of the root through an At.
        at_root_mut [AtRootMut] on [Link] needs [List![
            Mut<LinkNote>,
            At<RootMark, Mut<RootMark>>,
        ]];
        // Exclusive borrows through an At that selects another node.
        at_entry_mut [AtEntryMut] on [Link] needs [
            At<EntryValue, List![OwnKey<u32>, Mut<EntryValue>, Ref<RootMark>]>
        ];
        at_other_link_mut [AtOtherLinkMut] on [Link] needs [
            At<LinkTag, List![Mut<LinkValue>, Ref<PathMark>, OwnKey<u32>, OwnAddress<KeyAddress<Conn, Link>>]>
        ];
        at_own_link_mut [AtOwnLinkMut] on [Link] needs [
            At<LinkValue, List![Mut<LinkValue>, Mut<LinkNote>, OwnKey<u32>]>
        ];
        // An exclusive At next to other rows of the lend point's route.
        at_mut_beside [AtMutBeside] on [Link] needs [List![
            Mut<LinkNote>,
            At<EntryValue, Mut<EntryValue>>,
        ]];
        // Owned values of the lend point (or of its ancestors) next to an
        // exclusive At whose target takes the descent.
        at_own_key_mut [AtOwnKeyMut] on [Link] needs [List![
            OwnKey<u32>,
            At<EntryValue, Mut<EntryValue>>,
        ]];
        waker_at_path [WakerAtPath] on [Link] needs [List![
            WakerOf<PathMark>,
            At<PathMark, Mut<PathMark>>,
        ]];
        own_many_mut [OwnManyMut] on [Link] needs [List![
            OwnKey<u32>,
            OwnAddress,
            WakerOf<LinkNote>,
            WakerOf<PathMark>,
            Mut<LinkNote>,
        ]];
        at_mut_then_under [AtMutThenUnder] on [Link] needs [List![
            At<EntryValue, Mut<EntryValue>>,
            Under<RootMark, Ref<LinkValue>>,
        ]];
        under_then_at_mut [UnderThenAtMut] on [Link] needs [List![
            Under<RootMark, Ref<LinkValue>>,
            At<EntryValue, Mut<EntryValue>>,
        ]];
        // An At in an Under member that writes the member.
        write_at_member [WriteAtMember] on [Conn] needs [
            Under<RootMark, At<LinkValue, Cap<BumpRoot>>>
        ];
        write_at_member_owned [WriteAtMemberOwned] on [Conn] needs [List![
            Mut<Report>,
            Under<RootMark, List![
                Ref<LinkTag>,
                At<LinkValue, List![
                    OwnKey<u32>,
                    OwnAddress<KeyAddress<Conn, Link>>,
                    Mut<LinkValue>,
                    Ref<LinkNote>,
                    Ref<RootMark>,
                ]>,
            ]>,
        ]];
        // An At below the member that writes the target.
        write_tail_at_member [WriteTailAtMember] on [Conn] needs [List![
            Mut<Report>,
            Under<RootMark, List![
                OwnKey<u32>,
                Ref<LinkTag>,
                At<TailValue, List![OwnKey<u32>, Mut<TailValue>, Ref<LinkValue>, Ref<RootMark>]>,
            ]>,
        ]];
        write_tail_outside_member [WriteTailOutsideMember] on [Conn] needs [
            Under<RootMark, At<TailNote, Mut<TailNote>>>
        ];
        write_at_other_member [WriteAtOtherMember] on [Conn] needs [
            Under<RootMark, At<LinkTag, Mut<LinkValue>>>
        ];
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
                    view.requests.push(NodeRequest::new(
                        path_at(path),
                        AddUnderPath::Link(link.0, link.1),
                    ));
                }
            }),
            Ok(Some(()))
        );
    }
    driver
}

/// Tails under links: (7: keys 1, 2 with values 10, 20), (8: key 3, 30).
fn tree_with_tails(entries: &[u32]) -> Driver<Q> {
    let mut driver = tree(entries);
    for (path, link, tails) in [(1, 7, &[(1, 10), (2, 20)][..]), (1, 8, &[(3, 30)][..])] {
        assert_eq!(
            driver.operate(&link_at(path, link), |view| {
                for &tail in tails {
                    view.requests
                        .push(NodeRequest::new(link_at(path, link), tail));
                }
            }),
            Ok(Some(()))
        );
    }
    driver
}

fn tail_at(path: u32, link: u32, key: u32) -> KeyAddress<Conn, Tail> {
    KeyAddress::below::<Path, _, Tail>(
        path,
        KeyAddress::<Path, Path>::below::<Link, _, Tail>(
            link,
            KeyAddress::<Link, Link>::child::<Tail, _>(key),
        ),
    )
}

/// Stamps under the paths: (1: keys 5, 6 with values 50, 60), (2: key 5,
/// value 500).
fn tree_with_stamps(entries: &[u32]) -> Driver<Q> {
    let mut driver = tree(entries);
    for (path, stamps) in [(1, &[(5, 50), (6, 60)][..]), (2, &[(5, 500)][..])] {
        assert_eq!(
            driver.operate(&path_at(path), |view| {
                for &(key, value) in stamps {
                    view.requests.push(NodeRequest::new(
                        path_at(path),
                        AddUnderPath::Stamp(key, value),
                    ));
                }
            }),
            Ok(Some(()))
        );
    }
    driver
}

fn stamp_at(path: u32, key: u32) -> KeyAddress<Conn, Stamp> {
    KeyAddress::below::<Path, _, Stamp>(path, KeyAddress::<Path, Path>::child::<Stamp, _>(key))
}

fn link_value(driver: &mut Driver<Q>, path: u32, key: u32) -> u32 {
    driver
        .operate(&link_at(path, key), |view| {
            ViewField::<LinkValue>::field(&view).0
        })
        .unwrap()
        .unwrap()
}
