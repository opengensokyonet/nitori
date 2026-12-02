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
//!     call::{NoNeeds, PartsOf},
//!     component::{ArgsOf, Build, Component, Part, PartList},
//!     composition,
//!     driver::Driver,
//!     id::Numbered,
//!     need::{EmptyPos, Pos, View},
//!     nitori_hetero::{List, list, list::List0, list_pat},
//!     structure::{KeyAddress, NodeKind, Share},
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
//! impl<L: PartList<L>> Build<Base, L, Conn> for Idle {
//!     type BuildNeeds = List0;
//!     fn build<P: Pos>(_: &mut (), _: &(), _: &ArgsOf<L>, _: View<'_, List0, P>) -> Self {
//!         Idle
//!     }
//! }
//!
//! impl<L: PartList<L>> Component<Base, L, Conn> for Idle {
//!     type Needs = List0;
//! }
//! #[derive(Numbered)]
//! struct Base;
//! impl<L> Part<L> for Base {
//!     type Args = ();
//!     type Shares = List![Share<Conn, List![Idle]>];
//! }
//!
//! type Timers = nitori_driver_timer::Part<Q>;
//! type Table = TimerTable<Stopped, Level>;
//!
//! macro_rules! base_share {
//!     ([$($callback:tt)+] ($($state:tt)*) ()) => {
//!         $($callback)+! { $($state)* => [idle: Idle] }
//!     };
//!     (operations [$($callback:tt)+] ($($state:tt)*) ()) => {
//!         $($callback)+! { $($state)* => [
//!             component [IdleState] [IdleLoan] owner [Base] state [Idle]
//!                 on [Conn] from [ConnView<'a>] output [list] {
//!                     lend IdleFields { mut idle: Idle }
//!                 }
//!             component [TimerState] [TimerLoan] owner [Timers] state [Table]
//!                 on [Conn] from [ConnView<'a>] output [list] {
//!                     lend TimerFields { mut timers: Table }
//!                 }
//!             build root [BuildConn] on [Conn] {
//!                 |start, args| {
//!                     let list_pat![idle_args, timer_args] = args;
//!                     let idle = <Idle as Build<Base, PartsOf<Q>, Conn>>::build::<EmptyPos>(
//!                         start, idle_args, args, List0,
//!                     );
//!                     let timers = <Table as Build<Timers, PartsOf<Q>, Conn>>::build::<EmptyPos>(
//!                         start, timer_args, args, List0,
//!                     );
//!                     ConnStorage::from_fields(idle, timers)
//!                 }
//!             }
//!         ] }
//!     };
//! }
//!
//! struct Q;
//! composition! {
//!     impl for Q: Conn, List![Base, Timers], Stopped, Level;
//!     root_view ConnView, ConnWakers from ConnStorage {
//!         [base_share](),
//!         [nitori_driver_timer::__timer_root_view](Q),
//!     }
//!     operations ConnOperations { [base_share](), [nitori_driver_timer::__timer_operations](Q) }
//!     component_rows ConnRows {
//!         ConnStorage for [Conn] {
//!             [base_share](),
//!             [nitori_driver_timer::__timer_root_view](Q),
//!         }
//!     }
//!     kind_tables ConnPack, ConnTables {
//!         conn: Conn [(), ()] handler [NoNeeds] components [IdleState, TimerState],
//!     }
//!     root_build [BuildConn]
//! }
//!
//! let mut driver = Driver::<Q>::new(Stopped, (), list![(), ()], Level(0));
//! driver
//!     .operate(&KeyAddress::here(), |ConnView { timers, clock, wakers, .. }| {
//!         let at = clock.checked_add(clock.now(), Duration::from_secs(30)).unwrap();
//!         timers.set(at, &wakers.idle, Level(1));
//!     })
//!     .unwrap()
//!     .unwrap();
//! let _ = Pin::new(&mut driver).poll(&mut Context::from_waker(Waker::noop()));
//! ```
#![no_std]
#![forbid(unsafe_code)]
#![feature(impl_trait_in_assoc_type)]

extern crate alloc;

mod fire;
mod part;
mod table;

#[doc(hidden)]
pub use nitori_driver as __driver;

#[doc(hidden)]
pub use fire::TimerNeeds;
pub use fire::{FireTimers, TimerCallPriority};
pub use part::Part;
#[doc(hidden)]
pub use part::TimerPoll;

pub use table::TimerTable;
#[doc(hidden)]
pub use table::TimerTableNumber;
