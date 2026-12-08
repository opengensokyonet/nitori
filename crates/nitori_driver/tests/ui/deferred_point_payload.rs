use nitori_driver::{
    id::Numbered,
    react::{Deferred, ReactionPoint},
};

/// A deferred point carries no payload.
#[derive(Numbered)]
struct Sent;
impl ReactionPoint for Sent {
    type Payload<'a> = &'a u64;
    type Timing = Deferred;
}

fn main() {}
