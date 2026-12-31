//! The budget that schedules a driver's work within one poll.

use crate::clock::ClockSlot;

use crate::call::{ClockOf, Composition, PriorityOf};

/// When a driver poll gives way to the executor.
pub trait PollBudget<Q: Composition>: Default {
    /// A poll with work to do begins, with the current instant or `()` for a clockless driver.
    fn begin(&mut self, now: <ClockOf<Q> as ClockSlot>::Reading);

    /// Whether to handle the next item, at priority `next` and time
    /// `now`, after the work completed in this poll.
    ///
    /// The first item runs after `begin`. Each item and its full batch
    /// of requests run before the next budget check.
    fn go_on(
        &mut self,
        next: PriorityOf<Q>,
        now: <ClockOf<Q> as ClockSlot>::Reading,
        spent: &PollWork,
    ) -> bool;
}

/// Work completed since the start of the current poll.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct PollWork {
    /// Ready items processed, including calls and component wakes.
    pub items: u64,
    /// Requests dispatched in those items' batches.
    pub requests: u64,
    /// Nodes added in those batches.
    pub nodes_added: u64,
    /// Nodes ended in those batches, including their descendants.
    pub nodes_ended: u64,
}

/// Gives way after `N` ready items. A poll with work always runs the
/// first item, including with a limit of zero. The default is `ItemLimit<128>`.
#[derive(Default)]
pub struct ItemLimit<const N: u32>;

impl<Q: Composition, const N: u32> PollBudget<Q> for ItemLimit<N> {
    fn begin(&mut self, _: <ClockOf<Q> as ClockSlot>::Reading) {}

    fn go_on(
        &mut self,
        _: PriorityOf<Q>,
        _: <ClockOf<Q> as ClockSlot>::Reading,
        spent: &PollWork,
    ) -> bool {
        spent.items < u64::from(N)
    }
}
