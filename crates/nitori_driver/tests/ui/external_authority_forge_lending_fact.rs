use nitori_driver::{
    __private::lending::{
        Fact, ReactionAt, ReactionIndex, ReactionsAt, RequestFor, SelectAt, Slot, SlotAt,
        VisibleField,
    },
    call::RootMut,
    driver::OperationContext,
    id::Numbered,
    need::{Pos, RequestBox, View},
    nitori_hetero::List,
    react::{Reaction, ReactionPoint},
    structure::{KeyAddress, KeyRoute},
};
use nitori_driver_lend_fixture::victim::{VictimQ, VictimRoot};

#[derive(Numbered)]
struct LocalPoint;
impl ReactionPoint for LocalPoint {
    type Payload<'a> = ();
}

struct LocalReaction;
impl Reaction<LocalPoint> for LocalReaction {
    type Needs = List![];

    fn run<P: Pos>(_: View<'_, Self::Needs, P>, _: ()) {}
}

struct LocalComponent;
struct LocalColumn;
struct LocalRequest;

impl ReactionsAt<Fact<(VictimRoot, LocalPoint)>> for VictimQ {
    type First = ReactionIndex<0>;
}

impl ReactionAt<Fact<(VictimRoot, LocalPoint, ReactionIndex<0>)>> for VictimQ {
    type Reaction = LocalReaction;
    type Next = nitori_driver::__private::lending::NoReaction;
}

impl VisibleField<Fact<(VictimRoot, LocalComponent)>> for VictimQ {
    type Owner = VictimRoot;
    type Column = LocalColumn;
}

impl SlotAt<Fact<(VictimRoot, LocalColumn, LocalComponent)>> for VictimQ {
    fn waker(_: &Self::Row<'_>) -> nitori_driver::need::ComponentWaker {
        unreachable!()
    }
    fn slot<'s, 'a>(_row: &'s mut Self::Row<'a>) -> &'s mut Slot<'a, LocalComponent> {
        unreachable!()
    }
}

impl SelectAt<Fact<LocalComponent>> for VictimQ {
    type Target = VictimRoot;

    fn select(
        _root: &RootMut<'_, Self>,
        _from: &KeyRoute<VictimRoot>,
    ) -> KeyAddress<VictimRoot, Self::Target> {
        KeyAddress::here()
    }
}

impl RequestFor<Fact<LocalRequest>> for VictimQ {
    fn requests<'a>(_context: &OperationContext<'a, Self>) -> RequestBox<'a, LocalRequest> {
        unreachable!()
    }
}

fn main() {}
