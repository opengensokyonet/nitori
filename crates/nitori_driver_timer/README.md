# nitori_driver_timer

The timer component of `nitori_driver`, and the part that keeps it at the
root. It is experimental, builds without the standard library with
`alloc`, and needs the nightly toolchain the repository pins.

A component that is to be woken at an instant sets it in `TimerTable` with
its waker and a priority, `set(at, &waker, p)`; one waker has one instant,
setting it again replaces it, and an instant wakes once. `clear(&waker)`
forgets it. A call at the root sleeps on the composition's clock until the
earliest instant and wakes the components that are due at the priorities
they were set with; the driver itself knows nothing of timers.

`nitori_driver_timer::Part<Q>` keeps the table and that call at the root of
the composition `Q`, with its clock and priority. Add it to the
composition's list of parts. The composition generates the root row and
the timer call's loan. `Part<Q>` has the same type-level number in every
composition; the composition type needs no number.

## Example

Add `nitori_driver_timer::Part<Q>` alongside your own parts and schedule a
component waker through `ViewField::<TimerTable<...>>` (matching the crate
doctest in `src/lib.rs`):

```rust
#![feature(impl_trait_in_assoc_type)]
use core::{
    pin::Pin,
    task::{Context, Waker},
    time::Duration,
};

use nitori_driver::{
    component::{ArgsOf, Build, Component, Part, PartList},
    composition,
    driver::{Driver, ViewField},
    export_needs,
    id::Numbered,
    need::{Pos, View},
    nitori_hetero::{list, list::List0},
    part,
    structure::{KeyAddress, NodeKind},
};
use nitori_driver_timer::{TimerCallPriority, TimerTable};

#[derive(Clone)]
struct Stopped;
impl nitori_clock::MonotonicClock for Stopped {
    type Instant = Duration;
    type Sleep = core::future::Pending<()>;
    fn now(&self) -> Duration { Duration::ZERO }
    fn checked_add(&self, at: Duration, by: Duration) -> Option<Duration> { at.checked_add(by) }
    fn sleep_until(&self, _: Duration) -> Self::Sleep { core::future::pending() }
    fn timer_granularity(&self) -> Duration { Duration::ZERO }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Level(u8);
impl TimerCallPriority for Level {
    const TIMER_CALL: Self = Level(2);
}

#[derive(Numbered)]
struct Conn;
impl NodeKind for Conn {
    type Children = List0;
}

#[derive(Numbered)]
struct Idle;
#[export_needs]
impl<L: PartList<L>> Build<Base, L, Conn> for Idle {
    fn build<P: Pos>(_: &mut (), _: &(), _: &ArgsOf<L>, _: View<'_, List0, P>) -> Self {
        Idle
    }
}
#[export_needs]
impl<L: PartList<L>> Component<Base, L, Conn> for Idle {}

#[derive(Numbered)]
struct Base;
part! {
    impl<L> Part<L> for Base {
        type Args = ();
        components [Conn: [Idle]];
    }
}

type Table = TimerTable<Stopped, Level>;

struct Q;
composition! {
    impl for Q: Conn, Stopped, Level;
    parts [Base, nitori_driver_timer::Part<Q>];
    views { ConnView for Conn; }
}

let mut driver = Driver::<Q>::new(Stopped, (), list![(), ()], Level(0));
driver
    .operate(&KeyAddress::here(), |mut view| {
        let at = view
            .clock
            .checked_add(view.clock.now(), Duration::from_secs(30))
            .unwrap();
        let waker = ViewField::<Idle>::waker(&view);
        ViewField::<Table>::field_mut(&mut view).set(at, &waker, Level(1));
    })
    .unwrap()
    .unwrap();
let _ = Pin::new(&mut driver).poll(&mut Context::from_waker(Waker::noop()));
```

## Architecture & features

It is a package of its own, not part of `nitori_clock`: `nitori_driver`
depends on `nitori_clock`, and the table is a `nitori_driver` component.
The default `std` feature turns on `nitori_driver`'s, so that a driver
with the part can be `Send`.
