//! Named peer loans through segmented child storage.
#![allow(dead_code)] // The fixture uses only the view fields and plans exercised here.

use nitori_hetero::list;
use nitori_hetero::{List, list::List0};

use super::{Driver, core};
use crate::{
    __private::calls::StillClock,
    call::{ContextOf, NoNeeds, RootMut},
    component::{Component, Part, PartList},
    composition,
    driver::{BuildChild, child_key_step, child_storage},
    id::Numbered,
    react::NodeStarted,
    structure::{Child, KeyAddress, NodeKind, Share, SlotVec},
};

#[derive(Numbered)]
struct Root;
impl NodeKind for Root {
    type Children = List![Child<Source, SlotVec<u32>>, Child<Batch, SlotVec<u16>>];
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
    type Children = List![Child<Claim, SlotVec<u32>>];
}

#[derive(Numbered)]
struct Claim;
impl NodeKind for Claim {
    type Children = List0;
    type Start = u32;
}

#[derive(Numbered)]
struct PartWithStates;
impl<P> Part<P> for PartWithStates {
    type Args = ();
    type Shares = List![Share<Source, List![State]>, Share<Claim, List![State]>];
}

#[derive(Numbered)]
struct State(u32);
impl<P: PartList<P>> Component<PartWithStates, P, Source> for State {}
impl<P: PartList<P>> Component<PartWithStates, P, Claim> for State {}

macro_rules! part_fields {
    ([$($callback:tt)+] ($($ctx:tt)*) (empty)) => {
        $($callback)+! { $($ctx)* => [] }
    };
    ([$($callback:tt)+] ($($ctx:tt)*) (state)) => {
        $($callback)+! { $($ctx)* => [state: State] }
    };
    (operations [$($callback:tt)+] ($($ctx:tt)*) ()) => {
        $($callback)+! { $($ctx)* => [
            peers [MatchSource] on [Source] root [Root]
                stores [sources, batches]
                local [sources; state: State]
                peer [batches; Batch => Claim; state: State]
                point [NodeStarted<Source>] reactions []
            scoped optional_claim [OptionalClaim] [Option<&'a mut State>] on [Batch] {
                |root, at, _context| { claim_under_batch(root, at) }
            }
            scoped required_claim [RequiredClaim] [&'a mut State] on [Batch] {
                |root, at, _context| {
                    Some(claim_under_batch(root, at)?.expect("a claim must match the batch key"))
                }
            }
            build child [BuildSource] on [Source] {
                |_root, _at, start, _args, _ctx| { Some(SourceStorage::from_fields(State(*start))) }
            }
            build child [BuildClaim] on [Claim] {
                |_root, _at, start, _args, _ctx| { Some(ClaimStorage::from_fields(State(*start))) }
            }
            component [SourcePlan] [SourceLoan] owner [PartWithStates] state [State]
                on [Source] from [SourceView<'a>] { lend SourceFields { mut state: State } }
            component [ClaimPlan] [ClaimLoan] owner [PartWithStates] state [State]
                on [Claim] from [ClaimView<'a>] { lend ClaimFields { mut state: State } }
        ] }
    };
}

struct Q;
composition! {
    impl for Q: Root, List![PartWithStates], StillClock, u8;
    root_view RootView, RootWakers from RootStorage { [part_fields](empty) }
    operations Ops { [part_fields]() }
    node_views {
        SourceView, SourceWakers for [Source] from SourceStorage
            via [[Root => Source; RootView]] { [part_fields](state) }
        BatchView, BatchWakers for [Batch] from BatchStorage
            via [[Root => Batch; RootView]] { [part_fields](empty) }
        ClaimView, ClaimWakers for [Claim] from ClaimStorage
            via [[Root => Batch; RootView] [Batch => Claim; BatchView]] { [part_fields](state) }
    }
    component_rows Rows {
        RootStorage for [Root] { [part_fields](empty) }
        SourceStorage for [Source] { [part_fields](state) }
        BatchStorage for [Batch] { [part_fields](empty) }
        ClaimStorage for [Claim] { [part_fields](state) }
    }
    kind_tables Pack, Tables {
        root: Root [(), ()] handler [NoNeeds] components [],
        source: Source [(), ()] handler [NoNeeds] components [SourcePlan] build [BuildSource],
        batch: Batch [(), ()] handler [NoNeeds] components [] build [BuildBatch],
        claim: Claim [(), ()] handler [NoNeeds] components [ClaimPlan] build [BuildClaim],
    }
}

struct BuildBatch;
impl BuildChild<Q, Batch> for BuildBatch {
    fn construct(
        _: RootMut<'_, Q>,
        _: &KeyAddress<Root, Batch>,
        _: &mut (),
        _: &List![()],
        _: &mut ContextOf<Q>,
    ) -> Option<BatchStorage> {
        Some(BatchStorage::from_fields())
    }
}

/// A peer has a different key type and must also belong to this batch.
fn claim_under_batch<'a>(
    root: RootMut<'a, Q>,
    at: &KeyAddress<Root, Batch>,
) -> Option<Option<&'a mut State>> {
    let batch_key = child_key_step::<Root, Batch, _>(at.route())?.key;
    let batches = child_storage::<Root, Batch, _, _>(root.into_parts());
    let batch = batches.get_key_mut(batch_key)?;
    let claims = child_storage::<Batch, Claim, _, _>(batch);
    let matched = claims
        .find(&u32::from(*batch_key))
        .and_then(|key| claims.get_mut(key));
    Some(matched.map(|claim| &mut claim.data.state))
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
    let count = driver.operate(&unmatched, |view: ClaimView<'_>| view.state.0);
    assert_eq!(count, Ok(Some(3)));
    let matched = claim_at(7);
    let count = driver.operate(&matched, |view: ClaimView<'_>| view.state.0);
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
