use super::*;
use std::time::Instant;

#[test]
fn display_is_grouped_into_two_four_digit_blocks() {
    let slot = PairingCodeSlot::issue(Instant::now());
    let display = slot.display();
    assert_eq!(display.len(), 9);
    assert_eq!(display.as_bytes()[4], b'-');
    assert!(display
        .bytes()
        .filter(|byte| *byte != b'-')
        .all(|byte| byte.is_ascii_digit()));
}

#[test]
fn verify_accepts_both_spellings() {
    let now = Instant::now();
    let mut slot = PairingCodeSlot::issue(now);
    let display = slot.display();
    let digits = display.replace('-', "");
    assert!(slot.verify(&digits, now).is_ok());
}

#[test]
fn verify_rejects_after_ttl() {
    let now = Instant::now();
    let mut slot = PairingCodeSlot::issue(now);
    assert!(!slot.is_expired(now));
    assert!(slot.is_expired(now + PAIRING_CODE_TTL));
    let display = slot.display();
    assert_eq!(
        slot.verify(&display, now + PAIRING_CODE_TTL),
        Err(PairingCodeError::Expired)
    );
}

#[test]
fn consecutive_failures_lock_the_code() {
    let now = Instant::now();
    let mut slot = PairingCodeSlot::issue(now);
    let display = slot.display();
    for _ in 0..(PAIRING_CODE_MAX_FAILURES - 1) {
        assert_eq!(slot.verify("00000000", now), Err(PairingCodeError::Invalid));
    }
    assert_eq!(slot.verify("00000000", now), Err(PairingCodeError::Locked));
    assert_eq!(slot.verify(&display, now), Err(PairingCodeError::Locked));
}
