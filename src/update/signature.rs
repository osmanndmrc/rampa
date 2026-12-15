//! Checks that an archive was signed with the key of this project.

use std::ptr;

use anyhow::{Context, bail};
use objc2_core_foundation::{CFData, CFDictionary, CFError, CFRetained, CFString};
use objc2_security::{
    SecKey, kSecAttrKeyClass, kSecAttrKeyClassPublic, kSecAttrKeyType,
    kSecAttrKeyTypeECSECPrimeRandom, kSecKeyAlgorithmECDSASignatureMessageX962SHA256,
};

/// An uncompressed P-256 point. `scripts/feed.sh` checks that it belongs to
/// the private key that signs the releases.
pub const PUBLIC_KEY: &[u8] = include_bytes!("../../assets/update-key.bin");

pub fn verify(key: &[u8], message: &[u8], signature: &[u8]) -> anyhow::Result<()> {
    // SAFETY: constants that the Security framework exports on all systems.
    let (attributes, algorithm) = unsafe {
        let attributes = CFDictionary::<CFString, CFString>::from_slices(
            &[kSecAttrKeyType, kSecAttrKeyClass],
            &[kSecAttrKeyTypeECSECPrimeRandom, kSecAttrKeyClassPublic],
        );
        (attributes, kSecKeyAlgorithmECDSASignatureMessageX962SHA256)
    };
    let key = CFData::from_bytes(key);
    let message = CFData::from_bytes(message);
    let signature = CFData::from_bytes(signature);

    let mut error: *mut CFError = ptr::null_mut();
    // SAFETY: the attributes have the documented types, and a null error
    // pointer may be replaced.
    let key = unsafe { SecKey::with_data(&key, attributes.as_opaque(), &mut error) };
    // SAFETY: the function above either left the error alone or set it.
    let error = unsafe { take(error) };
    let key = key.with_context(|| format!("the public key is unusable: {error:?}"))?;

    let mut error: *mut CFError = ptr::null_mut();
    // SAFETY: the algorithm suits the key, and the error is handled as above.
    let valid = unsafe { key.verify_signature(algorithm, &message, &signature, &mut error) };
    // SAFETY: as above.
    let error = unsafe { take(error) };
    if !valid {
        bail!("the signature does not match: {error:?}");
    }
    Ok(())
}

/// # Safety
///
/// `error` must be null or an error that the caller has to release.
unsafe fn take(error: *mut CFError) -> Option<CFRetained<CFError>> {
    // SAFETY: promised by the caller.
    ptr::NonNull::new(error).map(|error| unsafe { CFRetained::from_raw(error) })
}

#[cfg(test)]
mod tests {
    use super::super::decode_base64;
    use super::*;

    // Made with openssl and a key that is used nowhere else.
    const KEY: &str =
        "BDXPX+nEnhaa6n0xKCTkeFtAN9VZx/LsVx6s+MgSEzgXgOWc0ZQHK3OKHPcHkpwKi30wP9IJM85W+JsyiuQGkQs=";
    const SIGNATURE: &str = "MEUCIQCKd+vYn4QfM9XTTrsGM47uIdSgiazBoYObLyDpRr19WgIgLLKIrQgS7G9h1Dhr9QNHTK3jtACYBGs7cQiT9zRodKY=";

    #[test]
    fn accepts_only_the_signed_message() {
        let key = decode_base64(KEY).unwrap();
        let signature = decode_base64(SIGNATURE).unwrap();
        verify(&key, b"rampa", &signature).unwrap();
        assert!(verify(&key, b"rampb", &signature).is_err());
        assert!(verify(&key, b"rampa", &signature[1..]).is_err());
        assert!(verify(&key, b"rampa", b"").is_err());
    }

    #[test]
    fn rejects_signatures_of_other_keys() {
        let signature = decode_base64(SIGNATURE).unwrap();
        let err = verify(PUBLIC_KEY, b"rampa", &signature).unwrap_err();
        // The key itself has to be fine.
        assert!(err.to_string().contains("does not match"), "{err}");
    }
}
