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
    use nitori_hetero::{List, list, list::List0};

    use crate::{
        __migration_composition,
        __private::calls::StillClock,
        call::NoNeeds,
        component::{ArgsOf, Build, Component, Part, PartList},
        driver::Driver,
        id::Numbered,
        need::{Pos, View},
        structure::{KeyAddress, NodeKind, Share},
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

    impl<L> Part<L> for CounterPart {
        type Args = u8;
        type Shares = List![Share<Root, List![Counter]>];
    }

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

    impl<L: PartList<L>> Component<CounterPart, L, Root> for Counter {}

    #[derive(Numbered)]
    struct Empty<X>(PhantomData<X>);

    impl<L, X: 'static> Part<L> for Empty<X> {
        type Args = ();
        type Shares = List0;
    }

    macro_rules! markers {
        ($($name:ident),*) => { $(
            #[derive(Numbered)]
            struct $name;
        )* };
    }
    markers!(A, B, C, D, E, F, G);

    type Parts = List![
        Empty<A>,
        Empty<B>,
        Empty<C>,
        Empty<D>,
        Empty<E>,
        Empty<F>,
        Empty<G>,
        CounterPart
    ];

    macro_rules! empty_share {
        ([$($callback:tt)+] ($($state:tt)*) ()) => {
            $($callback)+! { $($state)* => [] }
        };
    }

    macro_rules! counter_share {
        ([$($callback:tt)+] ($($state:tt)*) ()) => {
            $($callback)+! { $($state)* => [counter: Counter] }
        };
        (operations [$($callback:tt)+] ($($state:tt)*) ()) => {
            $($callback)+! {
                $($state)* => [
                    component [CounterPlan] [CounterLoan] owner [CounterPart] state [Counter]
                        on [Root] from [RootView<'a>] {
                            lend CounterFields { mut counter: Counter }
                        }
                    direct count [CountLoan] on [Root] from [RootView<'a>] {
                        read CountFields { ref counter: Counter }
                    }
                ]
            }
        };
    }

    struct Q;
    __migration_composition! {
        impl for Q: Root, Parts, StillClock, u8;
        root_view RootView, RootWakers from CounterStorage {
            [empty_share](), [empty_share](), [empty_share](), [empty_share](),
            [empty_share](), [empty_share](), [empty_share](), [counter_share](),
        }
        operations Ops { [counter_share]() }
        component_rows CounterRows {
            CounterStorage for [Root] {
                [empty_share](), [empty_share](), [empty_share](), [empty_share](),
                [empty_share](), [empty_share](), [empty_share](), [counter_share](),
            }
        }
        kind_tables Pack, Tables {
            root: Root [(), ()] handler [NoNeeds] components [CounterPlan],
        }
    }

    #[test]
    fn arguments_and_owned_fields_keep_the_part_order_across_a_segment() {
        let mut driver = Driver::<Q>::new(StillClock, (), list![(), (), (), (), (), (), (), 23], 0);
        assert_eq!(
            driver
                .operate_named()
                .count(&KeyAddress::here(), |mut loan| loan.read().counter.0),
            Ok(Some(23)),
        );
    }
}
