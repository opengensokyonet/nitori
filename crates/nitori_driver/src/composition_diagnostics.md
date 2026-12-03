
## View order

Place each child's whole subtree before the next child in
`NodeKind::Children`. Here the expected order is
`Root`, `Established`, `Path`, `Link`.

```compile_fail
#![feature(impl_trait_in_assoc_type)]
use nitori_driver::{
    composition,
    id::Numbered,
    nitori_hetero::List,
    structure::{AtMostOne, NodeKind},
};

#[derive(Numbered)]
struct Root;
type RootChildren = List![AtMostOne<Established>, AtMostOne<Path>];
impl NodeKind for Root {
    type Children = RootChildren;
}

#[derive(Numbered)]
struct Established;
impl NodeKind for Established {
    type Children = List![];
}

#[derive(Numbered)]
struct Path;
impl NodeKind for Path {
    type Children = List![AtMostOne<Link>];
}

#[derive(Numbered)]
struct Link;
impl NodeKind for Link {
    type Children = List![];
}

struct Layout;
composition! {
    impl for Layout: Root, nitori_driver::__private::calls::StillClock, ();
    parts [];
    views {
        RootView for Root;
        PathView for Path under Root;
        LinkView for Link under Path;
        EstablishedView for Established under Root;
    }
}
```

## One exported declaration per receiver type head and role

These two reaction impls would both export the same callback for `Notify`.
Put the point in the receiver type, for example `Notify<P>` with one generic
impl, or use separate receiver types for the two reactions.

```compile_fail
use nitori_driver::{
    export_needs,
    id::Numbered,
    need::{Pos, View},
    nitori_hetero::List,
    react::{NodeEnding, NodeStarted, Reaction},
    structure::NodeKind,
};

#[derive(Numbered)]
struct Root;
impl NodeKind for Root {
    type Children = List![];
}

struct Notify;

#[export_needs]
impl Reaction<NodeStarted<Root>> for Notify {
    type Needs = List![];
    fn run<P: Pos>(_: View<'_, Self::Needs, P>, _: ()) {}
}

#[export_needs]
impl Reaction<NodeEnding<Root>> for Notify {
    type Needs = List![];
    fn run<P: Pos>(_: View<'_, Self::Needs, P>, _: ()) {}
}
```

## Automatic lending diagnostics

The composition collects needs declarations in batches, so when several
errors are present, it can report them in a different order than it would
with individual callbacks. After you fix a reported error, recompiling still
reports the remaining errors.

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

For `Mut`, `Ref`, `WakerOf` and the anchors of `Under` and `EachChild`,
the composition first looks for the registered spelling after type
substitution. If there is no exact match on the visible chain, it can use
a unique registration with the same last path segment, ignoring the path
prefix and generic arguments during lookup. The generated check takes the
component type from the declared needs and requires exact type equality.
A mismatch gives a Rust type error at the need, even if the registered type
can dereference to the requested type. With several same-name candidates,
the composition lists the registered spellings. If the selected registration
overlaps another borrow, the error identifies the match by type name.

Selecting an `Under` member kind, an `EachChild` child kind, or an `At`
selector uses the declared spelling. A differently named alias such as
`MeterAlias` also fails to match a registration for `Meter`.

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

Automatic matching uses the need written in the declaration. A named
alias such as `ReportInput` below must be written out in the needs.

```compile_fail
#![feature(impl_trait_in_assoc_type)]
use nitori_driver::{
    component::Part,
    composition, export_needs,
    id::Numbered,
    need::{Pos, View},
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

type ReportInput = List![];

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

Separate short-loan branches may borrow the same state. Two exclusive
borrows within one branch still overlap.

```compile_fail
#![feature(impl_trait_in_assoc_type)]
use nitori_driver::{
    component::{ArgsOf, Build, Component, Part, PartList},
    composition, export_needs,
    id::Numbered,
    need::{Mut, Pos, SequentialNeeds, View},
    nitori_hetero::List,
    part,
    structure::NodeKind,
};

#[derive(Numbered)]
struct Root;
impl NodeKind for Root { type Children = List![]; }

#[derive(Numbered)]
struct Fields;
part! {
    impl<L> Part<L> for Fields {
        type Args = ();
        components [Root: [State]];
    }
}
#[derive(Numbered)]
struct State;
#[export_needs]
impl<L: PartList<L>> Build<Fields, L, Root> for State {
    fn build<P: Pos>(_: &mut (), _: &(), _: &ArgsOf<L>, _: View<'_, Self::BuildNeeds, P>) -> Self {
        Self
    }
}
#[export_needs]
impl<L: PartList<L>> Component<Fields, L, Root> for State {}

struct Q;
composition! {
    impl for Q: Root, nitori_driver::__private::calls::StillClock, u8;
    parts [Fields];
    views { RootView for Root; }
    scoped {
        overlap [Overlap] on [Root] needs [SequentialNeeds<List![List![
            Mut<State>,
            Mut<State>,
        ]]>];
    }
}
```

A capability or contribution can declare its own `SequentialNeeds` with
`Fire` steps. Give `Cap<C>` or `PartNeeds<F, Q, O>` its own branch when its
view holds the tree for those steps. For example, use
`SequentialNeeds<List![Ref<State>, Cap<Update>]>` to release the shared
borrow before lending the capability. The same rule applies when the
capability's needs contain a contribution that borrows in steps.

```compile_fail
#![feature(impl_trait_in_assoc_type)]
#![allow(unused_imports, reason = "the diagnostic stops expansion before the needs are used")]

use nitori_driver::{
    __private::calls::StillClock,
    capability::Capability,
    component::Part,
    composition, export_needs,
    id::Numbered,
    need::{Cap, Fire, Pos, SequentialNeeds, View, Wakes},
    nitori_hetero::List,
    part,
    react::ReactionPoint,
    structure::NodeKind,
};

#[derive(Numbered)]
struct Root;
impl NodeKind for Root {
    type Children = List![];
}

#[derive(Numbered)]
struct Point;
impl ReactionPoint for Point {
    type Payload<'a> = ();
}

struct Short;
#[export_needs]
impl Capability for Short {
    type Needs = SequentialNeeds<List![Fire<Point>]>;
    type Object<'a, P: Pos> = View<'a, Self::Needs, P>;

    fn assemble<'a, P: Pos>(view: View<'a, Self::Needs, P>) -> Self::Object<'a, P> {
        view
    }
}

#[derive(Numbered)]
struct Owner;
part! {
    impl<L> Part<L> for Owner {
        type Args = ();
        components [];
    }
}

struct Q;
composition! {
    impl for Q: Root, StillClock, ();
    parts [Owner];
    views { RootView for Root; }
    scoped {
        [Bad] on [Root] needs [List![
            Wakes<()>,
            Cap<Short>,
        ]];
    }
}
```

## Taking multiple view fields

A generated view lends each requested component once when calling
`into_fields`.

```compile_fail
#![feature(impl_trait_in_assoc_type)]
use nitori_driver::{
    component::{ArgsOf, Build, Component, Part, PartList},
    composition, export_needs,
    id::Numbered,
    need::{Pos, View},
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
struct Meter;
#[export_needs]
impl<L: PartList<L>> Build<Fields, L, Root> for Meter {
    fn build<P: Pos>(_: &mut (), _: &(), _: &ArgsOf<L>, _: View<'_, Self::BuildNeeds, P>) -> Self {
        Self
    }
}
#[export_needs]
impl<L: PartList<L>> Component<Fields, L, Root> for Meter {}

#[derive(Numbered)]
struct Fields;
part! {
    impl<L> Part<L> for Fields {
        type Args = ();
        components [Root: [Meter]];
    }
}

struct Q;
composition! {
    impl for Q: Root, nitori_driver::__private::calls::StillClock, ();
    parts [Fields];
    views { RootView for Root; }
}

fn twice(view: RootView<'_>) {
    let _ = view.into_fields::<List![Meter, Meter]>();
}
```
