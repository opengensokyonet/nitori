#![feature(impl_trait_in_assoc_type)]
#![allow(dead_code, unused_imports, unused_macros, reason = "the diagnostic stops expansion before the needs are used")]

include!("support/route_forms.rs");

use nitori_driver::capability::{Contribute, Contribution, PartNeeds};

#[derive(Numbered)]
struct Family;

/// Reads a component of `Path`, an ancestor of the `Link` member.
struct ReadPathContribution;

#[export_needs]
impl Contribute<Family> for ReadPathContribution {
    type Needs = Ref<PathMark>;
}

#[derive(Numbered)]
struct Owner;
part! {
    impl<L> Part<L> for Owner {
        type Args = ();
        type Contributions = List![Contribution<Family, ReadPathContribution>];
        components [];
    }
}

struct Q;
composition! {
    impl for Q: Conn, StillClock, ();
    parts [Fields, Owner];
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
    }
    scoped {
        run [Run] on [Conn] needs [
            Under<RootMark, List![Ref<LinkValue>, PartNeeds<Family, Q, Owner>]>
        ];
    }
}

fn main() {}
