//! The operations of components: building nodes from the nodes above
//! them, waking a component and ending it, on both structures.
use alloc::{string::String, vec::Vec};

use nitori_hetero::{List, list, list_pat};

use super::{fixtures::*, parts::*};
use crate::{
    call::{
        Composition, build, end,
        tests::{Q1, Q2, cx, link::LinkLoans},
        wake,
    },
    component::{Build, EndCause},
    need::EmptyPos,
    structure::{End, KeyAddress, Node, insert},
};

fn args() -> List![CoreArgs, LossArgs, WatchArgs] {
    list![CoreArgs, LossArgs { window: 4 }, WatchArgs]
}

/// The link core reads the loss part's window, which a list without the
/// loss part does not have.
#[test]
fn generic_over_the_parts() {
    let with = <LinkCore as Build<Core, Parts, LinkPath>>::build::<EmptyPos>(
        &mut 0,
        &CoreArgs,
        &args(),
        nitori_hetero::list::List0,
    );
    let without = <LinkCore as Build<Core, List![Core, Watch], LinkPath>>::build::<EmptyPos>(
        &mut 0,
        &CoreArgs,
        &list![CoreArgs, WatchArgs],
        nitori_hetero::list::List0,
    );
    assert_eq!((with.rx, without.rx), (4, 0));
}

/// What building a link path and a recovery below it gave: the link's
/// core, planner and estimator, the start after it, the congestion, the
/// factory's count, and a recovery below a link path that is not there.
type Built = ((u32, u64, u32), u64, u32, u32, bool);

#[test]
fn build_from_the_nodes_above() {
    let mut start = 5;
    let mut root = Q1::root(&mut (), &args());
    let mut context = cx::<Q1>();
    let data = build::<Q1, LogicalPath, _>(
        &mut root,
        &nitori_hetero::list![PathKey(10)],
        &mut (),
        &args(),
        &mut context,
    )
    .expect("the root is there");
    let path = insert(
        &mut root,
        End,
        PathKey(10),
        Node::<LogicalPath, Parts>::new(data),
    )
    .ok()
    .expect("the key is free");
    let data = build::<Q1, LinkPath, _>(
        &mut root,
        &nitori_hetero::list![PathKey(10), LinkId(1)],
        &mut start,
        &args(),
        &mut context,
    )
    .expect("the logical path is there");
    let list_pat![
        nitori_hetero::list_pat![core, planner],
        nitori_hetero::list_pat![],
        nitori_hetero::list_pat![rtt]
    ] = &data;
    let link = (core.rx, planner.next_pn, rtt.0.samples);
    let at = insert(
        &mut root,
        path,
        LinkId(1),
        Node::<LinkPath, Parts>::new(data),
    )
    .ok()
    .expect("the key is free");
    let data = build::<Q1, Recovery, _>(
        &mut root,
        &nitori_hetero::list![PathKey(10), LinkId(1)],
        &mut (),
        &args(),
        &mut context,
    )
    .expect("the link path is there");
    let congestion = data.1.0.in_flight;
    insert(&mut root, at, (), Node::<Recovery, Parts>::new(data))
        .ok()
        .expect("the key is free");
    let missing = build::<Q1, Recovery, _>(
        &mut root,
        &nitori_hetero::list![PathKey(10), LinkId(9)],
        &mut (),
        &args(),
        &mut context,
    )
    .is_none();
    let list_pat![_, nitori_hetero::list_pat![factory], _] = &root.data;
    let made = factory.made;
    let one: Built = (link, start, congestion, made, missing);

    let mut start = 5;
    let mut root = Q2::root(&mut (), &args());
    let mut context = cx::<Q2>();
    let data = build::<Q2, LinkPath, _>(
        &mut root,
        &nitori_hetero::list![LinkId(1)],
        &mut start,
        &args(),
        &mut context,
    )
    .expect("the root is there");
    let list_pat![
        nitori_hetero::list_pat![core, planner],
        nitori_hetero::list_pat![],
        nitori_hetero::list_pat![rtt]
    ] = &data;
    let link = (core.rx, planner.next_pn, rtt.0.samples);
    let at = insert(
        &mut root,
        End,
        LinkId(1),
        Node::<LinkPath, Parts>::new(data),
    )
    .ok()
    .expect("the key is free");
    let data = build::<Q2, Recovery, _>(
        &mut root,
        &nitori_hetero::list![LinkId(1)],
        &mut (),
        &args(),
        &mut context,
    )
    .expect("the link path is there");
    let congestion = data.1.0.in_flight;
    insert(&mut root, at, (), Node::<Recovery, Parts>::new(data))
        .ok()
        .expect("the key is free");
    let missing = build::<Q2, Recovery, _>(
        &mut root,
        &nitori_hetero::list![LinkId(9)],
        &mut (),
        &args(),
        &mut context,
    )
    .is_none();
    let list_pat![_, nitori_hetero::list_pat![_, factory], _] = &root.data;
    let made = factory.made;
    let two: Built = (link, start, congestion, made, missing);

    // The planner counts from the start, its key and the epoch (0), and
    // takes one of the start; the congestion starts at the planner's.
    same_on_both(one, two, ((4, 105, 1), 6, 105, 1, true));
}

/// What waking link 1's core did: its count and the factory's.
type Woken = (Option<()>, Option<(u32, u32)>, Option<()>);

#[test]
fn wake_the_component_with_its_needs() {
    let mut root = tree_one_as_two();
    let mut context = cx::<Q1>();
    let woke = wake::<Q1, LinkPath, Core, LinkCore, _, _>(
        &mut root,
        &nitori_hetero::list![PathKey(10), LinkId(1)],
        &mut context,
    );
    let made = root.data.1.0.made;
    let at = KeyAddress::<Conn1, Conn1>::below::<LogicalPath, _, _>(
        PathKey(10),
        KeyAddress::child::<LinkPath, _>(LinkId(1)),
    );
    let after = Q1::link_fields(root.view_root_mut(), &at).map(|fields| (fields.core.rx, made));
    let absent = wake::<Q1, LinkPath, Core, LinkCore, _, _>(
        &mut root,
        &nitori_hetero::list![PathKey(10), LinkId(9)],
        &mut context,
    );
    let one: Woken = (woke, after, absent);
    let mut root = tree_two();
    let mut context = cx::<Q2>();
    let woke = wake::<Q2, LinkPath, Core, LinkCore, _, _>(
        &mut root,
        &nitori_hetero::list![LinkId(1)],
        &mut context,
    );
    let made = root.data.1.1.made;
    let at = KeyAddress::<Conn2, Conn2>::child::<LinkPath, _>(LinkId(1));
    let after = Q2::link_fields(root.view_root_mut(), &at).map(|fields| (fields.core.rx, made));
    let absent = wake::<Q2, LinkPath, Core, LinkCore, _, _>(
        &mut root,
        &nitori_hetero::list![LinkId(9)],
        &mut context,
    );
    let two: Woken = (woke, after, absent);
    same_on_both(one, two, (Some(()), Some((3, 8)), None));
}

#[test]
fn end_with_each_cause() {
    let causes = [EndCause::Reason(&7), EndCause::Above, EndCause::Dropped];
    let mut root = tree_one_as_two();
    let mut context = cx::<Q1>();
    for cause in causes {
        end::<Q1, LinkPath, Core, Planner, _, _>(
            &mut root,
            &nitori_hetero::list![PathKey(10), LinkId(2)],
            &mut context,
            cause,
        )
        .expect("link 2 is there");
    }
    let one = take_log();
    let mut root = tree_two();
    let mut context = cx::<Q2>();
    for cause in causes {
        end::<Q2, LinkPath, Core, Planner, _, _>(
            &mut root,
            &nitori_hetero::list![LinkId(2)],
            &mut context,
            cause,
        )
        .expect("link 2 is there");
    }
    let two = take_log();
    let want: Vec<String> = [
        "end Reason(7) pn=200 rx=0",
        "end Above pn=200 rx=0",
        "end Dropped pn=200 rx=0",
    ]
    .map(String::from)
    .into();
    same_on_both(one, two, want);
}
