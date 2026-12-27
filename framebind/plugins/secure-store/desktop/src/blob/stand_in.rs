//! A stand-in for Windows' encryption, for the tests and the fuzz target. **It protects nothing.**
//!
//! A sealed value is 4 bytes that stand for the entropy, then the plain bytes with every bit
//! turned, so a test sees when plain bytes get into a file. The digest is no SHA-256: a fuzzer can
//! find one that fits, and so reaches what comes behind the check.

use zeroize::Zeroizing;

use super::{Protector, codes};

/// See the module's docs.
pub(crate) struct StandIn;

impl Protector for StandIn {
    fn protect(&self, plain: &[u8], entropy: &[u8]) -> Result<Vec<u8>, u32> {
        let mut sealed = mark(entropy).to_vec();
        sealed.extend(plain.iter().map(|byte| !byte));
        Ok(sealed)
    }

    fn unprotect(&self, sealed: &[u8], entropy: &[u8]) -> Result<Zeroizing<Vec<u8>>, u32> {
        match sealed.split_first_chunk::<4>() {
            Some((found, turned)) if *found == mark(entropy) => {
                let mut plain = Zeroizing::new(turned.to_vec());
                plain.iter_mut().for_each(|byte| *byte = !*byte);
                Ok(plain)
            }
            _ => Err(codes::INVALID_DATA),
        }
    }

    /// Any one changed byte gives another digest.
    fn sha256(&self, bytes: &[u8]) -> Result<Zeroizing<[u8; 32]>, u32> {
        let mut digest = Zeroizing::new([0; 32]);
        for (at, byte) in bytes.iter().enumerate() {
            let place: &mut u8 = &mut digest[at % 32];
            *place = place.rotate_left(1) ^ byte;
        }
        Ok(digest)
    }
}

fn mark(entropy: &[u8]) -> [u8; 4] {
    let sum = entropy.iter().fold(0_u32, |sum, byte| {
        sum.wrapping_mul(31).wrapping_add((*byte).into())
    });
    sum.to_le_bytes()
}
