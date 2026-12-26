#![feature(impl_trait_in_assoc_type)]
use nitori_call::{ReceiverAccess, call};

#[call(sync)]
async fn borrowed_len<'a, T>(_: &mut impl ReceiverAccess, give: T) -> usize
where
    T: FnOnce() -> &'a str,
{
    give().len()
}

#[call(sync)]
async fn shared_len<'a, T>(
    _: &mut impl ReceiverAccess,
    _: &mut impl ReceiverAccess,
    give: T,
) -> usize
where
    T: FnOnce() -> &'a str,
{
    give().len()
}

#[test]
fn a_lifetime_used_only_in_a_where_clause_is_in_scope() {
    let text = String::from("word");
    let mut bytes = Vec::<u8>::new();
    assert_eq!(bytes.sync_borrowed_len_unpin(|| &*text), 4);
    let mut receivers = (bytes, Vec::<u8>::new());
    assert_eq!(receivers.sync_shared_len_unpin(|| &*text), 4);
}
