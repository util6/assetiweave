use aes_gcm::{
    aead::{Aead, KeyInit},
    Aes256Gcm, Nonce,
};
use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use serde_json::json;

use super::*;

const KEY: [u8; 32] = [9u8; 32];
const NONCE: [u8; 12] = [4u8; 12];

fn seal(plaintext: &[u8]) -> Vec<u8> {
    Aes256Gcm::new_from_slice(&KEY)
        .expect("key")
        .encrypt(Nonce::from_slice(&NONCE), plaintext)
        .expect("seal")
}

fn key() -> LocalKey {
    LocalKey(Aes256Gcm::new_from_slice(&KEY).expect("key"))
}

#[test]
fn a_secure_account_envelope_object_decrypts_with_its_sibling_nonce() {
    let envelope = json!({
        "alg": "AES-256-GCM",
        "nonce": STANDARD.encode(NONCE),
        "ciphertext": STANDARD.encode(seal(br#"{"access_token":"a"}"#)),
    });
    let plaintext = decrypt_envelope(&envelope, &key()).expect("decrypts");
    assert_eq!(plaintext, br#"{"access_token":"a"}"#);
}

#[test]
fn a_detached_tag_is_rejoined_before_decryption() {
    let sealed = seal(b"payload");
    let (body, tag) = sealed.split_at(sealed.len() - 16);
    let envelope = json!({
        "alg": "aes_256_gcm",
        "nonce": STANDARD.encode(NONCE),
        "ciphertext": STANDARD.encode(body),
        "tag": STANDARD.encode(tag),
    });
    assert_eq!(
        decrypt_envelope(&envelope, &key()).expect("decrypts"),
        b"payload"
    );
}

#[test]
fn a_legacy_token_encrypted_blob_carries_its_own_nonce_prefix() {
    let mut blob = NONCE.to_vec();
    blob.extend_from_slice(&seal(b"legacy"));
    let envelope = json!(STANDARD.encode(blob));
    assert_eq!(
        decrypt_envelope(&envelope, &key()).expect("decrypts"),
        b"legacy"
    );
}

#[test]
fn a_wrong_key_never_yields_a_plaintext() {
    let envelope = json!({
        "nonce": STANDARD.encode(NONCE),
        "ciphertext": STANDARD.encode(seal(b"secret")),
    });
    let other = LocalKey(Aes256Gcm::new_from_slice(&[1u8; 32]).expect("key"));
    assert!(decrypt_envelope(&envelope, &other).is_none());
}

#[test]
fn an_unknown_algorithm_is_refused_rather_than_guessed() {
    let envelope = json!({
        "alg": "AES-128-CBC",
        "nonce": STANDARD.encode(NONCE),
        "ciphertext": STANDARD.encode(seal(b"secret")),
    });
    assert!(decrypt_envelope(&envelope, &key()).is_none());
}

#[test]
fn every_supported_key_file_encoding_yields_a_256_bit_key() {
    let dir = tempfile::tempdir().expect("temp dir");
    let root = dir.path();

    std::fs::write(root.join(KEY_FILE_NAMES[0]), KEY).expect("raw");
    assert!(load_local_key(root).is_some());

    std::fs::write(root.join(KEY_FILE_NAMES[0]), STANDARD.encode(KEY)).expect("base64");
    assert!(load_local_key(root).is_some());

    let hex: String = KEY.iter().map(|byte| format!("{byte:02x}")).collect();
    std::fs::write(root.join(KEY_FILE_NAMES[0]), hex).expect("hex");
    assert!(load_local_key(root).is_some());

    std::fs::write(
        root.join(KEY_FILE_NAMES[0]),
        serde_json::to_vec(&json!({ "key": STANDARD.encode(KEY) })).expect("json"),
    )
    .expect("json file");
    assert!(load_local_key(root).is_some());
}

#[test]
fn the_second_key_file_name_is_probed_when_the_first_is_absent() {
    let dir = tempfile::tempdir().expect("temp dir");
    std::fs::write(dir.path().join(KEY_FILE_NAMES[1]), KEY).expect("write");
    assert!(load_local_key(dir.path()).is_some());
}

#[test]
fn a_key_file_of_the_wrong_length_is_rejected() {
    let dir = tempfile::tempdir().expect("temp dir");
    std::fs::write(dir.path().join(KEY_FILE_NAMES[0]), [0u8; 16]).expect("write");
    assert!(load_local_key(dir.path()).is_none());
}
