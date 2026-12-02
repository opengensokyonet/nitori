//! Calls composed on the two structures of the lending's checks: one
//! `#[call]` function on both, the start a new node's calls take, a call
//! that waits, a contributed capability through a bound of the
//! composition, requests put in, and the other entries of the pack.
#![allow(
    dead_code,
    reason = "the fixture uses only some fields of each full view"
)]
use core::{
    task::{Context, Waker},
    time::Duration,
};

use nitori_hetero::List;

use super::{Composition, ContextOf, context};
use crate::component::Held;
use crate::{
    __migration_composition,
    test_fixtures::{
        fixtures::{
            Congestion, Conn1, Conn2, ConnCore, Core, Credit, Entry, Keys, LinkCore, LinkId,
            LinkLimit, LinkPath, LogicalPath, Loss, Parts, Planner, Recovery, RecoveryFactory,
            SentRecords, TestClock, Watch,
        },
        parts::{EndingAtConn, EndingAtLink, Rtt, StartedAtConn, StartedAtLink},
    },
};
use construct::{BuildEntry, BuildLink, BuildPath, BuildRecovery};

mod calls;
mod construct;
pub(crate) mod contributed;
mod entries;
mod generic;
pub(crate) mod link;
mod ready;
mod requests;
mod start;

macro_rules! connection_fields {
    ([$($callback:tt)+] ($($state:tt)*) (core)) => {
        $($callback)+! { $($state)* => [conn_core: ConnCore, keys: Keys] }
    };
    ([$($callback:tt)+] ($($state:tt)*) (loss_one)) => {
        $($callback)+! { $($state)* => [recovery_factory: RecoveryFactory] }
    };
    ([$($callback:tt)+] ($($state:tt)*) (loss_two)) => {
        $($callback)+! { $($state)* => [sent_records: SentRecords, recovery_factory: RecoveryFactory] }
    };
    ([$($callback:tt)+] ($($state:tt)*) (link)) => {
        $($callback)+! { $($state)* => [link_core: LinkCore, planner: Planner] }
    };
    ([$($callback:tt)+] ($($state:tt)*) (watch)) => {
        $($callback)+! { $($state)* => [rtt: crate::component::Held<Rtt>] }
    };
    ([$($callback:tt)+] ($($state:tt)*) (entries)) => {
        $($callback)+! { $($state)* => [credit: Credit, limit: LinkLimit] }
    };
    ([$($callback:tt)+] ($($state:tt)*) (sent)) => {
        $($callback)+! { $($state)* => [sent_records: SentRecords] }
    };
    ([$($callback:tt)+] ($($state:tt)*) (recovery)) => {
        $($callback)+! { $($state)* => [congestion: Congestion] }
    };
    (operations [$($callback:tt)+] ($($state:tt)*)
        ($root:ty, $root_view:ident, $link_view:ident, [$($above:ident).+], $sent_kind:ty, $sent_view:ident)
    ) => {
        $($callback)+! { $($state)* => [
            component [ConnState] [ConnLoan] owner [Core] state [ConnCore]
                on [$root] from [$root_view<'a>] {
                    lend ConnFields { mut conn_core: ConnCore }
                }
            component [KeysState] [KeysLoan] owner [Core] state [Keys]
                on [$root] from [$root_view<'a>] {
                    lend KeysFields { mut keys: Keys }
                }
            component [FactoryState] [FactoryLoan] owner [Loss] state [RecoveryFactory]
                on [$root] from [$root_view<'a>] {
                    lend FactoryFields { mut recovery_factory: RecoveryFactory }
                }
            component [SentState] [SentLoan] owner [Loss] state [SentRecords]
                on [$sent_kind] from [$sent_view<'a>] {
                    lend SentFields { mut sent_records: SentRecords }
                }
            component [CreditState] [CreditLoan] owner [Core] state [Credit]
                on [Entry] from [EntryView<'a>] {
                    lend CreditFields { mut credit: Credit }
                }
            component [LimitState] [LimitLoan] owner [Core] state [LinkLimit]
                on [Entry] from [EntryView<'a>] {
                    lend LimitFields { mut limit: LinkLimit }
                }
            component [CoreState] [CoreLoan] owner [Core] state [LinkCore]
                on [LinkPath] from [$link_view<'a>] {
                    lend CoreFields {
                        mut link_core: LinkCore,
                        ref $($above).+.keys: Keys,
                        mut $($above).+.recovery_factory: RecoveryFactory,
                    }
                }
            component [PlannerState] [PlannerLoan] owner [Core] state [Planner]
                on [LinkPath] from [$link_view<'a>] {
                    lend PlannerFields { mut planner: Planner, ref link_core: LinkCore }
                }
            component [RttState] [RttLoan] owner [Watch] state [Held<Rtt>]
                on [LinkPath] from [$link_view<'a>] {
                    lend RttFields { mut rtt: Held<Rtt> }
                }
            component [RecoveryState] [RecoveryLoan] owner [Loss] state [Congestion]
                on [Recovery] from [RecoveryView<'a>] {
                    lend RecoveryFields { mut congestion: Congestion }
                }
            lifecycle started [StartLink] [StartLinkLoan] on [LinkPath] from [$link_view<'a>] {
                [StartedAtConn] report StartedConnFields {
                    mut $($above).+.conn_core: ConnCore, copy key: LinkId,
                }
                [StartedAtLink] report_local StartedLinkFields { ref planner: Planner }
            }
            lifecycle ending [EndLink] [EndLinkLoan] on [LinkPath] from [$link_view<'a>] {
                [EndingAtConn] report EndedConnFields {
                    ref link_core: LinkCore, mut $($above).+.conn_core: ConnCore,
                }
                [EndingAtLink] report_local EndedLinkFields { ref planner: Planner }
            }
        ] }
    };
    ([$($callback:tt)+] ($($state:tt)*) (empty)) => {
        $($callback)+! { $($state)* => [] }
    };
}

pub(crate) use connection_fields;

mod one {
    use super::*;

    /// Structure one, composed.
    pub struct Q1;

    __migration_composition! {
        impl for Q1: Conn1, Parts, TestClock, u8;
        pub root_view ConnOneView, ConnOneWakers {
            [connection_fields](core), [connection_fields](loss_one), [connection_fields](empty),
        }
        pub operations ConnOneOperations {
            [connection_fields](Conn1, ConnOneView, LinkView, [parent.parent], LogicalPath, PathView),
        }
        node_views {
            pub PathView, PathWakers for [LogicalPath] via [[Conn1 => LogicalPath; ConnOneView]] {
                [connection_fields](empty), [connection_fields](sent), [connection_fields](empty),
            }
            pub EntryView, EntryWakers for [Entry]
            via [[Conn1 => LogicalPath; ConnOneView] [LogicalPath => Entry; PathView]] {
                [connection_fields](entries), [connection_fields](empty), [connection_fields](empty),
            }
            pub LinkView, LinkWakers for [LinkPath] key [LinkId]
            via [[Conn1 => LogicalPath; ConnOneView] [LogicalPath => LinkPath; PathView]] {
                [connection_fields](link), [connection_fields](empty), [connection_fields](watch),
            }
            pub RecoveryView, RecoveryWakers for [Recovery]
            via [[Conn1 => LogicalPath; ConnOneView] [LogicalPath => LinkPath; PathView] [LinkPath => Recovery; LinkView]] {
                [connection_fields](empty), [connection_fields](recovery), [connection_fields](empty),
            }
        }
        kind_tables pub Pack, Tables {
            conn: Conn1 [(), ()] components [ConnState, KeysState, FactoryState],
            path: LogicalPath [(), ()] components [SentState] build [BuildPath],
            entry: Entry [(), ()] components [CreditState, LimitState] build [BuildEntry],
            link: LinkPath [StartLink, EndLink]
                components [CoreState, PlannerState, RttState] build [BuildLink],
            recovery: Recovery [(), ()] components [RecoveryState] build [BuildRecovery],
        }
    }
}
pub use one::{ConnOneView, Q1};

mod two {
    use super::*;

    /// Structure two, composed.
    pub struct Q2;

    __migration_composition! {
        impl for Q2: Conn2, Parts, TestClock, u8;
        pub root_view ConnTwoView, ConnTwoWakers {
            [connection_fields](core), [connection_fields](loss_two), [connection_fields](empty),
        }
        pub operations ConnTwoOperations {
            [connection_fields](Conn2, ConnTwoView, ConnTwoLinkView, [parent], Conn2, ConnTwoView),
        }
        node_views {
            pub EntryView, EntryWakers for [Entry] via [[Conn2 => Entry; ConnTwoView]] {
                [connection_fields](entries), [connection_fields](empty), [connection_fields](empty),
            }
            pub ConnTwoLinkView, ConnTwoLinkWakers for [LinkPath] key [LinkId]
            via [[Conn2 => LinkPath; ConnTwoView]] {
                [connection_fields](link), [connection_fields](empty), [connection_fields](watch),
            }
            pub RecoveryView, RecoveryWakers for [Recovery]
            via [[Conn2 => LinkPath; ConnTwoView] [LinkPath => Recovery; ConnTwoLinkView]] {
                [connection_fields](empty), [connection_fields](recovery), [connection_fields](empty),
            }
        }
        kind_tables pub Pack, Tables {
            conn: Conn2 [(), ()] components [ConnState, KeysState, SentState, FactoryState],
            entry: Entry [(), ()] components [CreditState, LimitState] build [BuildEntry],
            link: LinkPath [StartLink, EndLink]
                components [CoreState, PlannerState, RttState] build [BuildLink],
            recovery: Recovery [(), ()] components [RecoveryState] build [BuildRecovery],
        }
    }
}
pub use two::{ConnTwoLinkView, ConnTwoView, Q2};

/// The core's calls at a link path, in the order they start.
pub type CoreLinkCalls = List![
    calls::Sending,
    calls::BudgetA,
    calls::Waiting,
    calls::Closing,
    contributed::Receiving,
];
/// The loss part's calls at a link path.
pub type LossLinkCalls = List![calls::BudgetB];

/// The context of a lending under `Q`, read at one second, with empty
/// boxes.
pub fn cx<Q: Composition<Clock = TestClock>>() -> ContextOf<Q> {
    context::<Q>(
        TestClock {
            last: Duration::from_secs(10),
        },
        Duration::from_secs(1),
    )
}

/// What the driver keeps of a call, for a call polled with no driver:
/// woken at `p`, on a head of its own.
pub fn host(p: u8) -> crate::call::CallHost<u8> {
    crate::call::CallHost::new(p, alloc::sync::Arc::new(crate::driver::NodeHead::new(0)), 1)
}

/// A context of a poll whose waker does nothing.
pub fn noop() -> Context<'static> {
    Context::from_waker(Waker::noop())
}
