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
composition's list of parts, include the timer field in the root view and
component row, and register the timer poll in `operations`. Declare the
timer table's component loan and list it in the root's `kind_tables` row.

```rust,ignore
use nitori_driver::{call::NoNeeds, composition, nitori_hetero::List};
use nitori_driver_timer::TimerTable;

type Timers = nitori_driver_timer::Part<Conn>;
type Table = TimerTable<SysClock, ConnPriority>;

macro_rules! timer_state {
    (operations [$($callback:tt)+] ($($state:tt)*) ()) => {
        $($callback)+! { $($state)* => [
            component [TimerState] [TimerLoan] owner [Timers] state [Table]
                on [ConnRoot] from [ConnView<'a>] output [list] {
                    lend TimerFields { mut timers: Table }
                }
        ] }
    };
}

composition! {
    impl for Conn: ConnRoot, List![Base, Timers], SysClock, ConnPriority;
    root_view ConnView, ConnWakers from ConnStorage {
        [base_share](), [nitori_driver_timer::__timer_root_view](Conn),
    }
    operations ConnOperations {
        [base_share](), [timer_state](), [nitori_driver_timer::__timer_operations](Conn),
    }
    component_rows ConnRows {
        ConnStorage for [ConnRoot] {
            [base_share](), [nitori_driver_timer::__timer_root_view](Conn),
        }
    }
    kind_tables ConnPack, ConnTables {
        conn: ConnRoot [(), ()] handler [NoNeeds] components [BaseState, TimerState],
    }
    root_build [BuildConn]
}
```

The [crate example](src/lib.rs) defines the component loans and root
constructor and shows how to set a timer through the root view.
`Part<Q>` has the same type-level number in every composition. The
composition type needs no number.

It is a package of its own, not part of `nitori_clock`: `nitori_driver`
depends on `nitori_clock`, and the table is a `nitori_driver` component.
The default `std` feature turns on `nitori_driver`'s, so that a driver
with the part can be `Send`.
