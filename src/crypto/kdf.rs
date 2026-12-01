use scrypt::{scrypt, Params};
use subtle::ConstantTimeEq;

use crate::error::{AppError, AppResult};

/// Default scrypt parameters for the verifier hash, tuned for ~150 ms on a
/// recent laptop: fine for a manual unlock, painful for offline brute-force.
pub const DEFAULT_LOG_N: u8 = 15;
pub const DEFAULT_R: u32 = 8;
pub const DEFAULT_P: u32 = 1;
pub const VERIFIER_LEN: usize = 32;

pub fn derive_verifier(
    passphrase: &str,
    salt: &[u8],
    log_n: u8,
    r: u32,
    p: u32,
) -> AppResult<[u8; VERIFIER_LEN]> {
    let params =
        Params::new(log_n, r, p).map_err(|e| AppError::Internal(format!("scrypt params: {e}")))?;
    let mut out = [0u8; VERIFIER_LEN];
    scrypt(passphrase.as_bytes(), salt, &params, &mut out)
        .map_err(|e| AppError::Internal(format!("scrypt: {e}")))?;
    Ok(out)
}

pub fn verify(supplied: &[u8; VERIFIER_LEN], expected: &[u8; VERIFIER_LEN]) -> bool {
    supplied.ct_eq(expected).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SALT: &[u8] = b"test-salt-16-byt";

    #[test]
    fn derivation_is_deterministic() {
        let a = derive_verifier("passphrase", SALT, 4, 8, 1).unwrap();
        let b = derive_verifier("passphrase", SALT, 4, 8, 1).unwrap();
        assert_eq!(a, b);
    }

    #[test]
    fn different_passphrases_produce_different_verifiers() {
        let a = derive_verifier("one", SALT, 4, 8, 1).unwrap();
        let b = derive_verifier("two", SALT, 4, 8, 1).unwrap();
        assert_ne!(a, b);
    }

    #[test]
    fn different_salts_produce_different_verifiers() {
        let a = derive_verifier("p", b"salt-A-aaaaaaaaa", 4, 8, 1).unwrap();
        let b = derive_verifier("p", b"salt-B-bbbbbbbbb", 4, 8, 1).unwrap();
        assert_ne!(a, b);
    }

    #[test]
    fn invalid_params_error() {
        let err = derive_verifier("p", SALT, 64, 8, 1).unwrap_err();
        assert!(matches!(err, crate::error::AppError::Internal(_)));
    }

    /// Known-answer vectors pinning the stored-verifier format. They were
    /// generated with the previous scrypt 0.11 / sha2 0.10 build, so a
    /// dependency bump that changed the derivation (and locked existing users
    /// out of their spaces) fails here. The empty-input case also equals the
    /// first 32 bytes of the RFC 7914 §12 vector; the last uses the production
    /// defaults.
    #[test]
    fn derivation_matches_known_answer_vectors() {
        let check = |passphrase: &str, salt: &[u8], log_n: u8, r: u32, p: u32, expected: &str| {
            let v = derive_verifier(passphrase, salt, log_n, r, p).unwrap();
            assert_eq!(hex::encode(v), expected, "passphrase {passphrase:?}");
        };
        check(
            "correct horse battery staple",
            b"0123456789abcdef",
            4,
            8,
            1,
            "d0fcfa46e37d58263a39f1371581f9332c7426abcd8ee97ce156c5c962c17f88",
        );
        check(
            "",
            b"",
            4,
            1,
            1,
            "77d6576238657b203b19ca42c18a0497f16b4844e3074ae8dfdffa3fede21442",
        );
        check(
            "p\u{e4}ssphrase \u{1f511}",
            &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
            DEFAULT_LOG_N,
            DEFAULT_R,
            DEFAULT_P,
            "a31b21ee5803223d9f9003a4de8b9398c646b6374faf4a47481867cac8353bde",
        );
    }

    #[test]
    fn verify_matches_identical_buffers() {
        let v = derive_verifier("p", SALT, 4, 8, 1).unwrap();
        assert!(verify(&v, &v));
    }

    #[test]
    fn verify_rejects_one_bit_difference() {
        let mut a = derive_verifier("p", SALT, 4, 8, 1).unwrap();
        let b = a;
        a[0] ^= 0x01;
        assert!(!verify(&a, &b));
    }
}
