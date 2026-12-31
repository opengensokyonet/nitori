//! The timer table and its part on a structure of leaves with alarms.
#![feature(impl_trait_in_assoc_type)]
mod common;

use std::time::Duration;

use nitori_driver::driver::{Driver, ViewField};

use common::*;

const fn s(n: u64) -> Duration {
    Duration::from_secs(n)
}

fn wake(d: &mut Driver<AlarmDriver>, id: u32, priority: Level) {
    d.operate(&leaf(id), |view| {
        view.wakes.wake(&ViewField::<Alarm>::waker(&view), priority)
    })
    .unwrap()
    .unwrap();
}

#[test]
fn a_set_instant_wakes_its_component_at_its_priority() {
    let clock = FakeClock::default();
    let (mut d, w) = driver(&clock, &[1, 2, 3]);
    set(&mut d, 1, s(5), Level::Low);
    set(&mut d, 2, s(5), Level::High);
    set(&mut d, 3, s(5), Level::Mid);
    poll(&mut d, &w);
    assert_eq!(woken(), [0u32; 0]);
    clock.advance(s(4));
    poll(&mut d, &w);
    assert_eq!(woken(), [0u32; 0]);
    clock.advance(s(5));
    poll(&mut d, &w);
    assert_eq!(woken(), [2, 3, 1]);
    // once only
    clock.advance(s(9));
    poll(&mut d, &w);
    assert_eq!(woken(), [0u32; 0]);
}

#[test]
fn a_set_earlier_rearms_the_timer() {
    let clock = FakeClock::default();
    let (mut d, w) = driver(&clock, &[1, 2]);
    set(&mut d, 1, s(10), Level::Low);
    poll(&mut d, &w);
    assert_eq!(clock.made(), [s(10)]);
    set(&mut d, 2, s(5), Level::Low);
    poll(&mut d, &w);
    assert_eq!(clock.made(), [s(5)]);
    // a later one does not
    set(&mut d, 2, s(7), Level::Low);
    poll(&mut d, &w);
    assert_eq!(clock.made(), [Duration::ZERO; 0]);
    clock.advance(s(5));
    poll(&mut d, &w);
    assert_eq!(woken(), [0u32; 0]);
    assert_eq!(clock.made(), [s(7)]);
    clock.advance(s(7));
    poll(&mut d, &w);
    assert_eq!(woken(), [2]);
    assert_eq!(clock.made(), [s(10)]);
    clock.advance(s(10));
    poll(&mut d, &w);
    assert_eq!(woken(), [1]);
    assert_eq!(clock.made(), [Duration::ZERO; 0]);
}

#[test]
fn a_cleared_instant_wakes_nothing() {
    let clock = FakeClock::default();
    let (mut d, w) = driver(&clock, &[1, 2]);
    set(&mut d, 1, s(5), Level::Low);
    set(&mut d, 2, s(6), Level::Low);
    poll(&mut d, &w);
    clear(&mut d, 1);
    clock.advance(s(6));
    poll(&mut d, &w);
    assert_eq!(woken(), [2]);
}

#[test]
fn a_second_set_of_one_waker_replaces_the_first() {
    let clock = FakeClock::default();
    let (mut d, w) = driver(&clock, &[1]);
    set(&mut d, 1, s(5), Level::Low);
    set(&mut d, 1, s(8), Level::Low);
    poll(&mut d, &w);
    clock.advance(s(5));
    poll(&mut d, &w);
    assert_eq!(woken(), [0u32; 0]);
    clock.advance(s(8));
    poll(&mut d, &w);
    assert_eq!(woken(), [1]);
}

#[test]
fn a_set_already_due_wakes_on_the_next_poll() {
    let clock = FakeClock::default();
    clock.advance(s(3));
    let (mut d, w) = driver(&clock, &[1]);
    set(&mut d, 1, s(2), Level::High);
    poll(&mut d, &w);
    assert_eq!(woken(), [1]);
}

#[test]
fn a_timer_ended_before_the_reading_wakes_what_it_was_for() {
    let clock = FakeClock::default();
    let (mut d, w) = driver(&clock, &[1, 2]);
    set(&mut d, 1, s(5), Level::Low);
    set(&mut d, 2, s(8), Level::Low);
    poll(&mut d, &w);
    assert_eq!(clock.made(), [s(5)]);
    // the timer for 5 ends while the reading is still 0
    clock.end_early();
    poll(&mut d, &w);
    assert_eq!(woken(), [1]);
    assert_eq!(clock.made(), [s(8)]);
}

#[test]
fn a_higher_instant_set_into_a_low_table_goes_before_mid_work() {
    let clock = FakeClock::default();
    let (mut d, w) = driver(&clock, &[1, 2, 4]);
    set(&mut d, 1, s(10), Level::Low);
    poll(&mut d, &w);
    // leaf 4 is woken at mid; leaf 2 is set already due at high: the call
    // is woken at its own priority, high, and wakes leaf 2 at high
    wake(&mut d, 4, Level::Mid);
    set(&mut d, 2, s(0), Level::High);
    poll(&mut d, &w);
    assert_eq!(woken(), [2, 4]);
}

#[test]
fn a_driver_with_the_part_is_send() {
    fn send<T: Send>() {}
    send::<Driver<AlarmDriver>>();
}

#[test]
fn an_external_loan_arms_the_owner_through_the_ancestor_table() {
    use nitori_driver::{
        need::{Clock, Mut, WakerOf},
        nitori_hetero::{List, list_pat},
    };

    let clock = FakeClock::default();
    let (mut d, task) = driver(&clock, &[7]);
    d.lend::<Leaf, List![Mut<Table>, Clock<FakeClock>, WakerOf<Alarm>], _>(
        &leaf(7),
        |list_pat![table, time, alarm]| {
            table.set(
                time.checked_add(time.now(), s(3)).unwrap(),
                &alarm,
                Level::High,
            );
        },
    )
    .unwrap()
    .unwrap();
    poll(&mut d, &task);
    assert!(woken().is_empty());
    clock.advance(s(3));
    poll(&mut d, &task);
    assert_eq!(woken(), [7]);
}
