//! Constructors shared by the two tree fixtures, with their complete keys.

use nitori_hetero::{list, list_pat};

use super::{Q1, Q2, link::LinkLoans};
use crate::{
    call::{Composition, ContextOf, RootMut, RootOf},
    component::{ArgsOf, Build, Held},
    driver::{BuildChild, child_key_step},
    need::EmptyPos,
    structure::{KeyAddress, KindFor},
    test_fixtures::{
        fixtures::{
            Congestion, Conn1, Conn2, Core, Credit, Entry, Keys, LinkCore, LinkId, LinkLimit,
            LinkPath, LogicalPath, Loss, Parts, Planner, Recovery, RecoveryFactory, SentRecords,
            Watch,
        },
        parts::Rtt,
    },
};

type Data<K> = <K as KindFor<Parts>>::Data;

pub struct BuildEntry;

impl<Q: Composition<Parts = Parts>> BuildChild<Q, Entry> for BuildEntry {
    fn construct(
        _: RootMut<'_, Q>,
        _: &KeyAddress<RootOf<Q>, Entry>,
        start: &mut (),
        args: &ArgsOf<Parts>,
        _: &mut ContextOf<Q>,
    ) -> Option<Data<Entry>> {
        let list_pat![core, _, _] = args;
        let credit = <Credit as Build<Core, Parts, Entry>>::build::<EmptyPos>(
            start,
            core,
            args,
            nitori_hetero::list::List0,
        );
        let limit = <LinkLimit as Build<Core, Parts, Entry>>::build::<EmptyPos>(
            start,
            core,
            args,
            nitori_hetero::list::List0,
        );
        Some(list![
            nitori_hetero::list![credit, limit],
            nitori_hetero::list![],
            nitori_hetero::list![]
        ])
    }
}

pub struct BuildPath;

impl BuildChild<Q1, LogicalPath> for BuildPath {
    fn construct(
        _: RootMut<'_, Q1>,
        _: &KeyAddress<Conn1, LogicalPath>,
        start: &mut (),
        args: &ArgsOf<Parts>,
        _: &mut ContextOf<Q1>,
    ) -> Option<Data<LogicalPath>> {
        let list_pat![_, loss, _] = args;
        let records = <SentRecords as Build<Loss, Parts, LogicalPath>>::build::<EmptyPos>(
            start,
            loss,
            args,
            nitori_hetero::list::List0,
        );
        Some(list![
            nitori_hetero::list![],
            nitori_hetero::list![records],
            nitori_hetero::list![]
        ])
    }
}

pub struct BuildLink;

fn built_link(
    start: &mut u64,
    key: LinkId,
    keys: &Keys,
    factory: &mut RecoveryFactory,
    args: &ArgsOf<Parts>,
) -> Data<LinkPath> {
    let list_pat![core_args, _, watch_args] = args;
    let core = <LinkCore as Build<Core, Parts, LinkPath>>::build::<EmptyPos>(
        start,
        core_args,
        args,
        nitori_hetero::list::List0,
    );
    let planner = <Planner as Build<Core, Parts, LinkPath>>::build::<EmptyPos>(
        start,
        core_args,
        args,
        list![key, keys, factory],
    );
    let rtt = <Held<Rtt> as Build<Watch, Parts, LinkPath>>::build::<EmptyPos>(
        start,
        watch_args,
        args,
        nitori_hetero::list::List0,
    );
    list![
        nitori_hetero::list![core, planner],
        nitori_hetero::list![],
        nitori_hetero::list![rtt]
    ]
}

impl BuildChild<Q1, LinkPath> for BuildLink {
    fn construct(
        root: RootMut<'_, Q1>,
        at: &KeyAddress<Conn1, LinkPath>,
        start: &mut u64,
        args: &ArgsOf<Parts>,
        _: &mut ContextOf<Q1>,
    ) -> Option<Data<LinkPath>> {
        let path = child_key_step::<Conn1, LogicalPath, _>(at.route())?;
        let link = child_key_step::<LogicalPath, LinkPath, _>(path.below)?;
        let list_pat![
            nitori_hetero::list_pat![_, keys],
            nitori_hetero::list_pat![factory],
            _
        ] = root.into_data();
        Some(built_link(start, *link.key, keys, factory, args))
    }
}

impl BuildChild<Q2, LinkPath> for BuildLink {
    fn construct(
        root: RootMut<'_, Q2>,
        at: &KeyAddress<Conn2, LinkPath>,
        start: &mut u64,
        args: &ArgsOf<Parts>,
        _: &mut ContextOf<Q2>,
    ) -> Option<Data<LinkPath>> {
        let link = child_key_step::<Conn2, LinkPath, _>(at.route())?;
        let list_pat![
            nitori_hetero::list_pat![_, keys],
            nitori_hetero::list_pat![_, factory],
            _
        ] = root.into_data();
        Some(built_link(start, *link.key, keys, factory, args))
    }
}

pub struct BuildRecovery;

fn built_recovery(start: &mut (), planner: &Planner, args: &ArgsOf<Parts>) -> Data<Recovery> {
    let list_pat![_, loss, _] = args;
    let congestion = <Congestion as Build<Loss, Parts, Recovery>>::build::<EmptyPos>(
        start,
        loss,
        args,
        list![planner, ()],
    );
    list![
        nitori_hetero::list![],
        nitori_hetero::list![congestion],
        nitori_hetero::list![]
    ]
}

impl BuildChild<Q1, Recovery> for BuildRecovery {
    fn construct(
        root: RootMut<'_, Q1>,
        at: &KeyAddress<Conn1, Recovery>,
        start: &mut (),
        args: &ArgsOf<Parts>,
        _: &mut ContextOf<Q1>,
    ) -> Option<Data<Recovery>> {
        let path = child_key_step::<Conn1, LogicalPath, _>(at.route())?;
        let link = child_key_step::<LogicalPath, LinkPath, _>(path.below)?;
        let parent = KeyAddress::below::<LogicalPath, _, _>(
            *path.key,
            KeyAddress::child::<LinkPath, _>(*link.key),
        );
        Some(built_recovery(
            start,
            Q1::link_fields(root, &parent)?.planner,
            args,
        ))
    }
}

impl BuildChild<Q2, Recovery> for BuildRecovery {
    fn construct(
        root: RootMut<'_, Q2>,
        at: &KeyAddress<Conn2, Recovery>,
        start: &mut (),
        args: &ArgsOf<Parts>,
        _: &mut ContextOf<Q2>,
    ) -> Option<Data<Recovery>> {
        let link = child_key_step::<Conn2, LinkPath, _>(at.route())?;
        let parent = KeyAddress::child::<LinkPath, _>(*link.key);
        Some(built_recovery(
            start,
            Q2::link_fields(root, &parent)?.planner,
            args,
        ))
    }
}
