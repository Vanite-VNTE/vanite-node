use alloc::vec::Vec;
use k256::{
    ecdsa::{signature::hazmat::PrehashVerifier, Signature, VerifyingKey},
    elliptic_curve::sec1::ToEncodedPoint,
    ProjectivePoint, PublicKey, SecretKey,
};
use sp_core::{H160, H256};
use sp_io::hashing::{keccak_256, sha2_256};

pub const BOUNTY_DOMAIN: &[u8] = b"VanityPoW/bounty-v1/transaction\0";
const TRANSFER_DOMAIN: &[u8] = b"VanityPoW/labchain-v1/transaction\0";

pub fn point(bytes: &[u8; 33]) -> Option<PublicKey> {
    PublicKey::from_sec1_bytes(bytes).ok()
}

pub fn address(key: &PublicKey) -> H160 {
    let uncompressed = key.to_encoded_point(false);
    H160::from_slice(&keccak_256(&uncompressed.as_bytes()[1..])[12..])
}

pub enum Action {
    Transfer {
        to: H160,
        amount: u64,
    },
    Open {
        buyer: [u8; 33],
        kind: u8,
        pattern: Vec<u8>,
        amount: u64,
        lifetime: u32,
    },
    Reserve {
        id: H256,
        offset: [u8; 33],
        proof: [u8; 64],
    },
    Reveal {
        id: H256,
        scalar: [u8; 32],
    },
}

pub struct Transaction {
    pub id: H256,
    pub key: [u8; 33],
    pub sender: H160,
    pub nonce: u64,
    pub fee: u64,
    pub action: Action,
}

fn array<const N: usize>(input: &mut &[u8]) -> Option<[u8; N]> {
    let (head, tail) = input.split_at_checked(N)?;
    *input = tail;
    head.try_into().ok()
}

impl Transaction {
    /// Validate the chain-bound payload, canonical DER signature and sender key.
    pub fn verify(wire: &[u8], chain_id: H256) -> Option<Self> {
        let (mut input, bounty) = if let Some(b) = wire.strip_prefix(BOUNTY_DOMAIN) {
            (b, true)
        } else {
            (wire.strip_prefix(TRANSFER_DOMAIN)?, false)
        };
        if array::<32>(&mut input)? != chain_id.0 {
            return None;
        }
        let tag = if bounty {
            array::<1>(&mut input)?[0]
        } else {
            0
        };
        if bounty && !(1..=3).contains(&tag) {
            return None;
        }
        let key = array::<33>(&mut input)?;
        let sender = address(&point(&key)?);
        let transfer = if bounty {
            None
        } else {
            Some(Action::Transfer {
                to: H160(array(&mut input)?),
                amount: u64::from_be_bytes(array(&mut input)?),
            })
        };
        let fee = u64::from_be_bytes(array(&mut input)?);
        let nonce = u64::from_be_bytes(array(&mut input)?);
        let action = match tag {
            0 => transfer?,
            1 => {
                let buyer = array(&mut input)?;
                point(&buyer)?;
                let kind = array::<1>(&mut input)?[0];
                let len = u16::from_be_bytes(array(&mut input)?) as usize;
                let (pattern, tail) = input.split_at_checked(len)?;
                input = tail;
                if !matches!(kind, 1 | 2)
                    || !(1..=40).contains(&len)
                    || !pattern
                        .iter()
                        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(b))
                {
                    return None;
                }
                Action::Open {
                    buyer,
                    kind,
                    pattern: pattern.to_vec(),
                    amount: u64::from_be_bytes(array(&mut input)?),
                    lifetime: u32::from_be_bytes(array(&mut input)?),
                }
            }
            2 => Action::Reserve {
                id: H256(array(&mut input)?),
                offset: array(&mut input)?,
                proof: array(&mut input)?,
            },
            3 => Action::Reveal {
                id: H256(array(&mut input)?),
                scalar: array(&mut input)?,
            },
            _ => return None,
        };
        let digest = sha2_256(&wire[..wire.len() - input.len()]);
        let len = array::<1>(&mut input)?[0] as usize;
        if input.len() != len || !(8..=72).contains(&len) {
            return None;
        }
        let signature = Signature::from_der(input).ok()?;
        if signature.normalize_s().is_some() || signature.to_der().as_bytes() != input {
            return None;
        }
        VerifyingKey::from_sec1_bytes(&key)
            .ok()?
            .verify_prehash(&digest, &signature)
            .ok()?;
        Some(Self {
            id: H256(sha2_256(wire)),
            sender,
            key,
            nonce,
            fee,
            action,
        })
    }
}

pub fn reservation(
    chain: H256,
    id: H256,
    finder: &[u8; 33],
    offset: &[u8; 33],
    proof: &[u8; 64],
    buyer: &[u8; 33],
) -> Option<H160> {
    let offset_key = point(offset)?;
    let mut message = b"VanityPoW/bounty-v1/reservation\0".to_vec();
    for field in [
        chain.as_bytes(),
        id.as_bytes(),
        finder.as_slice(),
        offset.as_slice(),
    ] {
        message.extend_from_slice(field);
    }
    let vk = k256::schnorr::VerifyingKey::from_bytes(&offset[1..]).ok()?;
    let sig = k256::schnorr::Signature::try_from(proof.as_slice()).ok()?;
    vk.verify_prehash(&sha2_256(&message), &sig).ok()?;
    let sum = ProjectivePoint::from(*point(buyer)?.as_affine()) + offset_key.as_affine();
    Some(address(&PublicKey::from_affine(sum.to_affine()).ok()?))
}

pub fn opens_offset(scalar: &[u8; 32], offset: &[u8; 33]) -> bool {
    SecretKey::from_slice(scalar)
        .ok()
        .is_some_and(|s| s.public_key().to_encoded_point(true).as_bytes() == offset)
}
