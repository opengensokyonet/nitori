#![feature(impl_trait_in_assoc_type)]
#![allow(unused_imports, reason = "the diagnostic stops expansion before the needs are used")]

use core::marker::PhantomData;
use nitori_driver::{
    __migration_composition, __migration_lend,
    __private::calls::StillClock,
    call::NoNeeds,
    component::{ArgsOf, Build, Component, Part, PartList},
    id::Numbered,
    need::{FromPart, Pos, View, WakerOf},
    nitori_hetero::List,
    structure::{NodeKind, Share},
};

#[derive(Numbered)]
struct Root;
impl NodeKind for Root {
    type Children = List![];
}

#[derive(Numbered)]
struct Original;
type Alias = Original;

#[derive(Numbered)]
struct Meter<T>(PhantomData<T>);

macro_rules! register {
    ($owner:ident) => {
        #[derive(Numbered)]
        struct $owner;

        impl<L> Part<L> for $owner {
            type Args = ();
            type Shares = List![Share<Root, List![Meter<Original>]>];
        }

        impl<L: PartList<L>> Build<$owner, L, Root> for Meter<Original> {
            fn build<P: Pos>(
                _: &mut (),
                _: &(),
                _: &ArgsOf<L>,
                _: View<'_, Self::BuildNeeds, P>,
            ) -> Self {
                Self(PhantomData)
            }
        }

        impl<L: PartList<L>> Component<$owner, L, Root> for Meter<Original> {}
    };
}

register!(Left);
register!(Right);

struct Q;

macro_rules! rows {
    ([$($callback:tt)+] ($($state:tt)*) ($field:ident)) => {
        $($callback)+! { $($state)* => [$field: Meter<Original>] }
    };
    (operations [$($callback:tt)+] ($($state:tt)*) ()) => {
        $($callback)+! { $($state)* => [
            component [LeftPlan] [LeftLoan] owner [Left] state [Meter<Original>]
                on [Root] from [RootView<'a>] {
                    lend LeftFields { mut left_meter: Meter<Original> }
                }
            component [RightPlan] [RightLoan] owner [Right] state [Meter<Original>]
                on [Root] from [RootView<'a>] {
                    lend RightFields { mut right_meter: Meter<Original> }
                }
        ] }
    };
}

__migration_composition! {
    impl for Q: Root, List![Left, Right], StillClock, ();
    root_view RootView, RootWakers from RootStorage { [rows](left_meter), [rows](right_meter) }
    operations Operations { [rows]() }
    component_rows Rows { RootStorage for [Root] { [rows](left_meter), [rows](right_meter) } }
    kind_tables Pack, Tables {
        root: Root [(), ()] handler [NoNeeds] components [LeftPlan, RightPlan],
    }
}

struct Wrong;

__migration_lend! {
    tree {
        [Wrong] on [Root] needs [
            FromPart<Left, WakerOf<Meter<Alias>>>
        ];
        layout {
            impl for Q: Root, StillClock, ();
            parts [Left, Right];
            views { RootView for Root; }
        }
        fields [
            Left: [Root: [left_meter: Meter<Original>]],
            Right: [Root: [right_meter: Meter<Original>]],
        ];
    }
}

fn main() {}
