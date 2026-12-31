use super::*;

#[test]
fn a_read_that_unwinds_on_the_first_or_next_byte_interrupts() {
    for data in [&b"!cd"[..], b"a!cd"] {
        let mut payload = probe(data, 9);
        {
            let mut call = pin!(payload.read_whole_unpin());
            let unwound = std::panic::catch_unwind(AssertUnwindSafe(|| poll_once(call.as_mut())));
            assert!(unwound.is_err());
        }
        assert_eq!(payload.io.data, b"cd");
        assert_eq!(payload.state.check(), Err(PoisonError::Interrupted));
        assert_eq!(
            refusal(poll_once(pin!(payload.read_whole_byte_unpin()).as_mut())),
            Some(Seen::Interrupted)
        );
        assert_eq!(
            refusal(poll_once(pin!(payload.read_byte_unpin()).as_mut())),
            Some(Seen::Interrupted)
        );
        assert_eq!(payload.io.data, b"cd");
    }
}

#[test]
fn a_first_read_that_returns_pending_leaves_the_resource_reusable() {
    let mut payload = probe_refilled(b"ab", 0, 2);
    {
        let mut call = pin!(payload.read_whole_unpin());
        assert!(poll_once(call.as_mut()).is_pending());
    }
    assert_eq!(payload.state.check(), Ok(()));
    assert_eq!(payload.io.data, b"ab");
    assert!(matches!(
        poll_once(pin!(payload.read_whole_unpin()).as_mut()),
        Poll::Ready(Ok(Whole([b'a', b'b'])))
    ));
}
