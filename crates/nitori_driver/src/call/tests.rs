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

use super::{Composition, ContextOf, RootMut, context};
use crate::component::Held;
use crate::{
    composition,
    driver::operation_step,
    structure::{KeyAddress, resolve_node},
    test_fixtures::{
        fixtures::{
            self as fixture_kinds, Congestion, Conn1, Conn2, ConnCore, Core, Credit, Entry, Keys,
            LinkCore, LinkId, LinkLimit, LinkPath, LogicalPath, Loss, PathKey, Planner, Recovery,
            RecoveryFactory, SentRecords, TestClock, Watch,
        },
        parts::*,
    },
};
use link::{LinkFields, LinkLoans};
use nitori_hetero::list_pat;

pub(crate) mod calls;
pub(crate) mod contributed;
mod entries;
mod generic;
pub(crate) mod link;
mod ready;
mod requests;
mod start;

const _: () = {
    const fn assert_unwind_safe<T: core::panic::UnwindSafe + core::panic::RefUnwindSafe>() {}
    assert_unwind_safe::<super::Settle>();
};

pub(crate) mod one {
    use super::*;

    /// Structure one, composed.
    pub struct Q1;

    composition! {
        impl for Q1: Conn1, TestClock, u8;
        parts [Core, Loss, Watch];
        views {
            pub ConnOneView for Conn1;
            pub PathView for LogicalPath under Conn1 key PathKey;
            pub EntryView for Entry under LogicalPath key LinkId;
            pub LinkView for LinkPath under LogicalPath key LinkId;
            pub RecoveryView for Recovery under LinkPath key ();
        }
        handlers [Conn1: fixture_kinds::Closing];
        scoped {
            [PtoFields] on [LinkPath] needs [
                nitori_hetero::List![
                    crate::need::Clock<TestClock>,
                    crate::need::Wakes<u8>,
                    crate::need::Ref<RecoveryFactory>,
                    crate::need::Under<LinkCore, nitori_hetero::List![
                        crate::need::Mut<Congestion>,
                        crate::need::WakerOf<Congestion>
                    ]>
                ]
            ];
        }
    }

    impl LinkLoans for Q1 {
        fn link_fields<'a>(
            root: RootMut<'a, Self>,
            at: &KeyAddress<Conn1, LinkPath>,
        ) -> Option<LinkFields<'a>> {
            let address = resolve_node(&root, at.route())?;
            let path =
                operation_step::<Conn1, LogicalPath, _, _>(root.into_parts(), address, false)?;
            let link = operation_step::<LogicalPath, LinkPath, _, _>(path.child, path.below, true)?;
            let list_pat![recovery] = link.child.children.into_mut();
            Some(LinkFields {
                planner: &mut link.child.data.component_1,
                core: &mut link.child.data.component_0,
                sent: &mut link.data.component_0,
                congestion: recovery.as_mut().map(|node| &mut node.data.component_0),
            })
        }
    }

    pub(crate) fn factory_made(data: &ConnOneViewStorage<ConnCore, Keys, RecoveryFactory>) -> u32 {
        data.component_2.made
    }

    pub(crate) fn link_counters(
        data: &LinkViewStorage<LinkCore, Planner, Held<Rtt>>,
    ) -> (u32, u64, u32) {
        (
            data.component_0.rx,
            data.component_1.next_pn,
            data.component_2.0.samples,
        )
    }

    pub(crate) fn in_flight(data: &RecoveryViewStorage<Congestion>) -> u32 {
        data.component_0.in_flight
    }
}
pub use one::{ConnOneView, Q1};

pub(crate) mod two {
    use super::*;

    /// Structure two, composed.
    pub struct Q2;

    composition! {
        impl for Q2: Conn2, TestClock, u8;
        parts [Core, Loss, Watch];
        views {
            pub ConnTwoView for Conn2;
            pub EntryView for Entry under Conn2 key LinkId;
            pub ConnTwoLinkView for LinkPath under Conn2 key LinkId;
            pub RecoveryView for Recovery under LinkPath key ();
        }
        handlers [Conn2: fixture_kinds::Closing];
        scoped {
            [PtoFields] on [LinkPath] needs [
                nitori_hetero::List![
                    crate::need::Clock<TestClock>,
                    crate::need::Wakes<u8>,
                    crate::need::Ref<RecoveryFactory>,
                    crate::need::Under<LinkCore, nitori_hetero::List![
                        crate::need::Mut<Congestion>,
                        crate::need::WakerOf<Congestion>
                    ]>
                ]
            ];
        }
    }

    impl LinkLoans for Q2 {
        fn link_fields<'a>(
            root: RootMut<'a, Self>,
            at: &KeyAddress<Conn2, LinkPath>,
        ) -> Option<LinkFields<'a>> {
            let address = resolve_node(&root, at.route())?;
            let link = operation_step::<Conn2, LinkPath, _, _>(root.into_parts(), address, true)?;
            let list_pat![recovery] = link.child.children.into_mut();
            Some(LinkFields {
                planner: &mut link.child.data.component_1,
                core: &mut link.child.data.component_0,
                sent: &mut link.data.component_2,
                congestion: recovery.as_mut().map(|node| &mut node.data.component_0),
            })
        }
    }

    pub(crate) fn factory_made(
        data: &ConnTwoViewStorage<ConnCore, Keys, SentRecords, RecoveryFactory>,
    ) -> u32 {
        data.component_3.made
    }

    pub(crate) fn link_counters(
        data: &ConnTwoLinkViewStorage<LinkCore, Planner, Held<Rtt>>,
    ) -> (u32, u64, u32) {
        (
            data.component_0.rx,
            data.component_1.next_pn,
            data.component_2.0.samples,
        )
    }

    pub(crate) fn in_flight(data: &RecoveryViewStorage<Congestion>) -> u32 {
        data.component_0.in_flight
    }
}
pub use two::{ConnTwoView, Q2};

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
    use crate::driver::{CallWaker, NodeHead};
    use alloc::sync::Arc;
    let call = CallWaker::new(Arc::default(), Arc::new(NodeHead::new(0)), 1);
    crate::call::HostedCall::new(p, Arc::new(call)).host
}

/// A context of a poll whose waker does nothing.
pub fn noop() -> Context<'static> {
    Context::from_waker(Waker::noop())
}
