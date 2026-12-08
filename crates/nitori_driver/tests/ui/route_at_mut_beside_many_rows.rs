#![feature(impl_trait_in_assoc_type)]
#![allow(dead_code, unused_imports, reason = "the diagnostic stops expansion before the needs are used")]

include!("support/route_forms.rs");

// Four rows conflict with the one exclusive `At`: one error, not four.
route_forms! {
    run [Run] on [Link] needs [
        List![
            At<EntryValue, Mut<EntryValue>>,
            Ref<LinkNote>,
            Ref<LinkValue>,
            Ref<LinkTag>,
            Ref<PathMark>
        ]
    ];
}

fn main() {}
