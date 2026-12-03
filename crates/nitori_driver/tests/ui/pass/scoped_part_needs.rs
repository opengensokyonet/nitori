#![feature(impl_trait_in_assoc_type)]
use nitori_driver::{
    __private::calls::StillClock,
    capability::{Contribute, Contribution, PartNeeds},
    call::BindLoan,
    component::Part,
    composition, export_needs,
    id::Numbered,
    nitori_hetero::List,
    part,
    structure::NodeKind,
};

#[derive(Numbered)]
struct Root;
impl NodeKind for Root {
    type Children = List![];
}

#[derive(Numbered)]
struct Family;
#[derive(Numbered)]
struct EmptyFamily;

struct ContributionImpl;
#[export_needs]
impl Contribute<Family> for ContributionImpl {
    type Needs = List![];
}

#[derive(Numbered)]
struct Owner;
part! {
    impl<L> Part<L> for Owner {
        type Args = ();
        type Contributions = List![Contribution<Family, ContributionImpl>];
        components [];
    }
}

struct Q;
composition! {
    impl for Q: Root, StillClock, u8;
    parts [Owner];
    views { RootView for Root; }
    scoped {
        [Read] on [Root] needs [PartNeeds<Family, Q, Owner>];
        [ReadMissing] on [Root] needs [PartNeeds<EmptyFamily, Q, Owner>];
    }
}

fn main() {
    fn bound<N: nitori_driver::need::Need, P: BindLoan<Q, Root, N>>() {}
    bound::<PartNeeds<Family, Q, Owner>, Read>();
    bound::<PartNeeds<EmptyFamily, Q, Owner>, ReadMissing>();
}
