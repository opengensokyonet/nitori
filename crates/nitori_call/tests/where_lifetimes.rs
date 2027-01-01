//! Integration tests for `nitori_call` (where lifetimes).

#![allow(missing_docs)]
#![feature(impl_trait_in_assoc_type, yield_expr)]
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

mod loop_label {
    #![expect(clippy::never_loop, reason = "exercise a label and its break target")]

    use super::*;

    #[call]
    #[expect(
        clippy::needless_lifetimes,
        reason = "the label must reuse the receiver's lifetime name"
    )]
    pub async fn probe<'b>(_: &'b mut impl ReceiverAccess)
    where
        [u8; {
            'b: loop {
                break 'b 1usize;
            }
        }]: Copy,
    {
    }

    pub struct Saved(pub Probe);

    #[test]
    fn a_loop_label_does_not_add_operation_parameters_or_fields() {
        let Saved(_probe) = Saved(Probe {});
    }
}

mod inner_item {
    use super::*;

    #[call]
    #[expect(
        clippy::needless_lifetimes,
        reason = "the alias must reuse the receiver's lifetime name"
    )]
    pub async fn probe<'b>(_: &'b mut impl ReceiverAccess)
    where
        [u8; {
            type Callback = for<'b> fn(&'b u8);
            core::mem::size_of::<Callback>()
        }]: Copy,
    {
    }

    pub struct Saved(pub Probe);

    #[test]
    fn an_inner_item_does_not_add_operation_parameters_or_fields() {
        let Saved(_probe) = Saved(Probe {});
    }
}

#[call(sync)]
async fn mapped_len<'a, T>(_: &mut impl ReceiverAccess, map: T) -> usize
where
    T: for<'b> Fn(&'b str) -> &'a str,
{
    map("input").len()
}

#[test]
fn a_higher_ranked_bound_keeps_its_outer_lifetime() {
    let text = String::from("word");
    let mut bytes = Vec::<u8>::new();
    assert_eq!(bytes.sync_mapped_len_unpin(|_| &*text), 4);
}

macro_rules! event_ty {
    ($lt:lifetime) => {
        u8
    };
}

#[call(yields = event_ty!('a))]
pub async fn emit_tag<'a>(_: &'a mut impl ReceiverAccess) {
    yield 1u8;
}

pub struct Saved(pub EmitTag);

#[call(yields = event_ty!('a))]
pub async fn emit_pair<'a>(_: &'a mut impl ReceiverAccess, _: &mut impl ReceiverAccess) {
    yield 2u8;
}

#[call]
pub async fn check_tag<'a>(_: &'a mut impl ReceiverAccess, _: &'a mut impl ReceiverAccess)
where
    event_ty!('a): Copy,
{
}

#[test]
fn opaque_macro_inputs_do_not_add_operation_parameters_or_fields() {
    let _saved = Saved(EmitTag {});
    let _pair = EmitPair {};
    let _check = CheckTag {};
}

#[call(yields = &'a str)]
pub async fn emit_text<'a>(_: &mut impl ReceiverAccess) {
    yield "text";
}

#[call(yields = &'a str)]
pub async fn share_text<'a>(_: &mut impl ReceiverAccess, _: &mut impl ReceiverAccess) {
    yield "shared";
}

#[test]
fn a_lifetime_used_only_in_the_yield_type_is_in_scope() {
    let _one: EmitText<'_> = EmitText::new();
    let _two: ShareText<'_> = ShareText::new();
}

trait Accept<T> {}
impl<T> Accept<T> for nitori_call::Direct<Vec<u8>> {}

#[call(sync)]
async fn ranked<F>(_: &mut impl ReceiverAccess<Family = F>) -> usize
where
    F: nitori_call::ReceiverFamily + for<'b> Accept<&'b [u8]>,
    for<'a> F: Accept<&'a str>,
{
    1
}

#[call(sync)]
async fn ranked_pair<F, G>(
    _: &mut impl ReceiverAccess<Family = F>,
    _: &mut impl ReceiverAccess<Family = G>,
) -> usize
where
    F: nitori_call::ReceiverFamily,
    for<'a> F: Accept<&'a str>,
    G: nitori_call::ReceiverFamily + for<'b> Accept<&'b [u8]>,
{
    2
}

#[test]
fn family_bounds_keep_predicate_and_trait_binders() {
    let mut bytes = Vec::<u8>::new();
    assert_eq!(bytes.sync_ranked_unpin(), 1);
    assert_eq!((bytes, Vec::<u8>::new()).sync_ranked_pair_unpin(), 2);
}
