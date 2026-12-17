use nitori_driver::{
    driver::{AuthorizedNeed, PublicNeed},
    need::{Need, Pos},
};

struct FakeNeed;

impl Need for FakeNeed {
    type View<'t, P: Pos> = ();
}

impl AuthorizedNeed for FakeNeed {
    type Proof = ();

    fn authorize((): ()) {}
}

impl PublicNeed for FakeNeed {
    fn public_proof() -> Self::Proof {}
}

fn main() {}
