//! WebAuthn assertion check for a P-256 passkey (#459).
//!
//! A passkey does not sign the Soroban payload directly. The phone signs
//!
//! ```text
//! authenticatorData || SHA-256(clientDataJSON)
//! ```
//!
//! and the browser builds `clientDataJSON`, putting the relying party's
//! challenge in it as unpadded base64url. The account makes the Soroban
//! `signature_payload` that challenge. So the payload is bound to the
//! signature only through `clientDataJSON`, and these checks are what make
//! that binding real:
//!
//! 1. `authenticatorData` starts with the stored RP ID hash. The browser
//!    already refuses to use a passkey for another site, so this is defence in
//!    depth: the account only accepts assertions made for the coop app.
//! 2. The flags have User Present (UP) and User Verified (UV) set. UV means
//!    the phone checked a fingerprint, face or PIN. Without it, anyone holding
//!    the unlocked phone could sign.
//! 3. `clientDataJSON` contains `"type":"webauthn.get"`. That rules out a
//!    registration (`webauthn.create`) being replayed as a signature.
//! 4. `clientDataJSON` contains `"challenge":"<base64url(payload)>"`, closing
//!    quote included. This is the binding to the exact Soroban call.
//! 5. The P-256 signature verifies over the hash of
//!    `authenticatorData || SHA-256(clientDataJSON)`.
//!
//! ## Why a substring search and not a JSON parser
//!
//! The browser serialises `clientDataJSON` as a JSON object and escapes every
//! `"` inside a string value as `\"`. So `"challenge":"` with plain quotes can
//! only appear as a real key, never inside another field's value. That makes
//! the search sound without a parser, which would cost far more inside the
//! contract. Key order is not assumed. Chrome sometimes adds an extra field
//! after `crossOrigin`, and the W3C test vectors add `extraData`. The tests
//! include both.
//!
//! `origin` and `crossOrigin` are not checked here. The browser enforces that
//! the origin belongs to the RP ID, and check 1 covers the RP ID.
//!
//! ## What the client must do (see `docs/coop-account.md` §6)
//!
//! A browser returns the signature as ASN.1 DER. The client must turn it into
//! 64 raw bytes (`r || s`) and, if `s` is in the high half of the curve order,
//! replace it with `n - s`. The Soroban host refuses a high-`s` signature
//! outright (`secp256r1_verify`, "not normalized to low form"). Real
//! authenticators produce high-`s` about half the time, so a client that skips
//! this fails about one sign-in in two.

use soroban_sdk::{BytesN, Env};

use crate::{AccountError, WebAuthnAssertion};

/// User Present.
pub const FLAG_UP: u8 = 0x01;
/// User Verified: the authenticator checked a biometric or PIN.
pub const FLAG_UV: u8 = 0x04;

/// RP ID hash (32) + flags (1) + signature counter (4).
pub const AUTH_DATA_MIN_LEN: u32 = 37;
/// An assertion only grows past 37 bytes with extension output. 1 KiB leaves
/// room for that while keeping the hashed input bounded.
pub const AUTH_DATA_MAX_LEN: u32 = 1024;
/// Real `clientDataJSON` is 130–300 bytes (the W3C vectors top out at 285).
/// The bound also sizes the stack buffer the search runs on.
pub const CLIENT_DATA_MAX_LEN: u32 = 1024;

const TYPE_GET: &[u8] = b"\"type\":\"webauthn.get\"";
const CHALLENGE_KEY: &[u8] = b"\"challenge\":\"";
/// Unpadded base64url length of a 32-byte payload.
const CHALLENGE_B64_LEN: usize = 43;
const CHALLENGE_NEEDLE_LEN: usize = CHALLENGE_KEY.len() + CHALLENGE_B64_LEN + 1;

const BASE64URL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

/// Verifies one WebAuthn assertion from `public_key` over `challenge`.
///
/// The structural checks run first and return a specific [`AccountError`], so
/// a malformed assertion is refused before any hashing. A bad signature is
/// refused by the host inside `secp256r1_verify`, which aborts the call; it
/// cannot be caught or turned into a success.
pub fn verify(
    env: &Env,
    public_key: &BytesN<65>,
    rp_id_hash: &BytesN<32>,
    challenge: &BytesN<32>,
    assertion: &WebAuthnAssertion,
) -> Result<(), AccountError> {
    let auth_len = assertion.authenticator_data.len();
    if !(AUTH_DATA_MIN_LEN..=AUTH_DATA_MAX_LEN).contains(&auth_len) {
        return Err(AccountError::MalformedAuthenticatorData);
    }
    let mut head = [0u8; 33];
    assertion
        .authenticator_data
        .slice(0..33)
        .copy_into_slice(&mut head);
    if head[..32] != rp_id_hash.to_array() {
        return Err(AccountError::RpIdMismatch);
    }
    let flags = head[32];
    if flags & FLAG_UP == 0 {
        return Err(AccountError::UserNotPresent);
    }
    if flags & FLAG_UV == 0 {
        return Err(AccountError::UserNotVerified);
    }

    let client_len = assertion.client_data_json.len();
    if client_len > CLIENT_DATA_MAX_LEN {
        return Err(AccountError::ClientDataTooLong);
    }
    let mut buffer = [0u8; CLIENT_DATA_MAX_LEN as usize];
    let client_data = &mut buffer[..client_len as usize];
    assertion.client_data_json.copy_into_slice(client_data);
    if !contains(client_data, TYPE_GET) {
        return Err(AccountError::WrongClientDataType);
    }
    if !contains(client_data, &challenge_needle(&challenge.to_array())) {
        return Err(AccountError::ChallengeMismatch);
    }

    let client_hash = env.crypto().sha256(&assertion.client_data_json);
    let mut signed = assertion.authenticator_data.clone();
    signed.append(&client_hash.to_bytes().into());
    let digest = env.crypto().sha256(&signed);
    env.crypto()
        .secp256r1_verify(public_key, &digest, &assertion.signature);
    Ok(())
}

/// `"challenge":"<base64url(challenge)>"`, closing quote included, so a
/// challenge that only starts with the expected one does not match.
fn challenge_needle(challenge: &[u8; 32]) -> [u8; CHALLENGE_NEEDLE_LEN] {
    let mut needle = [0u8; CHALLENGE_NEEDLE_LEN];
    needle[..CHALLENGE_KEY.len()].copy_from_slice(CHALLENGE_KEY);
    needle[CHALLENGE_KEY.len()..CHALLENGE_KEY.len() + CHALLENGE_B64_LEN]
        .copy_from_slice(&base64url_32(challenge));
    needle[CHALLENGE_NEEDLE_LEN - 1] = b'"';
    needle
}

/// Unpadded base64url (RFC 4648 §5) of exactly 32 bytes: ten full 3-byte
/// groups, then one 2-byte tail that encodes to three characters.
pub fn base64url_32(input: &[u8; 32]) -> [u8; CHALLENGE_B64_LEN] {
    let mut out = [0u8; CHALLENGE_B64_LEN];
    let mut i = 0;
    let mut o = 0;
    while i + 3 <= input.len() {
        let n =
            (u32::from(input[i]) << 16) | (u32::from(input[i + 1]) << 8) | u32::from(input[i + 2]);
        out[o] = BASE64URL[(n >> 18) as usize & 63];
        out[o + 1] = BASE64URL[(n >> 12) as usize & 63];
        out[o + 2] = BASE64URL[(n >> 6) as usize & 63];
        out[o + 3] = BASE64URL[n as usize & 63];
        i += 3;
        o += 4;
    }
    let n = (u32::from(input[30]) << 16) | (u32::from(input[31]) << 8);
    out[40] = BASE64URL[(n >> 18) as usize & 63];
    out[41] = BASE64URL[(n >> 12) as usize & 63];
    out[42] = BASE64URL[(n >> 6) as usize & 63];
    out
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    needle.len() <= haystack.len() && haystack.windows(needle.len()).any(|w| w == needle)
}
