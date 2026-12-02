//! The timer component of [`nitori_driver`], and the part that keeps it
//! at the root.
//!
//! A component that is to be woken at an instant sets it in the
//! [`TimerTable`] with its [`ComponentWaker`](nitori_driver::need::ComponentWaker) and the priority to wake
//! it at: [`set(at, &waker, p)`](TimerTable::set). One waker has at most
//! one instant, and setting it again replaces it; a component that waits
//! for several instants sets the earliest. An instant wakes once: when it
//! has come, its entry is gone. [`clear(&waker)`](TimerTable::clear)
//! forgets it before, and a component that sets instants clears its entry
//! when its node ends.
//!
//! The table is an ordinary component. A call next to it, at the root,
//! sleeps on the composition's clock until the earliest instant, wakes
//! every component whose instant has come at the priority it was set
//! with, and sleeps again; a `set` that moves the earliest instant earlier
//! wakes the call to sleep anew, at the priority the composition's
//! priority type gives it ([`TimerCallPriority`]). The driver knows
//! nothing of timers.
//!
//! [`Part<Q>`](Part) keeps the table and the call at the root of the
//! composition `Q`, with its clock and its priority; it is written in the
//! composition's own list of parts:
//!
//! ```
//! #![feature(impl_trait_in_assoc_type)]
//! use core::{pin::Pin, task::{Context, Waker}, time::Duration};
//!
//! use nitori_driver::{
//!     component::{ArgsOf, Build, Component, Part, PartList},
//!     composition, export_needs, part,
//!     driver::{Driver, ViewField},
//!     id::Numbered,
//!     need::{Pos, View},
//!     nitori_hetero::{List, list, list::List0},
//!     structure::{KeyAddress, NodeKind},
//! };
//! use nitori_driver_timer::TimerTable;
//! # #[derive(Clone)]
//! # struct Stopped;
//! # impl nitori_clock::MonotonicClock for Stopped {
//! #     type Instant = Duration;
//! #     type Sleep = core::future::Pending<()>;
//! #     fn now(&self) -> Duration { Duration::ZERO }
//! #     fn checked_add(&self, at: Duration, by: Duration) -> Option<Duration> { at.checked_add(by) }
//! #     fn sleep_until(&self, _: Duration) -> Self::Sleep { core::future::pending() }
//! #     fn timer_granularity(&self) -> Duration { Duration::ZERO }
//! # }
//!
//! #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
//! struct Level(u8);
//! impl nitori_driver_timer::TimerCallPriority for Level {
//!     const TIMER_CALL: Self = Level(2);
//! }
//!
//! #[derive(Numbered)]
//! struct Conn;
//! impl NodeKind for Conn {
//!     type Children = List0;
//! }
//! /// A component that waits for an instant.
//! #[derive(Numbered)]
//! struct Idle;
//! #[export_needs]
//! impl<L: PartList<L>> Build<Base, L, Conn> for Idle {
//!     fn build<P: Pos>(_: &mut (), _: &(), _: &ArgsOf<L>, _: View<'_, List0, P>) -> Self {
//!         Idle
//!     }
//! }
//!
//! #[export_needs]
//! impl<L: PartList<L>> Component<Base, L, Conn> for Idle {}
//! #[derive(Numbered)]
//! struct Base;
//! part! {
//!     impl<L> Part<L> for Base {
//!         type Args = ();
//!         components [Conn: [Idle]];
//!     }
//! }
//!
//! type Table = TimerTable<Stopped, Level>;
//!
//! struct Q;
//! composition! {
//!     impl for Q: Conn, Stopped, Level;
//!     parts [Base, nitori_driver_timer::Part<Q>];
//!     views { ConnView for Conn; }
//! }
//!
//! let mut driver = Driver::<Q>::new(Stopped, (), list![(), ()], Level(0));
//! driver
//!     .operate(&KeyAddress::here(), |mut view| {
//!         let at = view.clock.checked_add(view.clock.now(), Duration::from_secs(30)).unwrap();
//!         let waker = ViewField::<Idle>::waker(&view);
//!         ViewField::<Table>::field_mut(&mut view).set(at, &waker, Level(1));
//!     })
//!     .unwrap()
//!     .unwrap();
//! let _ = Pin::new(&mut driver).poll(&mut Context::from_waker(Waker::noop()));
//! ```
#![no_std]
#![forbid(unsafe_code)]
#![feature(impl_trait_in_assoc_type)]

extern crate alloc;
extern crate self as nitori_driver_timer;

mod fire;
mod part;
mod table;

#[doc(hidden)]
pub use nitori_driver as __driver;

pub use fire::{FireTimers, TimerCallPriority};
pub use part::Part;

#[doc(hidden)]
pub use fire::__nitori_CallKind_FireTimers;
#[doc(hidden)]
pub use part::__nitori_part_Part;
#[doc(hidden)]
pub use table::{__nitori_Build_TimerTable, __nitori_Component_TimerTable};

pub use table::TimerTable;
#[doc(hidden)]
pub use table::TimerTableNumber;
