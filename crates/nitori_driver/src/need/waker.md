External [loans](crate::driver::Lend) can request this identity alongside a
mutable or shared reference to the same component. A waker alone is public.
Enqueuing it through [`Wakes`](crate::need::Wakes) still requires authority
when using [`lend_authorized`](crate::driver::Driver::lend_authorized).

A missing component has no identity on the path.

```compile_fail,E0277
#![feature(impl_trait_in_assoc_type)]
use nitori_driver::{clock::NoClock, composition, driver::Lend, id::Numbered,
    need::WakerOf, nitori_hetero::List, structure::NodeKind};
#[derive(Numbered)]
struct Root;
impl NodeKind for Root { type Children = List![]; }
struct Q;
composition! {
    impl for Q: Root, NoClock, ();
    parts [];
    views { RootView for Root; }
}
#[derive(Numbered)]
struct Missing;
fn require<T: Lend<Root, WakerOf<Missing>>>() {}
require::<Q>();
```

A registration on both the child and its parent is ambiguous at the child.

```compile_fail,E0277
#![feature(impl_trait_in_assoc_type)]
use nitori_driver::{
    clock::NoClock, component::{ArgsOf, Build, Component, Part, PartList},
    composition, driver::Lend, export_needs, id::Numbered,
    need::{Pos, View, WakerOf}, nitori_hetero::List, part,
    structure::{NodeKind, SlotVec},
};
#[derive(Numbered)]
struct Root;
impl NodeKind for Root { type Children = List![SlotVec<u32, Leaf>]; }
#[derive(Numbered)]
struct Leaf;
impl NodeKind for Leaf { type Children = List![]; }
#[derive(Numbered)]
struct Meter;
#[export_needs]
impl<O: Part<L>, L: PartList<L>, K: NodeKind> Build<O, L, K> for Meter {
    fn build<P: Pos>(_: &mut K::Start, _: &O::Args, _: &ArgsOf<L>,
                     _: View<'_, Self::BuildNeeds, P>) -> Self { Self }
}
#[export_needs]
impl<O: Part<L>, L: PartList<L>, K: NodeKind> Component<O, L, K> for Meter {}
#[derive(Numbered)]
struct Parent;
part! { impl<L> Part<L> for Parent { type Args = (); components [Root: [Meter]]; } }
#[derive(Numbered)]
struct Child;
part! { impl<L> Part<L> for Child { type Args = (); components [Leaf: [Meter]]; } }
struct Q;
composition! {
    impl for Q: Root, NoClock, ();
    parts [Parent, Child];
    views { RootView for Root; LeafView for Leaf under Root key u32; }
}
fn require<T: Lend<Leaf, WakerOf<Meter>>>() {}
require::<Q>();
```
