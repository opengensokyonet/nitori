// The tree of the route-form diagnostics: a `Conn` root with `Path` and
// `Entry` children, `Link` and `Stamp` children of paths, and `Tail`
// children of links. Include this file, then write the needs of one
// operation with `route_forms!`.
use nitori_driver::{
    __private::calls::StillClock,
    component::{ArgsOf, Build, Component, Part, PartList},
    composition, export_needs,
    id::Numbered,
    need::{At, Mut, OwnAddress, OwnKey, Pos, Ref, Under, View, WakerOf},
    nitori_hetero::{List, list},
    part,
    structure::{KeyAddress, NodeKind, SlotVec},
};

#[derive(Numbered)]
struct Conn;
impl NodeKind for Conn {
    type Children = List![SlotVec<u32, Path>, SlotVec<u32, Entry>];
}

#[derive(Numbered)]
struct Path;
impl NodeKind for Path {
    type Children = List![SlotVec<u32, Link>, SlotVec<u32, Stamp>];
}

#[derive(Numbered)]
struct Link;
impl NodeKind for Link {
    type Children = List![SlotVec<u32, Tail>];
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

macro_rules! field {
    ($field:ident on $kind:ident, $start:ty) => {
        #[derive(Numbered)]
        struct $field(u32);

        #[export_needs]
        impl<L: PartList<L>> Build<Fields, L, $kind> for $field {
            fn build<P: Pos>(
                _: &mut $start,
                _: &(),
                _: &ArgsOf<L>,
                _: View<'_, Self::BuildNeeds, P>,
            ) -> Self {
                Self(0)
            }
        }

        #[export_needs]
        impl<L: PartList<L>> Component<Fields, L, $kind> for $field {}
    };
}

field!(RootMark on Conn, ());
field!(Report on Conn, ());
field!(PathMark on Path, ());
field!(LinkValue on Link, u32);
field!(LinkNote on Link, u32);
field!(LinkTag on Link, u32);
field!(StampValue on Stamp, u32);
field!(TailValue on Tail, u32);
field!(TailNote on Tail, u32);
field!(EntryValue on Entry, u32);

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

/// The composition of the tree, with the scoped needs written in the call.
macro_rules! route_forms {
    ($($scoped:tt)*) => {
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
            locators {
                [RootMark] on [Conn] => |_, _| KeyAddress::here();
                [PathMark] on [Path] => |_, _| unimplemented!();
                [EntryValue] on [Entry] => |_, _| unimplemented!();
                [LinkValue] on [Link] => |_, _| unimplemented!();
                [LinkTag] on [Link] => |_, _| unimplemented!();
                [TailValue] on [Tail] => |_, _| unimplemented!();
            }
            scoped { $($scoped)* }
        }
    };
}
