#![feature(impl_trait_in_assoc_type)]
#![allow(unused_imports, reason = "the diagnostic stops expansion before the needs are used")]

include!("support/capability_same_name.rs");

use nitori_driver::{capability::Capability, need::{Cap, Mut}};

struct WriteMeter;

#[export_needs]
impl Capability for WriteMeter {
    type Needs =
        Mut<Meter<Second>>;
    type Object<'a, P: Pos> = View<'a, Self::Needs, P>;

    fn assemble<'a, P: Pos>(meter: View<'a, Self::Needs, P>) -> Self::Object<'a, P> {
        meter
    }
}

struct Q;
composition! {
    impl for Q: Root, StillClock, ();
    parts [Fields];
    views { RootView for Root; }
    scoped {
        [Wrong] on [Root] needs [Cap<WriteMeter>];
    }
}

fn main() {}
