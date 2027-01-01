use ed25519_dalek::{Signature, VerifyingKey};
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_CLOCK_SKEW_SECS: u64 = 300; // 5-minute replay window

#[derive(Debug, PartialEq)]
pub enum VerifyError {
    InvalidHex,
    InvalidKeyLength,
    InvalidSignatureLength,
    InvalidTimestamp,
    ExpiredTimestamp,
    BadSignature,
}

pub fn parse_public_key(public_key_hex: &str) -> Result<VerifyingKey, VerifyError> {
    let key_bytes: [u8; 32] = hex::decode(public_key_hex)
        .map_err(|_| VerifyError::InvalidHex)?
        .try_into()
        .map_err(|_| VerifyError::InvalidKeyLength)?;
    VerifyingKey::from_bytes(&key_bytes).map_err(|_| VerifyError::BadSignature)
}

pub fn verify_discord_request_with_key(
    verifying_key: &VerifyingKey,
    signature_hex: &str,
    timestamp: &str,
    raw_body: &[u8],
    now_unix_secs: u64,
) -> Result<(), VerifyError> {
    let ts: u64 = timestamp
        .parse()
        .map_err(|_| VerifyError::InvalidTimestamp)?;
    if now_unix_secs.abs_diff(ts) > MAX_CLOCK_SKEW_SECS {
        return Err(VerifyError::ExpiredTimestamp);
    }

    let sig_bytes = hex::decode(signature_hex).map_err(|_| VerifyError::InvalidHex)?;
    let signature = Signature::try_from(sig_bytes.as_slice())
        .map_err(|_| VerifyError::InvalidSignatureLength)?;

    // Discord signs timestamp + raw unmodified body bytes
    let mut message = Vec::with_capacity(timestamp.len() + raw_body.len());
    message.extend_from_slice(timestamp.as_bytes());
    message.extend_from_slice(raw_body);

    verifying_key
        .verify_strict(&message, &signature)
        .map_err(|_| VerifyError::BadSignature)
}

#[cfg(test)]
pub fn verify_discord_request(
    public_key_hex: &str,
    signature_hex: &str,
    timestamp: &str,
    raw_body: &[u8],
    now_unix_secs: u64,
) -> Result<(), VerifyError> {
    let verifying_key = parse_public_key(public_key_hex)?;
    verify_discord_request_with_key(
        &verifying_key,
        signature_hex,
        timestamp,
        raw_body,
        now_unix_secs,
    )
}

pub fn current_unix_secs() -> Result<u64, VerifyError> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .map_err(|_| VerifyError::InvalidTimestamp)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    fn signed_fixture() -> (String, String, &'static str, &'static [u8], u64) {
        let signing_key = SigningKey::from_bytes(&[7u8; 32]);
        let pub_hex = hex::encode(signing_key.verifying_key().to_bytes());
        let ts = "1766950000";
        let body = br#"{"type":1}"#;

        let mut msg = ts.as_bytes().to_vec();
        msg.extend_from_slice(body);
        let sig_hex = hex::encode(signing_key.sign(&msg).to_bytes());

        (pub_hex, sig_hex, ts, body, 1766950010)
    }

    #[test]
    fn accepts_valid_request() {
        let (pub_hex, sig_hex, ts, body, now) = signed_fixture();
        assert_eq!(
            verify_discord_request(&pub_hex, &sig_hex, ts, body, now),
            Ok(())
        );
    }

    #[test]
    fn accepts_timestamp_on_exact_window_boundary() {
        let (pub_hex, sig_hex, ts, body, _) = signed_fixture();
        let ts_num: u64 = ts.parse().unwrap();

        assert_eq!(
            verify_discord_request(&pub_hex, &sig_hex, ts, body, ts_num + MAX_CLOCK_SKEW_SECS),
            Ok(())
        );
        assert_eq!(
            verify_discord_request(&pub_hex, &sig_hex, ts, body, ts_num - MAX_CLOCK_SKEW_SECS),
            Ok(())
        );
    }

    #[test]
    fn rejects_tampered_body_or_timestamp_or_wrong_key() {
        let (pub_hex, sig_hex, ts, body, now) = signed_fixture();

        // Tampered body
        assert_eq!(
            verify_discord_request(&pub_hex, &sig_hex, ts, br#"{"type":2}"#, now),
            Err(VerifyError::BadSignature)
        );

        // Tampered timestamp (still inside replay window)
        assert_eq!(
            verify_discord_request(&pub_hex, &sig_hex, "1766950001", body, now),
            Err(VerifyError::BadSignature)
        );

        // Signature checked against a different public key
        let other_key = SigningKey::from_bytes(&[9u8; 32]);
        let other_pub_hex = hex::encode(other_key.verifying_key().to_bytes());
        assert_eq!(
            verify_discord_request(&other_pub_hex, &sig_hex, ts, body, now),
            Err(VerifyError::BadSignature)
        );
    }

    #[test]
    fn rejects_expired_or_future_timestamp() {
        let (pub_hex, sig_hex, ts, body, _) = signed_fixture();
        let ts_num: u64 = ts.parse().unwrap();

        // Too old (301s after signed timestamp)
        assert_eq!(
            verify_discord_request(
                &pub_hex,
                &sig_hex,
                ts,
                body,
                ts_num + MAX_CLOCK_SKEW_SECS + 1
            ),
            Err(VerifyError::ExpiredTimestamp)
        );

        // Too far in the future (301s before signed timestamp)
        assert_eq!(
            verify_discord_request(
                &pub_hex,
                &sig_hex,
                ts,
                body,
                ts_num - MAX_CLOCK_SKEW_SECS - 1
            ),
            Err(VerifyError::ExpiredTimestamp)
        );
    }

    #[test]
    fn rejects_invalid_timestamp_format() {
        let (pub_hex, sig_hex, _, body, now) = signed_fixture();

        assert_eq!(
            verify_discord_request(&pub_hex, &sig_hex, "not-a-number", body, now),
            Err(VerifyError::InvalidTimestamp)
        );
        assert_eq!(
            verify_discord_request(&pub_hex, &sig_hex, "-1766950000", body, now),
            Err(VerifyError::InvalidTimestamp)
        );
        assert_eq!(
            verify_discord_request(&pub_hex, &sig_hex, "", body, now),
            Err(VerifyError::InvalidTimestamp)
        );
    }

    #[test]
    fn rejects_invalid_hex() {
        let (pub_hex, sig_hex, ts, body, now) = signed_fixture();

        assert_eq!(
            verify_discord_request("zzzz", &sig_hex, ts, body, now),
            Err(VerifyError::InvalidHex)
        );
        assert_eq!(
            verify_discord_request(&pub_hex, "not-hex!", ts, body, now),
            Err(VerifyError::InvalidHex)
        );
    }

    #[test]
    fn rejects_invalid_key_and_signature_lengths() {
        let (pub_hex, sig_hex, ts, body, now) = signed_fixture();

        // Valid hex, wrong length (31 bytes instead of 32)
        let short_key_hex = hex::encode([0u8; 31]);
        assert_eq!(
            verify_discord_request(&short_key_hex, &sig_hex, ts, body, now),
            Err(VerifyError::InvalidKeyLength)
        );

        // Valid hex, wrong length (63 bytes instead of 64)
        let short_sig_hex = hex::encode([0u8; 63]);
        assert_eq!(
            verify_discord_request(&pub_hex, &short_sig_hex, ts, body, now),
            Err(VerifyError::InvalidSignatureLength)
        );
    }
}
