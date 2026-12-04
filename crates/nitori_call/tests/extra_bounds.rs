//! An access can carry a trait besides its family's capabilities, and the
//! operations that bound it run on the accesses and the executors that
//! satisfy it.
#![feature(impl_trait_in_assoc_type)]
use nitori_call::{Direct, ReceiverAccess, ReceiverFamily, ReceiverSlot, call, direct_receiver};

/// A receiver that has nothing but a place to run on.
#[derive(Debug, Default)]
struct Plain;
direct_receiver!(impl [] for Plain);

/// What a crate built on accesses gives some of them. Not a subtrait of
/// `ReceiverAccess`, which as a bound beside it would hide the family of a
/// call's slot.
trait Labelled {
    fn label(&self) -> &'static str;
}
impl Labelled for ReceiverSlot<'_, Direct<Plain>> {
    fn label(&self) -> &'static str {
        "receiver"
    }
}
impl<A: Labelled + ?Sized> Labelled for &mut A {
    fn label(&self) -> &'static str {
        (**self).label()
    }
}

/// The label of the access.
#[call(sync)]
async fn label_of<A: ReceiverAccess<Family = F> + Labelled, F: ReceiverFamily>(
    io: &mut A,
) -> &'static str {
    io.label()
}

/// The label of the access, through the method of another operation.
#[call(sync)]
async fn label_through<F: ReceiverFamily>(
    io: &mut (impl ReceiverAccess<Family = F> + Labelled),
) -> &'static str {
    io.label_of().await
}

#[test]
fn operations_bound_by_another_trait_run_on_accesses_and_executors() {
    let mut plain = Plain;
    assert_eq!(plain.sync_label_through_unpin(), "receiver");
    let lock = std::sync::Mutex::new(Plain);
    assert_eq!((&lock).sync_label_through_unpin(), "receiver");
}
