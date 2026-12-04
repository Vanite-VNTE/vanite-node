//! Shared Vanite PoW and v3 bounty work verification.
use k256::{
    elliptic_curve::{sec1::ToEncodedPoint, PrimeField},
    ProjectivePoint, PublicKey, Scalar, SecretKey,
};
use sp_core::{H160, H256, U256};
use sp_io::hashing::{keccak_256, sha2_256};

const GROUP_ORDER: U256 = U256([
    0xbfd25e8cd0364141,
    0xbaaedce6af48a03b,
    0xfffffffffffffffe,
    u64::MAX,
]);

pub fn point(bytes: &[u8; 33]) -> Option<PublicKey> {
    PublicKey::from_sec1_bytes(bytes).ok()
}

pub fn address(key: &PublicKey) -> H160 {
    let public = key.to_encoded_point(false);
    H160::from_slice(&keccak_256(&public.as_bytes()[1..])[12..])
}

pub fn candidate_point(pre: &[u8], counter: u64) -> Option<PublicKey> {
    if pre.len() != 205 {
        return None;
    }
    let base = point(pre[136..169].try_into().ok()?)?;
    let mut bytes = b"VanityPoW/v0.1/preheader\0".to_vec();
    bytes.extend_from_slice(pre);
    let commit = sp_io::hashing::sha2_256(&bytes);
    let mut bytes = b"VanityPoW/v0.1/scalar\0".to_vec();
    bytes.extend_from_slice(&commit);
    let s = U256::from_big_endian(&sp_io::hashing::sha2_256(&bytes)) % (GROUP_ORDER - 1) + 1;
    let shift = Option::<Scalar>::from(Scalar::from_repr(s.to_big_endian().into()))?
        + Scalar::from(counter);
    let q = ProjectivePoint::from(*base.as_affine()) + ProjectivePoint::GENERATOR * shift;
    PublicKey::from_affine(q.to_affine()).ok()
}

pub fn work_tag(chain: H256, id: H256, finder: H160, base: &[u8]) -> [u8; 16] {
    let mut data = b"Vanite/v3/finder-work\0".to_vec();
    data.extend_from_slice(chain.as_bytes());
    data.extend_from_slice(id.as_bytes());
    data.extend_from_slice(finder.as_bytes());
    data.extend_from_slice(base);
    sha2_256(&data)[..16].try_into().expect("fixed hash length")
}

pub fn claim_address(
    chain: H256,
    id: H256,
    finder: H160,
    buyer: &[u8; 33],
    proof: &crate::ClaimProof,
) -> Option<H160> {
    let pre = &proof.preheader;
    if pre[..4] != 1u32.to_be_bytes()
        || pre[4..36] != chain.0
        || pre[169..185] != work_tag(chain, id, finder, &pre[136..169])
    {
        return None;
    }
    let offset = SecretKey::from_slice(&proof.scalar).ok()?;
    let owned = ProjectivePoint::from(*point(buyer)?.as_affine()) + offset.public_key().as_affine();
    let mined = candidate_point(pre, proof.counter)?;
    (owned.to_affine() == *mined.as_affine()).then(|| address(&mined))
}

pub fn bounty_id(chain: H256, funder: H160, terms: &[u8], nonce: u64) -> H256 {
    let mut data = b"Vanite/v3/bounty\0".to_vec();
    data.extend_from_slice(chain.as_bytes());
    data.extend_from_slice(funder.as_bytes());
    data.extend_from_slice(terms);
    data.extend_from_slice(&nonce.to_le_bytes());
    H256(sp_io::hashing::blake2_256(&data))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_work_receipt_binds_network_bounty_payee_and_full_point() {
        let chain = H256::repeat_byte(1);
        let id = H256::repeat_byte(2);
        let finder = H160::repeat_byte(3);
        let base =
            PublicKey::from_affine((ProjectivePoint::GENERATOR * Scalar::from(12u64)).to_affine())
                .unwrap()
                .to_encoded_point(true);
        let buyer: [u8; 33] =
            PublicKey::from_affine((ProjectivePoint::GENERATOR * Scalar::from(5u64)).to_affine())
                .unwrap()
                .to_encoded_point(true)
                .as_bytes()
                .try_into()
                .unwrap();
        let mut pre = [0u8; 205];
        pre[..4].copy_from_slice(&1u32.to_be_bytes());
        pre[4..36].copy_from_slice(chain.as_bytes());
        pre[136..169].copy_from_slice(base.as_bytes());
        pre[169..185].copy_from_slice(&work_tag(chain, id, finder, base.as_bytes()));
        let mut bytes = b"VanityPoW/v0.1/preheader\0".to_vec();
        bytes.extend_from_slice(&pre);
        let mut challenge = b"VanityPoW/v0.1/scalar\0".to_vec();
        challenge.extend_from_slice(&sha2_256(&bytes));
        let shift = U256::from_big_endian(&sha2_256(&challenge)) % (GROUP_ORDER - 1) + 1;
        let offset = (shift + U256::from(7 + 19)) % GROUP_ORDER;
        let mut proof = crate::ClaimProof {
            preheader: pre,
            counter: 19,
            scalar: offset.to_big_endian(),
        };
        let expected = address(&candidate_point(&pre, 19).unwrap());
        assert_eq!(
            claim_address(chain, id, finder, &buyer, &proof),
            Some(expected)
        );
        assert!(claim_address(chain, id, H160::repeat_byte(4), &buyer, &proof).is_none());
        assert!(claim_address(chain, H256::zero(), finder, &buyer, &proof).is_none());
        assert!(claim_address(H256::zero(), id, finder, &buyer, &proof).is_none());
        proof.counter += 1;
        assert!(claim_address(chain, id, finder, &buyer, &proof).is_none());
        proof.scalar = [0; 32];
        assert!(claim_address(chain, id, finder, &buyer, &proof).is_none());
    }
}
