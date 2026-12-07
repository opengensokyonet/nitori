#![feature(impl_trait_in_assoc_type)]
#![allow(dead_code, unused_imports, reason = "the diagnostic stops expansion before the needs are used")]

include!("support/route_forms.rs");

route_forms! {
    run [Run] on [Conn] needs [Under<RootMark, Under<PathMark, List![Ref<LinkNote>, Under<PathMark, Ref<TailValue>>]>>];
}

fn main() {}
