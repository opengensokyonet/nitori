//! Edits and scheduling of child kinds in a segmented child list.

use nitori_hetero::{
    list::{FullList, List0, List1, List2, List3, List4, List5, List6, List7, Lookup, NonEmpty},
    position::{In, Next},
};

use super::{ChildEntry, ChildList, segmented::FullChildList};
use crate::{
    call::{__pack::ProveChildren, Composition, KindsOf},
    driver::{ChildOps, ChildOpsList, ChildPos, Core, NoChildOps, NthChildOps},
};

impl<Q> ProveChildren<Q, List0> for List0 {
    type Out = List0;
}

impl<Q: Composition, PF> ChildOpsList<Q, PF, List0> for List0 {
    type Head = NoChildOps;
    type Tail = List0;
    type SegmentTail = List0;

    fn rekey_child(_: &mut Core<Q>, _: &PF, _: u32, _: usize) {}
}

macro_rules! child_edits {
    ($list:ident; $(($entry:ident $index:ident $plan:ident)),+) => {
        impl<Q, $($entry, $index,)+ R, RI> ProveChildren<Q, $list<$($index,)+ RI>>
            for $list<$($entry,)+ R>
        where
            Q: Composition,
            $($entry: ChildEntry,)+
            KindsOf<Q>: $(Lookup<$entry::Kind, $index> +)+ Sized,
            R: FullChildList + ProveChildren<Q, RI, Out: FullList>,
            RI: FullList,
        {
            type Out = $list<$(ChildPos<$index>,)+ R::Out>;
        }

        impl<Q, PF, $($entry, $plan,)+ Rest, R>
            ChildOpsList<Q, PF, $list<$($entry,)+ R>>
            for $list<$($plan,)+ Rest>
        where
            Q: Composition,
            $($entry: ChildEntry, $plan: ChildOps<Q, PF, $entry::Kind, $entry::Storage>,)+
            R: FullChildList,
            Rest: FullList + ChildOpsList<Q, PF, R>,
            <Self as NonEmpty>::Head: ChildOps<
                Q, PF,
                <$list<$($entry,)+ R> as ChildList>::HeadKind,
                <$list<$($entry,)+ R> as ChildList>::HeadStorage,
            >,
            <Self as NonEmpty>::Tail: ChildOpsList<
                Q, PF, <$list<$($entry,)+ R> as ChildList>::Tail,
            >,
        {
            type Head = <Self as NonEmpty>::Head;
            type Tail = <Self as NonEmpty>::Tail;
            type SegmentTail = Rest;

            fn rekey_child(core: &mut Core<Q>, parent: &PF, child: u32, kind: usize) {
                $(
                    if <$plan as ChildOps<Q, PF, $entry::Kind, $entry::Storage>>::kind() == kind {
                        <$plan as ChildOps<Q, PF, $entry::Kind, $entry::Storage>>::rekey_under(core, parent, child);
                        return;
                    }
                )+
                Rest::rekey_child(core, parent, child, kind);
            }
        }
    };
}

child_edits!(List1; (A Ia Pa));
child_edits!(List2; (A Ia Pa), (B Ib Pb));
child_edits!(List3; (A Ia Pa), (B Ib Pb), (C Ic Pc));
child_edits!(List4; (A Ia Pa), (B Ib Pb), (C Ic Pc), (D Id Pd));
child_edits!(List5; (A Ia Pa), (B Ib Pb), (C Ic Pc), (D Id Pd), (E Ie Pe));
child_edits!(List6; (A Ia Pa), (B Ib Pb), (C Ic Pc), (D Id Pd), (E Ie Pe), (F If Pf));
child_edits!(List7; (A Ia Pa), (B Ib Pb), (C Ic Pc), (D Id Pd), (E Ie Pe), (F If Pf), (G Ig Pg));

impl<Q: Composition, PF, L: ChildList, X: ChildOpsList<Q, PF, L>> NthChildOps<Q, PF, L, In<0>>
    for X
{
    type Out = X::Head;
}

macro_rules! short_child_slot {
    ($current:literal, $previous:literal) => {
        impl<Q: Composition, PF, L: ChildList, X: ChildOpsList<Q, PF, L>>
            NthChildOps<Q, PF, L, In<$current>> for X
        where
            X::Tail: NthChildOps<Q, PF, L::Tail, In<$previous>>,
        {
            type Out = <X::Tail as NthChildOps<Q, PF, L::Tail, In<$previous>>>::Out;
        }
    };
}
short_child_slot!(1, 0);
short_child_slot!(2, 1);
short_child_slot!(3, 2);
short_child_slot!(4, 3);
short_child_slot!(5, 4);
short_child_slot!(6, 5);

impl<Q: Composition, PF, L: ChildList, X: ChildOpsList<Q, PF, L>, I> NthChildOps<Q, PF, L, Next<I>>
    for X
where
    X::SegmentTail: NthChildOps<Q, PF, L::SegmentTail, I>,
{
    type Out = <X::SegmentTail as NthChildOps<Q, PF, L::SegmentTail, I>>::Out;
}

#[cfg(test)]
#[allow(dead_code)] // These probes use only the views required by the assertions.
mod tests {
    use nitori_hetero::{List, list, list::List0};

    use crate::{
        __migration_composition,
        call::{Composition, ContextOf, NoNeeds, PartsOf, RootMut},
        component::{ArgsOf, Part},
        driver::{BuildChild, Driver, Edit, HandlerFor},
        id::Numbered,
        request::{HandleRequest, NodeRequest},
        structure::{AtMostOne, KeyAddress, NodeKind, SlotVec},
        test_fixtures::fixtures::TestClock,
    };

    #[derive(Numbered)]
    struct Root;
    impl NodeKind for Root {
        type Children = List![
            AtMostOne<A>, AtMostOne<B>, AtMostOne<C>,
            AtMostOne<D>, AtMostOne<E>, AtMostOne<F>,
            AtMostOne<G>, SlotVec<u32, Last>,
        ];
        type Request = u32;
        type Handler = AddLast;
    }

    struct AddLast;
    impl HandleRequest<Root, u8> for AddLast {
        type Needs = List0;

        fn handle<P: HandlerFor<Root, Self, u8>>(mut edit: Edit<'_, Root, P>, key: u32) {
            assert!(edit.add::<Last, _>(key, ()).is_ok());
        }

        fn undelivered(_: u32, _: crate::request::UndeliveredReason) {}
    }

    #[derive(Numbered)]
    struct Last;
    impl NodeKind for Last {
        type Children = List0;
        type Request = u32;
        type Handler = Record;
    }

    struct Record;
    impl HandleRequest<Last, u8> for Record {
        type Needs = List0;

        fn handle<P: HandlerFor<Last, Self, u8>>(mut edit: Edit<'_, Last, P>, value: u32) {
            edit.lend(|List0| assert_eq!(value, 5));
        }

        fn undelivered(_: u32, _: crate::request::UndeliveredReason) {}
    }

    macro_rules! leaf {
        ($($kind:ident),+) => {$(
            #[derive(Numbered)]
            struct $kind;

            impl NodeKind for $kind {
                type Children = List0;
            }
        )+};
    }
    leaf!(A, B, C, D, E, F, G);

    #[derive(Numbered)]
    struct Empty;
    impl<L> Part<L> for Empty {
        type Args = ();
    }

    struct BuildEmpty;
    impl<K: NodeKind + super::super::KindFor<PartsOf<Q>, Data = List![List0]>> BuildChild<Q, K>
        for BuildEmpty
    {
        fn construct(
            _: RootMut<'_, Q>,
            _: &KeyAddress<<Q as Composition>::Root, K>,
            _: &mut K::Start,
            _: &ArgsOf<PartsOf<Q>>,
            _: &mut ContextOf<Q>,
        ) -> Option<List![List0]> {
            Some(list![List0])
        }
    }

    macro_rules! empty {
        ([$($callback:tt)+] ($($state:tt)*) ()) => {
            $($callback)+! { $($state)* => [] }
        };
    }

    macro_rules! operations {
        (operations [$($callback:tt)+] ($($state:tt)*) ()) => {
            $($callback)+! {
                $($state)* => [
                    direct ask_last [LastAsk] on [Last] from [LastView<'a>] {
                        send LastFields { copy requests: crate::need::RequestBox<'a, NodeRequest<Root, Last>> }
                    }
                ]
            }
        };
    }

    struct Q;
    __migration_composition! {
        impl for Q: Root, List![Empty], TestClock, u8;
        root_view RootView, Wakers { [empty]() }
        operations Ops { [operations]() }
        node_views {
            LastView, LastWakers for [Last] via [[Root => Last; RootView]] { [empty]() }
        }
        kind_tables Pack, Tables {
            root: Root [(), ()] handler [NoNeeds] components [],
            a: A [(), ()] handler [NoNeeds] components [] build [BuildEmpty],
            b: B [(), ()] handler [NoNeeds] components [] build [BuildEmpty],
            c: C [(), ()] handler [NoNeeds] components [] build [BuildEmpty],
            d: D [(), ()] handler [NoNeeds] components [] build [BuildEmpty],
            e: E [(), ()] handler [NoNeeds] components [] build [BuildEmpty],
            f: F [(), ()] handler [NoNeeds] components [] build [BuildEmpty],
            g: G [(), ()] handler [NoNeeds] components [] build [BuildEmpty],
            last: Last [(), ()] handler [NoNeeds] components [] build [BuildEmpty],
        }
    }

    #[test]
    fn generated_tables_route_requests_to_a_kind_in_the_next_segment() {
        let clock = TestClock {
            last: core::time::Duration::ZERO,
        };
        let mut driver = Driver::<Q>::new(clock, (), list![()], 0);
        let at = KeyAddress::<Root, Root>::child::<Last, _>(7);
        assert_eq!(driver.operate_named().ask_last(&at, |_| ()), Ok(None));
        driver
            .operate(&KeyAddress::here(), |RootView { requests, .. }| {
                requests.push(NodeRequest::new(KeyAddress::here(), 7));
            })
            .unwrap()
            .unwrap();
        let result = driver.operate_named().ask_last(&at, |mut loan| {
            loan.send().requests.push(NodeRequest::new(at.clone(), 5));
        });
        assert_eq!(result, Ok(Some(())));
    }
}
