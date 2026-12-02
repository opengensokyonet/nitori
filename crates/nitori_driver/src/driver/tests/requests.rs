//! Requests: handled after the lending that put them in, in the order
//! they were put in across the kinds; one for a node that is not there is
//! dropped.
use alloc::vec;

use nitori_hetero::list;

use super::{
    core,
    fixture::{Ask, Leaf, Level, QT, Step, TopAsk, clock, notes},
    outer, poll,
};
use crate::driver::Driver;

#[test]
fn in_the_order_put_in_across_the_kinds() {
    notes();
    let mut d = Driver::<QT>::new(clock(), (), list![()], Level::Low);
    core(&mut d)
        .add::<Leaf, _>(
            nitori_hetero::list![1],
            vec![Step::Ask(vec![
                Ask::Leaf(1, 1),
                Ask::Top(TopAsk::Note(2)),
                Ask::Leaf(8, 3),
                Ask::Top(TopAsk::Note(4)),
                Ask::Leaf(1, 5),
            ])],
            Level::Low,
        )
        .unwrap();
    let (_, w) = outer();
    let _ = poll(&mut d, &w);
    let c = core(&mut d);
    // the top is kind 0, a leaf kind 1; leaf 8 is not there
    assert_eq!(
        c.trace,
        [
            (0, 1, true),
            (1, 0, true),
            (2, 1, false),
            (3, 0, true),
            (4, 1, true)
        ]
    );
}

#[test]
fn request_order_restarts_after_a_batch_near_the_limit() {
    use crate::{call::RootOf, request::NodeRequest, structure::KeyAddress};

    let mut d = Driver::<QT>::new(clock(), (), list![()], Level::Low);
    core(&mut d).cx.order = u64::MAX - 1;
    let root = KeyAddress::<RootOf<QT>, RootOf<QT>>::here();
    for note in [1, 2] {
        d.operate(&root, |view| {
            view.requests
                .push(NodeRequest::new(root.clone(), TopAsk::Note(note)));
        })
        .unwrap();
    }
    assert_eq!(core(&mut d).trace, [(u64::MAX - 1, 0, true), (0, 0, true)]);
}
