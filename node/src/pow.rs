use crate::service::Client;
use codec::{DecodeAll, Encode};
use k256::{elliptic_curve::PrimeField, ProjectivePoint, PublicKey, Scalar};
use sc_consensus_pow::{Error, PowAlgorithm};
use sp_blockchain::HeaderBackend;
use sp_core::{H256, U256};
use sp_runtime::{generic::BlockId, traits::Header as _, DigestItem};
use std::{
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};
use vanity_bounties::{wire, Job, ENGINE, GENESIS_TIME};
use vanite_runtime::{Header, OpaqueBlock as Block};

pub const MAX_TARGET: U256 = U256([u64::MAX, u64::MAX, u32::MAX as u64, 0]);
pub const SCHEDULE_KEY: &[u8] = b":vanitypow:asert:v1";

#[derive(Clone, Copy, Debug)]
pub struct Schedule {
    pub genesis_time: u64,
    pub initial_target: U256,
}

impl Schedule {
    pub const DEV: Self = Self {
        genesis_time: GENESIS_TIME,
        initial_target: MAX_TARGET,
    };

    pub fn from_storage(value: &[u8]) -> Result<Self, String> {
        let (time, target) = value
            .split_at_checked(8)
            .ok_or("truncated ASERT schedule")?;
        if target.len() != 20 {
            return Err("expected a 20-byte ASERT target".into());
        }
        let initial_target = U256::from_big_endian(target);
        let genesis_time = u64::from_be_bytes(time.try_into().unwrap());
        if genesis_time == 0 || initial_target.is_zero() {
            return Err("genesis time and target must be positive".into());
        }
        Ok(Self {
            genesis_time,
            initial_target,
        })
    }
}
const GROUP_ORDER: U256 = U256([
    0xbfd25e8cd0364141,
    0xbaaedce6af48a03b,
    0xfffffffffffffffe,
    u64::MAX,
]);

pub fn target(schedule: Schedule, height: u64, parent_time: u64) -> U256 {
    let schedule_error =
        i128::from(parent_time) - i128::from(schedule.genesis_time) - 60 * i128::from(height);
    let exp = schedule_error * 65536 / 600;
    let shifts = exp >> 16;
    let frac = exp - (shifts << 16);
    let factor = 65536
        + ((195766423245049 * frac
            + 971821376 * frac * frac
            + 5127 * frac * frac * frac
            + (1i128 << 47))
            >> 48);
    let value = schedule.initial_target * U256::from(factor as u64);
    let shift = shifts - 16;
    if shift >= 0 {
        if shift >= 160 || value > (MAX_TARGET >> shift as usize) {
            return MAX_TARGET;
        }
        return value << shift as usize;
    }
    (value >> (-shift).min(255) as usize)
        .max(U256::one())
        .min(MAX_TARGET)
}

pub fn work(t: U256) -> U256 {
    (U256::one() << 160) / (t + 1)
}

pub fn job(header: &Header) -> Option<Job> {
    let mut all = header.digest().logs.iter().filter_map(|d| match d {
        DigestItem::PreRuntime(id, bytes) if *id == ENGINE => Some(bytes),
        _ => None,
    });
    let found = Job::decode_all(&mut &all.next()?[..]).ok()?;
    all.next().is_none().then_some(found)
}

pub fn parent_time(h: &Header, schedule: Schedule) -> Result<u64, Error<Block>> {
    if *h.number() == 0 {
        Ok(schedule.genesis_time)
    } else {
        job(h).map(|j| j.timestamp).ok_or(Error::InvalidSeal)
    }
}

pub fn preheader(chain: H256, parent: &Header, pre_hash: H256, job: &Job, t: U256) -> Vec<u8> {
    let mut data = Vec::with_capacity(205);
    data.extend_from_slice(&1u32.to_be_bytes());
    data.extend_from_slice(chain.as_bytes());
    data.extend_from_slice(&(parent.number() + 1).to_be_bytes());
    data.extend_from_slice(parent.hash().as_bytes());
    // The SDK's unsealed header commits the state root, extrinsics root and all pre-runtime digests.
    data.extend_from_slice(pre_hash.as_bytes());
    data.extend_from_slice(&job.timestamp.to_be_bytes());
    data.extend_from_slice(job.recipient.as_bytes());
    data.extend_from_slice(&job.base);
    data.extend_from_slice(&job.extra);
    data.extend_from_slice(&t.to_big_endian()[12..]);
    data
}

pub fn candidate(pre: &[u8], counter: u64) -> Option<[u8; 20]> {
    if pre.len() != 205 {
        return None;
    }
    let base = wire::point(pre[136..169].try_into().ok()?)?;
    let mut bytes = b"VanityPoW/v0.1/preheader\0".to_vec();
    bytes.extend_from_slice(pre);
    let commit = sp_io::hashing::sha2_256(&bytes);
    let mut bytes = b"VanityPoW/v0.1/scalar\0".to_vec();
    bytes.extend_from_slice(&commit);
    let s = U256::from_big_endian(&sp_io::hashing::sha2_256(&bytes)) % (GROUP_ORDER - 1) + 1;
    let shift = Option::<Scalar>::from(Scalar::from_repr(s.to_big_endian().into()))?
        + Scalar::from(counter);
    let q = ProjectivePoint::from(*base.as_affine()) + ProjectivePoint::GENERATOR * shift;
    Some(wire::address(&PublicKey::from_affine(q.to_affine()).ok()?).0)
}

#[derive(Clone)]
pub struct VanityPow(pub Arc<Client>, pub Schedule);
impl VanityPow {
    pub fn parent(&self, hash: H256) -> Result<Header, Error<Block>> {
        self.0
            .header(hash)
            .map_err(Error::Client)?
            .ok_or(Error::NoBestHeader)
    }
    pub fn validate_time(&self, parent: &Header, j: &Job) -> Result<(), Error<Block>> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| Error::TooFarInFuture)?
            .as_secs();
        if j.timestamp > now.saturating_add(120) {
            return Err(Error::TooFarInFuture);
        }
        // Strictly increasing parent times also imply the eleven-block median constraint.
        if j.timestamp <= parent_time(parent, self.1)? || wire::point(&j.base).is_none() {
            return Err(Error::InvalidSeal);
        }
        Ok(())
    }
}

impl PowAlgorithm<Block> for VanityPow {
    type Difficulty = U256;
    fn difficulty(&self, hash: H256) -> Result<U256, Error<Block>> {
        let p = self.parent(hash)?;
        Ok(work(target(self.1, *p.number(), parent_time(&p, self.1)?)))
    }
    fn verify(
        &self,
        parent_id: &BlockId<Block>,
        pre_hash: &H256,
        digest: Option<&[u8]>,
        seal: &Vec<u8>,
        difficulty: U256,
    ) -> Result<bool, Error<Block>> {
        let parent_hash = self
            .0
            .expect_block_hash_from_id(parent_id)
            .map_err(Error::Client)?;
        let p = self.parent(parent_hash)?;
        let j = Job::decode_all(&mut digest.ok_or(Error::InvalidSeal)?).map_err(Error::Codec)?;
        self.validate_time(&p, &j)?;
        let t = target(self.1, *p.number(), parent_time(&p, self.1)?);
        let counter = u64::decode_all(&mut &seal[..]).map_err(Error::Codec)?;
        let pre = preheader(self.0.info().genesis_hash, &p, *pre_hash, &j, t);
        Ok(difficulty == work(t)
            && candidate(&pre, counter).is_some_and(|a| U256::from_big_endian(&a) <= t))
    }
}

pub fn seal(counter: u64) -> DigestItem {
    DigestItem::Seal(ENGINE, counter.encode())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn public_schedule_retargets_in_both_directions_and_preserves_dev_rules() {
        let mut anchor = 1_000u64.to_be_bytes().to_vec();
        anchor.extend_from_slice(&U256::from(1_000_000).to_big_endian()[12..]);
        let schedule = Schedule::from_storage(&anchor).unwrap();
        assert_eq!(target(schedule, 0, 1_000), U256::from(1_000_000));
        assert_eq!(target(schedule, 10, 1_000), U256::from(500_000));
        assert_eq!(target(schedule, 0, 1_600), U256::from(2_000_000));
        assert_eq!(target(schedule, 0, u64::MAX), MAX_TARGET);
        assert_eq!(target(schedule, u64::MAX, 1_000), U256::one());
        assert_eq!(target(Schedule::DEV, 1, GENESIS_TIME + 60), MAX_TARGET);
        assert!(Schedule::from_storage(&[0; 28]).is_err());
        assert!(Schedule::from_storage(&[1; 27]).is_err());
    }

}
