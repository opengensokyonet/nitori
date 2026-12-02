//! Named peer loans through segmented child storage.
#![allow(dead_code)] // The fixture uses only the view fields and plans exercised here.

use nitori_hetero::{List, list, list::List0, list_pat};

use super::{Driver, core};
use crate::{
    __private::calls::StillClock,
    call::{ContextOf, RootMut},
    component::{ArgsOf, Build, Component, Part, PartList},
    composition,
    driver::{MatchedPeers, OperateError, ScopedOperation, ViewField, check_reactions},
    export_needs,
    id::Numbered,
    need::{KeyedView, Members, Mut, OwnKey, Pos, Ref, Under, View},
    part,
    react::NodeStarted,
    structure::{KeyAddress, NodeKind, SlotVec},
};

#[derive(Numbered)]
struct Root;
impl NodeKind for Root {
    type Children = List![SlotVec<u32, Source>, SlotVec<u16, Batch>];
}

#[derive(Numbered)]
struct Source;
impl NodeKind for Source {
    type Children = List0;
    type Start = u32;
}

#[derive(Numbered)]
struct Batch;
impl NodeKind for Batch {
    type Children = List![SlotVec<u32, Claim>];
}

#[derive(Numbered)]
struct Claim;
impl NodeKind for Claim {
    type Children = List0;
    type Start = u32;
}

#[derive(Numbered)]
struct PartWithStates;
part! {
    impl<P> Part<P> for PartWithStates {
        type Args = ();
        components [Root: [RootAnchor], Source: [State], Batch: [BatchAnchor], Claim: [State]];
    }
}

macro_rules! anchor {
    ($anchor:ident on $kind:ident) => {
        #[derive(Numbered)]
        struct $anchor;

        #[export_needs]
        impl<P: PartList<P>> Build<PartWithStates, P, $kind> for $anchor {
            fn build<A: Pos>(
                _: &mut (),
                _: &(),
                _: &ArgsOf<P>,
                _: View<'_, Self::BuildNeeds, A>,
            ) -> Self {
                Self
            }
        }

        #[export_needs]
        impl<P: PartList<P>> Component<PartWithStates, P, $kind> for $anchor {}
    };
}
anchor!(RootAnchor on Root);
anchor!(BatchAnchor on Batch);

#[derive(Numbered)]
struct State(u32);
#[export_needs]
impl<P: PartList<P>, K: NodeKind<Start = u32>> Build<PartWithStates, P, K> for State {
    fn build<A: Pos>(
        start: &mut u32,
        _: &(),
        _: &ArgsOf<P>,
        _: View<'_, Self::BuildNeeds, A>,
    ) -> Self {
        Self(*start)
    }
}

#[export_needs]
impl<P: PartList<P>, K: NodeKind> Component<PartWithStates, P, K> for State {}

struct Q;
composition! {
    impl for Q: Root, StillClock, u8;
    parts [PartWithStates];
    views {
        RootView for Root;
        SourceView for Source under Root key u32;
        BatchView for Batch under Root key u16;
        ClaimView for Claim under Batch key u32;
    }
    scoped {
        [PeerInputs] on [Source]
            needs [List![OwnKey<u32>, Ref<State>, Under<RootAnchor, Under<BatchAnchor, Mut<State>>>]];
        claim_inputs [ClaimInputs] on [Batch]
            needs [List![OwnKey<u16>, Under<BatchAnchor, Mut<State>>]];
    }
}

fn matched_claim<'a, 'value: 'a>(
    claims: &'a mut impl Members<&'value mut State, Key = u32>,
    key: u32,
) -> Option<&'a mut State> {
    claims.get_mut(&key).map(|state| &mut **state)
}

struct MatchSource;
impl ScopedOperation<Q, Source> for MatchSource {
    type View<'a> = MatchedPeers<'a, State, State>;

    fn lend<R>(
        root: RootMut<'_, Q>,
        at: &KeyAddress<Root, Source>,
        context: &mut ContextOf<Q>,
        f: impl for<'a> FnOnce(Self::View<'a>) -> R,
    ) -> Option<R> {
        check_reactions::<Q, Source, NodeStarted<Source>, List0>();
        <PeerInputs as ScopedOperation<Q, Source>>::lend(
            root,
            at,
            context,
            |list_pat![key, local, mut batches]| {
                let batches: &mut KeyedView<'_, u16, KeyedView<'_, u32, &mut State>> = &mut batches;
                let peers = batches
                    .iter_mut()
                    .filter_map(|(_, claims)| matched_claim(claims, key))
                    .collect();
                f(MatchedPeers { local, peers })
            },
        )
    }
}

impl QOperations<'_> {
    fn optional_claim<R>(
        &mut self,
        at: &KeyAddress<Root, Batch>,
        f: impl for<'a> FnOnce(Option<&'a mut State>) -> R,
    ) -> Result<Option<R>, OperateError> {
        self.claim_inputs(at, |list_pat![key, mut claims]| {
            f(matched_claim(&mut claims, u32::from(key)))
        })
    }

    fn required_claim<R>(
        &mut self,
        at: &KeyAddress<Root, Batch>,
        f: impl for<'a> FnOnce(&'a mut State) -> R,
    ) -> Result<Option<R>, OperateError> {
        self.optional_claim(at, |claim| {
            f(claim.expect("a claim must match the batch key"))
        })
    }
}

#[test]
fn segmented_peer_plan_borrows_only_claims_with_the_local_key() {
    let mut driver = Driver::<Q>::new(StillClock, (), list![()], 0);
    let core = core(&mut driver);
    core.add::<Source, _>(nitori_hetero::list![7], 16, 0)
        .unwrap();
    core.add::<Batch, _>(nitori_hetero::list![20], (), 0)
        .unwrap();
    core.add::<Batch, _>(nitori_hetero::list![21], (), 0)
        .unwrap();
    core.add::<Claim, _>(nitori_hetero::list![20, 7], 2, 0)
        .unwrap();
    core.add::<Claim, _>(nitori_hetero::list![20, 8], 3, 0)
        .unwrap();
    core.add::<Claim, _>(nitori_hetero::list![21, 7], 5, 0)
        .unwrap();

    let source = KeyAddress::<Root, Root>::child::<Source, _>(7);
    let out = driver.run_scoped::<Source, MatchSource, _>(&source, |loan| {
        assert_eq!(loan.local.0, 16);
        assert_eq!(loan.peers.len(), 2);
        for claim in loan.peers {
            claim.0 += loan.local.0;
        }
    });
    assert_eq!(out, Ok(Some(())));

    let claim_at = |key| {
        KeyAddress::<Root, Root>::below::<Batch, _, _>(
            20,
            KeyAddress::<Batch, Batch>::child::<Claim, _>(key),
        )
    };
    let unmatched = claim_at(8);
    let count = driver.operate(&unmatched, |view| ViewField::<State>::field(&view).0);
    assert_eq!(count, Ok(Some(3)));
    let matched = claim_at(7);
    let count = driver.operate(&matched, |view| ViewField::<State>::field(&view).0);
    assert_eq!(count, Ok(Some(18)));
}

#[test]
fn a_named_optional_projection_matches_a_different_key_type_within_its_own_batch() {
    let mut driver = Driver::<Q>::new(StillClock, (), list![()], 0);
    let core = core(&mut driver);
    for key in [20u16, 21, 22] {
        core.add::<Batch, _>(list![key], (), 0).unwrap();
    }
    core.add::<Claim, _>(list![20u16, 20u32], 2, 0).unwrap();
    core.add::<Claim, _>(list![21u16, 22u32], 50, 0).unwrap();

    let batch = |key| KeyAddress::<Root, Root>::child::<Batch, _>(key);
    let mut ops = driver.operate_named();
    assert_eq!(
        ops.optional_claim(&batch(20), |credit| credit.map(|c| c.0)),
        Ok(Some(Some(2)))
    );
    assert_eq!(
        ops.optional_claim(&batch(21), |credit| credit.is_none()),
        Ok(Some(true))
    );
    assert_eq!(
        ops.optional_claim(&batch(22), |credit| credit.is_none()),
        Ok(Some(true))
    );
    assert_eq!(
        ops.optional_claim(&batch(23), |credit| credit.is_none()),
        Ok(None)
    );
    assert_eq!(
        ops.required_claim(&batch(20), |state| {
            state.0 += 1;
            state.0
        }),
        Ok(Some(3))
    );
}

#[test]
#[should_panic(expected = "a claim must match the batch key")]
fn a_named_required_projection_rejects_an_absent_match() {
    let mut driver = Driver::<Q>::new(StillClock, (), list![()], 0);
    core(&mut driver)
        .add::<Batch, _>(list![20u16], (), 0)
        .unwrap();
    let at = KeyAddress::<Root, Root>::child::<Batch, _>(20);
    let _ = driver.operate_named().required_claim(&at, |_| ());
}
