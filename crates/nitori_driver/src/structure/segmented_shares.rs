//! The declared types of the component rows of a segmented part list.

use nitori_hetero::list::{FullList, NonEmpty, for_list_shapes};

use super::share::{ShareAt, SharesIn};

trait FullPartShares<K, Parts>: FullList + SharesIn<K, Parts, Data: FullList> {}

macro_rules! part_shares {
    (empty $empty:path) => {
        impl<K, Parts> SharesIn<K, Parts> for $empty {
            type Data = Self;
        }

        impl<K, Parts> FullPartShares<K, Parts> for $empty {}
    };
    (segment $krate:ident::list::$shape:ident; $r:ident $tail:ident;
        $(($part:ident $field:ident))+
    ) => {
        impl<K, Parts, $($part: ShareAt<K, Parts> + 'static,)+ $r: FullPartShares<K, Parts>>
            SharesIn<K, Parts> for $krate::list::$shape<$($part,)+ $r>
        {
            type Data = $krate::list::$shape<$($part::Data,)+ $r::Data>;
        }

        part_shares!(@full [$krate::list::$shape] [$r] [$($part)+]);
    };
    (@full [$krate:ident::list::List7] [$r:ident] [$($part:ident)+]) => {
        impl<K, Parts, $($part: ShareAt<K, Parts> + 'static,)+ $r: FullPartShares<K, Parts>>
            FullPartShares<K, Parts> for $krate::list::List7<$($part,)+ $r>
        {}
    };
    (@full [$krate:ident::list::$shape:ident] [$r:ident] [$($part:ident)+]) => {};
}

for_list_shapes!(part_shares);

use super::{
    Share,
    share::{FindShare, PickShare, ShareListed},
};
use crate::{
    call::__pack::Or,
    id::{False, NumberEq, Numbered},
};

macro_rules! listed_shares {
    (empty $empty:path) => {
        impl<Owner, Kind> FindShare<Owner, Kind> for $empty {
            type Data = $empty;
            type Calls = $empty;
            type Reacts = $empty;
        }

        impl<Kind> ShareListed<Kind> for $empty {
            type Out = False;
        }
    };
    (segment $krate:ident::list::$shape:ident; $r:ident $tail:ident;
        ($first:ident $value:ident) $(($other:ident $name:ident))*
    ) => {
        impl<Owner, Kind, ListedKind, Components, Calls, Reactions, $($other,)* $r, Tail>
            FindShare<Owner, Kind> for $krate::list::$shape<Share<ListedKind, Components, Calls, Reactions>, $($other,)* $r>
        where
            Kind: Numbered,
            ListedKind: Numbered<Number: NumberEq<Kind::Number>>,
            $r: FullList,
            Self: NonEmpty<Tail = Tail>,
            <ListedKind::Number as NumberEq<Kind::Number>>::Out:
                PickShare<Owner, Kind, Share<ListedKind, Components, Calls, Reactions>, Tail>,
        {
            type Data = <<ListedKind::Number as NumberEq<Kind::Number>>::Out as
                PickShare<Owner, Kind, Share<ListedKind, Components, Calls, Reactions>, Tail>>::Data;
            type Calls = <<ListedKind::Number as NumberEq<Kind::Number>>::Out as
                PickShare<Owner, Kind, Share<ListedKind, Components, Calls, Reactions>, Tail>>::Calls;
            type Reacts = <<ListedKind::Number as NumberEq<Kind::Number>>::Out as
                PickShare<Owner, Kind, Share<ListedKind, Components, Calls, Reactions>, Tail>>::Reacts;
        }

        impl<Kind, ListedKind, Components, Calls, Reactions, $($other,)* $r, Tail>
            ShareListed<Kind> for $krate::list::$shape<Share<ListedKind, Components, Calls, Reactions>, $($other,)* $r>
        where
            Kind: Numbered,
            ListedKind: Numbered<Number: NumberEq<Kind::Number>>,
            $r: FullList,
            Self: NonEmpty<Tail = Tail>,
            Tail: ShareListed<Kind>,
            <ListedKind::Number as NumberEq<Kind::Number>>::Out:
                Or<<Tail as ShareListed<Kind>>::Out>,
        {
            type Out = <<ListedKind::Number as NumberEq<Kind::Number>>::Out as
                Or<<Tail as ShareListed<Kind>>::Out>>::Out;
        }
    };
}

for_list_shapes!(listed_shares);

#[cfg(test)]
#[allow(dead_code)] // These probes use only the views required by the assertions.
mod tests {
    use core::marker::PhantomData;
    use nitori_hetero::{list, list::List0};

    use crate::{
        __private::calls::StillClock,
        component::{ArgsOf, Build, Component, Part, PartList},
        composition,
        driver::{Driver, OperationView, ViewField},
        export_needs,
        id::Numbered,
        need::{Pos, View},
        part,
        structure::{KeyAddress, NodeKind},
    };

    #[derive(Numbered)]
    struct Root;

    impl NodeKind for Root {
        type Children = List0;
    }

    #[derive(Numbered)]
    struct Counter(u8);

    #[derive(Numbered)]
    struct CounterPart;

    part! {
        impl<L> Part<L> for CounterPart {
            type Args = u8;
            components [Root: [Counter]];
        }
    }

    #[export_needs]
    impl<L: PartList<L>> Build<CounterPart, L, Root> for Counter {
        fn build<P: Pos>(
            _: &mut (),
            amount: &u8,
            _: &ArgsOf<L>,
            _: View<'_, Self::BuildNeeds, P>,
        ) -> Self {
            Self(*amount)
        }
    }

    #[export_needs]
    impl<L: PartList<L>> Component<CounterPart, L, Root> for Counter {}

    #[derive(Numbered)]
    struct Empty<X>(PhantomData<X>);

    part! {
        impl<L, X: 'static> Part<L> for Empty<X> {
            type Args = ();
            components [];
        }
    }

    macro_rules! markers {
        ($($name:ident),*) => { $(
            #[derive(Numbered)]
            struct $name;
        )* };
    }
    markers!(A, B, C, D, E, F, G);

    macro_rules! count_operation {
        (operations [$($callback:tt)+] ($($state:tt)*) ()) => {
            $($callback)+! { $($state)* => [
                scoped count [Count] [u8] on [Root] {
                    |root, at, context| {
                        let view = <Q as OperationView<Root>>::view(root, at, context)?;
                        Some(ViewField::<Counter>::field(&view).0)
                    }
                }
            ] }
        };
    }

    struct Q;
    composition! {
        impl for Q: Root, StillClock, u8;
        parts [
            Empty<A>, Empty<B>, Empty<C>, Empty<D>, Empty<E>, Empty<F>, Empty<G>, CounterPart
        ];
        views { RootView for Root; }
        operations Ops { [count_operation]() }
    }

    #[test]
    fn arguments_and_owned_fields_keep_the_part_order_across_a_segment() {
        let mut driver = Driver::<Q>::new(StillClock, (), list![(), (), (), (), (), (), (), 23], 0);
        assert_eq!(
            driver
                .operate_named()
                .count(&KeyAddress::here(), core::convert::identity),
            Ok(Some(23)),
        );
    }
}
