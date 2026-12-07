#![feature(impl_trait_in_assoc_type)]
#![allow(dead_code, unused_imports, reason = "the diagnostic stops expansion before the needs are used")]

include!("support/route_forms.rs");

route_forms! {
    run [Run] on [Conn] needs [List![Mut<Report>, Under<RootMark, List![Ref<LinkValue>, Under<LinkValue, List![OwnAddress, Mut<TailValue>]>]>]];
}

fn main() {}
