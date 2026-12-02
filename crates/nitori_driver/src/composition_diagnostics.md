
## Automatic lending diagnostics

A reaction that needs `Ref<Meter>` cannot be composed when neither its node
nor an ancestor provides a `Meter`.

```compile_fail
#![feature(impl_trait_in_assoc_type)]
use nitori_driver::{
    component::Part,
    composition, export_needs,
    id::Numbered,
    need::{Pos, Ref, View},
    nitori_hetero::List,
    part,
    react::{NodeStarted, Reaction},
    structure::NodeKind,
};


#[derive(Numbered)]
struct Root;
impl NodeKind for Root {
    type Children = List![];
}

struct Meter;
struct Report;

#[export_needs]
impl Reaction<NodeStarted<Root>> for Report {
    type Needs =
        Ref<Meter>;

    fn run<P: Pos>(_: View<'_, Self::Needs, P>, _: ()) {}
}

#[derive(Numbered)]
struct Reports;
part! {
    impl<L> Part<L> for Reports {
        type Args = ();
        components [];
        reactions [Root: [NodeStarted<Root> => Report]];
    }
}

struct Layout;
composition! {
    impl for Layout: Root, nitori_driver::__private::calls::StillClock, ();
    parts [Reports];
    views { RootView for Root; }
}
```

When different parts provide `Meter` at the child and its parent,
`Ref<Meter>` is ambiguous at the child. Use `FromPart<P, Ref<Meter>>`
to select the part that provides the component.

```compile_fail
#![feature(impl_trait_in_assoc_type)]
use nitori_driver::{
    component::{ArgsOf, Build, Component, Part, PartList},
    composition, export_needs,
    id::Numbered,
    need::{Pos, Ref, View},
    nitori_hetero::List,
    part,
    react::{NodeStarted, Reaction},
    structure::{NodeKind, SlotVec},
};


#[derive(Numbered)]
struct Root;
impl NodeKind for Root {
    type Children = List![SlotVec<u32, Leaf>];
}
#[derive(Numbered)]
struct Leaf;
impl NodeKind for Leaf {
    type Children = List![];
}

#[derive(Numbered)]
struct Meter;

#[export_needs]
impl<O, L, K> Build<O, L, K> for Meter
where
    O: Part<L, Args = ()>,
    L: PartList<L>,
    K: NodeKind<Start = ()>,
{
    fn build<P: Pos>(_: &mut (), _: &(), _: &ArgsOf<L>, _: View<'_, Self::BuildNeeds, P>) -> Self {
        Self
    }
}

#[export_needs]
impl<O: Part<L>, L: PartList<L>, K: NodeKind> Component<O, L, K> for Meter {}

struct Report;

#[export_needs]
impl Reaction<NodeStarted<Leaf>> for Report {
    type Needs =
        Ref<Meter>;

    fn run<P: Pos>(_: View<'_, Self::Needs, P>, _: ()) {}
}

#[derive(Numbered)]
struct ParentMeters;
part! {
    impl<L> Part<L> for ParentMeters {
        type Args = ();
        components [Root: [Meter]];
    }
}

#[derive(Numbered)]
struct ChildMeters;
part! {
    impl<L> Part<L> for ChildMeters {
        type Args = ();
        components [Leaf: [Meter]];
        reactions [Leaf: [NodeStarted<Leaf> => Report]];
    }
}

struct Layout;
composition! {
    impl for Layout: Root, nitori_driver::__private::calls::StillClock, ();
    parts [ParentMeters, ChildMeters];
    views {
        RootView for Root;
        LeafView for Leaf under Root key u32;
    }
}
```

Automatic matching uses the registered spelling of the component type.
Rust resolves `MeterAlias` to `Meter`, but the composition requires
`Ref<Meter>` because the part registered `Meter`.

```compile_fail
#![feature(impl_trait_in_assoc_type)]
use nitori_driver::{
    component::{ArgsOf, Build, Component, Part, PartList},
    composition, export_needs,
    id::Numbered,
    need::{Pos, Ref, View},
    nitori_hetero::List,
    part,
    react::{NodeStarted, Reaction},
    structure::NodeKind,
};


#[derive(Numbered)]
struct Root;
impl NodeKind for Root {
    type Children = List![];
}

#[derive(Numbered)]
struct Meter;
type MeterAlias = Meter;

#[export_needs]
impl<L: PartList<L>> Build<Meters, L, Root> for Meter {
    fn build<P: Pos>(_: &mut (), _: &(), _: &ArgsOf<L>, _: View<'_, Self::BuildNeeds, P>) -> Self {
        Self
    }
}

#[export_needs]
impl<L: PartList<L>> Component<Meters, L, Root> for Meter {}

struct Report;

#[export_needs]
impl Reaction<NodeStarted<Root>> for Report {
    type Needs =
        Ref<MeterAlias>;

    fn run<P: Pos>(_: View<'_, Self::Needs, P>, _: ()) {}
}

#[derive(Numbered)]
struct Meters;
part! {
    impl<L> Part<L> for Meters {
        type Args = ();
        components [Root: [Meter]];
        reactions [Root: [NodeStarted<Root> => Report]];
    }
}

struct Layout;
composition! {
    impl for Layout: Root, nitori_driver::__private::calls::StillClock, ();
    parts [Meters];
    views { RootView for Root; }
}
```

A named type can implement `Need` directly. Its view is defined by its
implementation, so lending it requires an explicit plan.

```compile_fail
#![feature(impl_trait_in_assoc_type)]
use nitori_driver::{
    component::Part,
    composition, export_needs,
    id::Numbered,
    need::{Need, Pos, View},
    nitori_hetero::List,
    part,
    react::{NodeStarted, Reaction},
    structure::NodeKind,
};


#[derive(Numbered)]
struct Root;
impl NodeKind for Root {
    type Children = List![];
}

struct ReportInput;
impl Need for ReportInput {
    type View<'a, P: Pos> = ();
}

struct Report;

#[export_needs]
impl Reaction<NodeStarted<Root>> for Report {
    type Needs =
        ReportInput;

    fn run<P: Pos>(_: View<'_, Self::Needs, P>, _: ()) {}
}

#[derive(Numbered)]
struct Reports;
part! {
    impl<L> Part<L> for Reports {
        type Args = ();
        components [];
        reactions [Root: [NodeStarted<Root> => Report]];
    }
}

struct Layout;
composition! {
    impl for Layout: Root, nitori_driver::__private::calls::StillClock, ();
    parts [Reports];
    views { RootView for Root; }
}
```
