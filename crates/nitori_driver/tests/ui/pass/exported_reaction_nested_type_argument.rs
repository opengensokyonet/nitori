#![feature(impl_trait_in_assoc_type)]

use core::marker::PhantomData;
use nitori_driver::{
    __private::calls::StillClock,
    component::{ArgsOf, Build, Component, Part, PartList},
    composition, export_needs,
    id::Numbered,
    need::{Fire, Pos, Ref, View},
    nitori_hetero::List,
    part,
    react::{Reaction, ReactionPoint},
    structure::NodeKind,
};

#[derive(Numbered)]
struct Root;
impl NodeKind for Root {
    type Children = List![];
}

#[derive(Numbered)]
struct Owner;
#[derive(Numbered)]
struct Meter;

#[export_needs]
impl<L: PartList<L>> Build<Owner, L, Root> for Meter {
    fn build<P: Pos>(_: &mut (), _: &(), _: &ArgsOf<L>, _: View<'_, Self::BuildNeeds, P>) -> Self {
        Self
    }
}

#[export_needs]
impl<L: PartList<L>> Component<Owner, L, Root> for Meter {}

struct Observed<Shape>(PhantomData<Shape>);

#[derive(Numbered)]
struct ObservedNumber;

impl<T: Numbered + 'static> Numbered for Observed<&'static [*const [T; 2]]> {
    type Number = <ObservedNumber as Numbered>::Number;
}

impl<T: Numbered + 'static> ReactionPoint for Observed<&'static [*const [T; 2]]> {
    type Payload<'a> = ();
}

struct Observe;
macro_rules! export_observer {
    ($component:ident, $point:ty) => {
        #[export_needs]
        impl<$component: Numbered + 'static> Reaction<$point> for Observe {
            type Needs = Ref<$component>;

            fn run<P: Pos>(_: View<'_, Self::Needs, P>, _: ()) {}
        }
    };
}

// The reaction point is the only place from which the export can bind T.
export_observer!(T, Observed<&'static [*const [T; 2]]>);

part! {
    impl<L> Part<L> for Owner {
        type Args = ();
        components [Root: [Meter]];
        reactions [Root: [Observed<&'static [*const [Meter; 2]]> => Observe]];
    }
}

struct Q;
composition! {
    impl for Q: Root, StillClock, ();
    parts [Owner];
    views { RootView for Root; }
    scoped {
        [Notify] on [Root] needs [Fire<Observed<&'static [*const [Meter; 2]]>>];
    }
}

fn main() {}
