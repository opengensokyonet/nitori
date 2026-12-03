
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

Two keyed `Under` needs can overlap even when their anchors differ. Here
the root's loan includes the leaves below the selected path, so both
needs select the same member kind.

```compile_fail
#![feature(impl_trait_in_assoc_type)]
use nitori_driver::{
    component::{ArgsOf, Build, Component, Part, PartList},
    composition, export_needs,
    id::Numbered,
    need::{Mut, Pos, Ref, Under, View},
    nitori_hetero::List,
    part,
    structure::{NodeKind, SlotVec},
};

#[derive(Numbered)]
struct Root;
impl NodeKind for Root {
    type Children = List![SlotVec<u32, Path>];
}
#[derive(Numbered)]
struct Path;
impl NodeKind for Path {
    type Children = List![SlotVec<u16, Leaf>];
}
#[derive(Numbered)]
struct Leaf;
impl NodeKind for Leaf {
    type Children = List![];
}

#[derive(Numbered)]
struct Fields;
part! {
    impl<L> Part<L> for Fields {
        type Args = ();
        components [Root: [RootAnchor], Path: [PathAnchor], Leaf: [Count, Limit]];
    }
}

macro_rules! field {
    ($component:ident on $kind:ident) => {
        #[derive(Numbered)]
        struct $component;

        #[export_needs]
        impl<L: PartList<L>> Build<Fields, L, $kind> for $component {
            fn build<P: Pos>(
                _: &mut (),
                _: &(),
                _: &ArgsOf<L>,
                _: View<'_, Self::BuildNeeds, P>,
            ) -> Self {
                Self
            }
        }

        #[export_needs]
        impl<L: PartList<L>> Component<Fields, L, $kind> for $component {}
    };
}
field!(RootAnchor on Root);
field!(PathAnchor on Path);
field!(Count on Leaf);
field!(Limit on Leaf);

struct Q;
composition! {
    impl for Q: Root, nitori_driver::__private::calls::StillClock, u8;
    parts [Fields];
    views {
        RootView for Root;
        PathView for Path under Root key u32;
        LeafView for Leaf under Path key u16;
    }
    scoped {
        overlap [Overlap] on [Path] needs [List![
            Under<RootAnchor, Mut<Count>>,
            Under<PathAnchor, Ref<Limit>>,
        ]];
    }
}
```

Different member kinds can also share a keyed layer. Here the path loan
is exclusive and the leaf loan passes through the same paths. Merge them
into one path loan with the leaf loan nested under `PathAnchor`.

```compile_fail
#![feature(impl_trait_in_assoc_type)]
use nitori_driver::{
    component::{ArgsOf, Build, Component, Part, PartList},
    composition, export_needs,
    id::Numbered,
    need::{Mut, Pos, Ref, Under, View},
    nitori_hetero::List,
    part,
    structure::{NodeKind, SlotVec},
};

#[derive(Numbered)]
struct Root;
impl NodeKind for Root {
    type Children = List![SlotVec<u32, Path>];
}
#[derive(Numbered)]
struct Path;
impl NodeKind for Path {
    type Children = List![SlotVec<u16, Leaf>];
}
#[derive(Numbered)]
struct Leaf;
impl NodeKind for Leaf {
    type Children = List![];
}

#[derive(Numbered)]
struct Fields;
part! {
    impl<L> Part<L> for Fields {
        type Args = ();
        components [Root: [RootAnchor], Path: [PathAnchor], Leaf: [Limit]];
    }
}

macro_rules! field {
    ($component:ident on $kind:ident) => {
        #[derive(Numbered)]
        struct $component;

        #[export_needs]
        impl<L: PartList<L>> Build<Fields, L, $kind> for $component {
            fn build<P: Pos>(
                _: &mut (),
                _: &(),
                _: &ArgsOf<L>,
                _: View<'_, Self::BuildNeeds, P>,
            ) -> Self {
                Self
            }
        }

        #[export_needs]
        impl<L: PartList<L>> Component<Fields, L, $kind> for $component {}
    };
}
field!(RootAnchor on Root);
field!(PathAnchor on Path);
field!(Limit on Leaf);

struct Q;
composition! {
    impl for Q: Root, nitori_driver::__private::calls::StillClock, u8;
    parts [Fields];
    views {
        RootView for Root;
        PathView for Path under Root key u32;
        LeafView for Leaf under Path key u16;
    }
    scoped {
        overlap [Overlap] on [Root] needs [List![
            Under<RootAnchor, Mut<PathAnchor>>,
            Under<RootAnchor, Ref<Limit>>,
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
