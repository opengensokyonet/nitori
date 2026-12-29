//! Loom models of call wakes and waits for requests in `nitori_driver`.
#![cfg(test)]

extern crate alloc;

mod atomic_waker;
/// What `wake` takes from `nitori_driver`'s `driver::atomic`.
mod atomic {
    pub(super) use loom::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, fence};

    pub(super) use crate::atomic_waker::AtomicWaker;
}
#[allow(dead_code, reason = "the models do not end or reuse nodes")]
#[path = "../../../crates/nitori_driver/src/driver/wake.rs"]
mod wake;

mod driver {
    pub(crate) use crate::wake::{CallWaker, SettleSlot};
    use std::{
        sync::{Arc, atomic::AtomicBool},
        task::Waker,
    };

    // These models use immediate delivery only.
    pub(crate) enum OuterWake {}
    impl OuterWake {
        pub(crate) fn branch(&mut self, _: Waker) {
            match *self {}
        }
        pub(crate) fn retire_branch(&mut self, _: Waker) {
            match *self {}
        }
        pub(crate) fn resume_after_branches(&mut self, _: Arc<CallWaker>) -> Arc<AtomicBool> {
            match *self {}
        }
    }
}
#[allow(dead_code, reason = "the models exercise only the waits of a loan")]
#[path = "../../../crates/nitori_driver/src/call/host.rs"]
mod host;
mod settle;

use std::{
    sync::Arc,
    task::{Wake, Waker},
};

use loom::{
    sync::atomic::{
        AtomicBool, AtomicUsize,
        Ordering::{AcqRel, Relaxed, SeqCst},
    },
    thread,
};
use wake::{CallWaker, NodeHead, Shared};

/// A task that polls the driver or a branch.
struct Task {
    woken: AtomicBool,
}
impl Wake for Task {
    fn wake(self: Arc<Self>) {
        self.wake_by_ref();
    }
    fn wake_by_ref(self: &Arc<Self>) {
        self.woken.swap(true, AcqRel);
    }
}
fn task() -> Arc<Task> {
    Arc::new(Task {
        woken: AtomicBool::new(false),
    })
}

/// A call: how far another thread has got, and how far the driver saw it.
struct Call {
    node: usize,
    bit: u64,
    written: Arc<AtomicUsize>,
    seen: usize,
}

struct Driver {
    shared: Arc<Shared>,
    heads: Vec<Arc<NodeHead>>,
    calls: Vec<Call>,
}
impl Driver {
    /// A driver of calls, each at a node and a place of its own there.
    fn new(nodes: usize, places: &[(usize, u32)]) -> Self {
        Self {
            shared: Arc::default(),
            heads: (0..nodes).map(|id| Arc::new(NodeHead::new(id))).collect(),
            calls: places
                .iter()
                .map(|&(node, place)| Call {
                    node,
                    bit: 1 << place,
                    written: Arc::new(AtomicUsize::new(0)),
                    seen: 0,
                })
                .collect(),
        }
    }

    /// Advances what `call` waits for and wakes it, `times` times, on a
    /// thread of its own.
    fn wake_elsewhere(&self, call: usize, times: usize) -> thread::JoinHandle<()> {
        let call = &self.calls[call];
        let written = call.written.clone();
        let waker = Waker::from(Arc::new(CallWaker::new(
            self.shared.clone(),
            self.heads[call.node].clone(),
            call.bit,
        )));
        thread::spawn(move || {
            for step in 1..=times {
                written.store(step, Relaxed);
                waker.wake_by_ref();
            }
        })
    }

    /// The beginning of `Core::poll_round`, and its look at the marks.
    fn poll(&mut self, task: &Arc<Task>) {
        self.shared.begin_poll(&Waker::from(task.clone()));
        let mut ids = Vec::new();
        self.shared
            .take(|id| self.heads.get(id).map(|head| &**head), &mut ids);
        for id in ids {
            let bits = self.heads[id].marks.swap(0, SeqCst);
            for call in &mut self.calls {
                if call.node == id && bits & call.bit != 0 {
                    call.seen = call.written.load(Relaxed);
                }
            }
        }
    }

    /// Polls with `task` for as long as it is woken, once the threads are
    /// done, and expects every call to have been seen at `step`.
    fn finish(mut self, task: &Arc<Task>, threads: Vec<thread::JoinHandle<()>>, step: usize) {
        for thread in threads {
            thread.join().unwrap();
        }
        while task.woken.swap(false, AcqRel) {
            self.poll(task);
        }
        for call in &self.calls {
            assert_eq!(call.seen, step, "a wake is lost");
        }
    }
}

/// Two calls woken on two threads while another task takes the driver over.
fn two_calls(nodes: usize, places: [(usize, u32); 2]) {
    loom::model(move || {
        let mut driver = Driver::new(nodes, &places);
        driver.poll(&task());
        let threads = vec![driver.wake_elsewhere(0, 1), driver.wake_elsewhere(1, 1)];
        let last = task();
        driver.poll(&last);
        driver.finish(&last, threads, 1);
    });
}

#[test]
fn two_calls_of_one_node_wake_the_task_that_polled_last() {
    two_calls(1, [(0, 0), (0, 1)]);
}

#[test]
fn calls_of_two_nodes_wake_the_task_that_polled_last() {
    two_calls(2, [(0, 0), (1, 0)]);
}

#[test]
fn a_call_woken_twice_wakes_the_task_that_polled_last() {
    loom::model(|| {
        let mut driver = Driver::new(1, &[(0, 0)]);
        driver.poll(&task());
        let threads = vec![driver.wake_elsewhere(0, 2)];
        driver.poll(&task());
        let last = task();
        driver.poll(&last);
        driver.finish(&last, threads, 2);
    });
}

#[test]
fn a_call_woken_twice_wakes_the_one_task_that_polls() {
    loom::model(|| {
        let mut driver = Driver::new(1, &[(0, 0)]);
        let only = task();
        driver.poll(&only);
        let threads = vec![driver.wake_elsewhere(0, 2)];
        for _ in 0..2 {
            only.woken.swap(false, AcqRel);
            driver.poll(&only);
        }
        driver.finish(&only, threads, 2);
    });
}
