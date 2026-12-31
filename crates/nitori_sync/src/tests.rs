use super::*;
#[cfg(feature = "std")]
use std::{panic, sync::Mutex, thread};

fn increment(state: &impl SharedState<State = u32>) {
    state.with(|count| *count += 1);
}

fn read(state: &impl SharedState<State = u32>) -> u32 {
    state.with(|count| *count)
}

#[test]
fn every_wrapper_of_a_cell_reaches_the_same_state() {
    let mut cell = RefCell::new(0);
    increment(&cell);
    increment(&&cell);
    increment(&&mut cell);
    let mut exclusive = &mut cell;
    <&mut RefCell<u32> as MutState>::with_mut(&mut exclusive, |count| *count += 1);
    assert_eq!(read(&cell), 4);
    let shared = Rc::new(cell);
    increment(&shared);
    assert_eq!(read(&shared), 5);
}

#[test]
#[should_panic(expected = "already")]
fn borrowing_a_cell_again_while_an_operation_runs_panics() {
    let cell = RefCell::new(0);
    cell.with(|_| cell.with(|_| ()));
}

#[cfg(feature = "std")]
#[test]
fn every_wrapper_of_a_mutex_reaches_the_same_state() {
    let mut mutex = Mutex::new(0);
    increment(&mutex);
    increment(&&mutex);
    mutex.with_mut(|count| *count += 1);
    let shared = Rc::new(mutex);
    increment(&shared);
    assert_eq!(read(&shared), 4);
    let shared = Arc::new(Mutex::new(0));
    thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| increment(&shared));
        }
    });
    assert_eq!(read(&shared), 4);
}

#[cfg(feature = "std")]
#[test]
fn a_poisoned_mutex_is_taken_as_it_is() {
    let mut mutex = Mutex::new(1);
    let result = panic::catch_unwind(core::panic::AssertUnwindSafe(|| {
        mutex.with(|count| {
            *count = 2;
            panic!("poison it");
        })
    }));
    assert!(result.is_err());
    assert!(mutex.is_poisoned());
    assert_eq!(read(&mutex), 2);
    mutex.with_mut(|count| *count = 3);
    assert_eq!(read(&mutex), 3);
}

fn shared_count<Y: Synchronization>() -> u32 {
    let state = Y::share(0);
    let clone = state.clone();
    increment(&clone);
    increment(&state);
    read(&state)
}

#[test]
fn a_clone_of_a_family_s_wrapper_is_the_same_state() {
    assert_eq!(shared_count::<RefCellSynchronization>(), 2);
    #[cfg(feature = "std")]
    assert_eq!(shared_count::<MutexSynchronization>(), 2);
}

#[cfg(feature = "std")]
#[test]
fn the_mutex_family_is_send_and_sync() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<<MutexSynchronization as Synchronization>::SharedState<u32>>();
}

/// A handle whose share is as cheap as each requirement allows.
#[derive(Debug, PartialEq)]
struct Handle(u32);

impl IntoShared<LocalShare> for Handle {
    type Shared = Rc<Handle>;
    fn into_shared(self) -> Rc<Handle> {
        Rc::new(self)
    }
}

impl IntoShared<SyncShare> for Handle {
    type Shared = Arc<Handle>;
    fn into_shared(self) -> Arc<Handle> {
        Arc::new(self)
    }
}

/// A share by the family's default requirement.
fn default_share<Y: Synchronization, H: IntoShared<Y::DefaultShare>>(handle: H) -> H::Shared {
    handle.into_shared()
}

#[test]
fn a_family_s_default_requirement_selects_the_share() {
    let local: Rc<Handle> = default_share::<RefCellSynchronization, _>(Handle(1));
    assert_eq!(*local.clone(), Handle(1));
    #[cfg(feature = "std")]
    {
        let sync: Arc<Handle> = default_share::<MutexSynchronization, _>(Handle(2));
        thread::scope(|scope| {
            scope.spawn(|| assert_eq!(*sync, Handle(2)));
        });
    }
}

#[test]
fn a_type_meets_every_requirement_within_its_bounds() {
    fn assert_local<T: SatisfiesShare<LocalShare>>() {}
    fn assert_send<T: SatisfiesShare<SendShare>>() {}
    fn assert_sync<T: SatisfiesShare<SyncShare>>() {}
    assert_local::<Rc<u32>>();
    assert_local::<core::cell::Cell<u32>>();
    assert_send::<core::cell::Cell<u32>>();
    assert_local::<Arc<u32>>();
    assert_send::<Arc<u32>>();
    assert_sync::<Arc<u32>>();
}

#[test]
fn mutable_handles_do_not_need_sharing() {
    fn bump(mut state: impl MutState<State = u32>) {
        state.with_mut(|n| *n += 1);
    }
    let mut state = Box::new(Exclusive::new(1));
    bump(&mut state);
    assert_eq!(state.into_inner(), 2);
    assert_eq!(size_of::<Exclusive<u32>>(), size_of::<u32>());
    let cell = Box::new(RefCell::new(0));
    bump(&cell);
    increment(&cell);
    let rc = Rc::new(cell);
    bump(rc.clone());
    assert_eq!(read(&rc), 3);
}

mod queues;
mod release;

#[test]
fn holders_preserve_metadata_and_count_only_live_owners() {
    use core::cell::Cell;
    let sole = holder::Sole::new(Cell::new(1));
    assert!(sole.is_exclusive());
    let local = IntoShared::<LocalShare>::into_shared(sole);
    assert!(local.is_exclusive());
    let other = local.clone();
    other.data().set(2);
    assert!(!local.is_exclusive());
    assert!(!other.let_go());
    assert!(local.is_exclusive());
    assert_eq!(local.into_last().unwrap().get(), 2);

    let atomic = IntoShared::<SendShare>::into_shared(holder::Sole::new(42));
    let other = atomic.clone();
    assert!(!other.is_exclusive());
    drop(other);
    assert!(atomic.is_exclusive());
    assert_eq!(atomic.into_last(), Some(42));
    assert!(holder::Sole::new(()).let_go());
}

#[test]
fn exactly_one_concurrent_holder_gets_the_metadata() {
    use core::sync::atomic::{AtomicUsize, Ordering};
    let shared = IntoShared::<SyncShare>::into_shared(holder::Sole::new(AtomicUsize::new(0)));
    let holders = [shared.clone(), shared.clone(), shared];
    let winners = holders
        .map(|owner| {
            std::thread::spawn(move || {
                owner.data().fetch_add(1, Ordering::Relaxed);
                owner.into_last().map(AtomicUsize::into_inner)
            })
        })
        .into_iter()
        .filter_map(|worker| worker.join().unwrap())
        .collect::<alloc::vec::Vec<_>>();
    assert_eq!(winners, [3]);
}
