#![cfg_attr(not(feature = "std"), no_std)]
extern crate alloc;

pub mod issuance;
pub mod wire;
use codec::{Decode, DecodeWithMemTracking, Encode, MaxEncodedLen};
use frame_support::{pallet_prelude::*, traits::ConstU32};
pub use pallet::*;
use scale_info::TypeInfo;
use sp_core::{H160, H256};

pub const ENGINE: [u8; 4] = *b"pow_";
pub const GENESIS_TIME: u64 = 1_792_069_200;
pub type Pattern = BoundedVec<u8, ConstU32<40>>;

#[derive(
    Clone, Debug, PartialEq, Eq, Encode, Decode, DecodeWithMemTracking, TypeInfo, MaxEncodedLen,
)]
pub struct Job {
    pub timestamp: u64,
    pub recipient: H160,
    pub base: [u8; 33],
    pub extra: [u8; 16],
}

#[derive(
    Clone, Debug, PartialEq, Eq, Encode, Decode, DecodeWithMemTracking, TypeInfo, MaxEncodedLen,
)]
pub enum Status {
    Open,
    Paid {
        finder: H160,
        scalar: [u8; 32],
        height: u64,
    },
}

#[derive(
    Clone, Debug, PartialEq, Eq, Encode, Decode, DecodeWithMemTracking, TypeInfo, MaxEncodedLen,
)]
pub struct Record {
    pub funder: H160,
    pub buyer: [u8; 33],
    pub kind: u8,
    pub pattern: Pattern,
    pub amount: u64,
    pub opening: u64,
    pub refund: u64,
    pub status: Status,
}

#[derive(
    Clone, Debug, PartialEq, Eq, Encode, Decode, DecodeWithMemTracking, TypeInfo, MaxEncodedLen,
)]
pub struct ClaimProof {
    pub scalar: [u8; 32],
    pub preheader: [u8; 205],
    pub counter: u64,
}

pub const CLEANUP_PER_BLOCK: usize = 32;

#[frame_support::pallet]
pub mod pallet {
    use super::*;
    use codec::DecodeAll;
    use frame_support::traits::{
        fungible::{Inspect, Mutate, MutateHold},
        tokens::{Fortitude::Polite, Precision::Exact, Preservation::Preserve, Restriction::Free},
    };
    use frame_system::pallet_prelude::*;
    use sp_runtime::{traits::SaturatedConversion, DigestItem};

    #[pallet::config]
    pub trait Config: frame_system::Config<AccountId = H160, Hash = H256, Nonce = u64> {
        type Currency: Mutate<H160, Balance = u64>
            + MutateHold<H160, Reason = Self::BountyHoldReason>;
        type BountyHoldReason: From<HoldReason>;
    }
    #[pallet::pallet]
    pub struct Pallet<T>(_);
    #[pallet::composite_enum]
    pub enum HoldReason {
        #[codec(index = 0)]
        Principal,
    }
    #[pallet::storage]
    pub type Bounties<T> = StorageMap<_, Blake2_128Concat, H256, Record>;
    // SCALE preserves byte arrays. Big-endian deadlines make trie iteration oldest-first.
    #[pallet::storage]
    pub type Deadlines<T> = StorageMap<_, Identity, ([u8; 8], H256), ()>;
    #[pallet::storage]
    pub type Fees<T> = StorageValue<_, u64, ValueQuery>;

    #[pallet::event]
    #[pallet::generate_deposit(pub(super) fn deposit_event)]
    pub enum Event<T: Config> {
        Opened(H256),
        Paid(H256, H160, [u8; 32]),
        Refunded(H256),
    }

    #[pallet::error]
    pub enum Error<T> {
        Funds,
        Overflow,
        Lifetime,
        Unknown,
        Status,
        Deadline,
        Proof,
        Pattern,
    }

    #[pallet::hooks]
    impl<T: Config> Hooks<BlockNumberFor<T>> for Pallet<T> {
        fn on_initialize(n: BlockNumberFor<T>) -> Weight {
            let height: u64 = n.saturated_into();
            let due: alloc::vec::Vec<_> = Deadlines::<T>::iter_keys()
                .take(CLEANUP_PER_BLOCK)
                .take_while(|(deadline, _)| u64::from_be_bytes(*deadline) <= height)
                .collect();
            let count = due.len() as u64;
            for (_, id) in due {
                Self::settle(id, height).expect("deadline and held principal created together");
            }
            Weight::from_parts(30_000_000 + 300_000_000 * count, 1024 + 8192 * count)
        }

        fn on_finalize(n: BlockNumberFor<T>) {
            let digest = frame_system::Pallet::<T>::digest();
            let mut jobs = digest.logs.iter().filter_map(|d| match d {
                DigestItem::PreRuntime(id, bytes) if *id == ENGINE => Some(bytes),
                _ => None,
            });
            let bytes = jobs.next().expect("missing VanityPoW author");
            assert!(jobs.next().is_none(), "duplicate VanityPoW author");
            let job = Job::decode_all(&mut &bytes[..]).expect("invalid VanityPoW job");
            // Transaction execution already removed these fees from issuance.
            let reward = issuance::subsidy(n.saturated_into())
                .checked_add(Fees::<T>::take())
                .expect("reward overflow");
            assert!(
                T::Currency::total_issuance()
                    .checked_add(reward)
                    .is_some_and(|supply| supply <= issuance::SUPPLY_CEILING),
                "reward exceeds the testnet supply ceiling"
            );
            // A zero reward cannot create a balances account after the subsidy ends.
            if reward != 0 {
                T::Currency::mint_into(&job.recipient, reward)
                    .expect("reward must fit the native ledger");
            }
        }
    }

    #[pallet::call]
    impl<T: Config> Pallet<T> {
        #[pallet::call_index(0)]
        #[pallet::weight(Weight::from_parts(500_000_000, 4096))]
        pub fn transfer(origin: OriginFor<T>, to: H160, amount: u64) -> DispatchResult {
            let sender = ensure_signed(origin)?;
            ensure!(amount > 0, Error::<T>::Funds);
            T::Currency::transfer(&sender, &to, amount, Preserve)?;
            Ok(())
        }

        #[pallet::call_index(1)]
        #[pallet::weight(Weight::from_parts(90_000_000_000, 8192))]
        #[frame_support::transactional]
        pub fn open(
            origin: OriginFor<T>,
            buyer: [u8; 33],
            kind: u8,
            pattern: Pattern,
            amount: u64,
            lifetime: u32,
        ) -> DispatchResult {
            let funder = ensure_signed(origin)?;
            ensure!(wire::point(&buyer).is_some(), Error::<T>::Proof);
            ensure!(
                matches!(kind, 1 | 2)
                    && !pattern.is_empty()
                    && pattern
                        .iter()
                        .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(c)),
                Error::<T>::Pattern
            );
            ensure!(amount >= issuance::COIN, Error::<T>::Funds);
            ensure!((6..=1440).contains(&lifetime), Error::<T>::Lifetime);
            let opening = Self::height();
            let refund = opening
                .checked_add(lifetime.into())
                .ok_or(Error::<T>::Overflow)?;
            let nonce = frame_system::Pallet::<T>::account_nonce(funder)
                .checked_sub(1)
                .ok_or(Error::<T>::Overflow)?;
            let terms = (&buyer, kind, &pattern, amount, lifetime).encode();
            let id = wire::bounty_id(Self::genesis(), funder, &terms, nonce);
            ensure!(!Bounties::<T>::contains_key(id), Error::<T>::Status);
            T::Currency::hold(&HoldReason::Principal.into(), &funder, amount)?;
            Deadlines::<T>::insert((refund.to_be_bytes(), id), ());
            Bounties::<T>::insert(
                id,
                Record {
                    funder,
                    buyer,
                    kind,
                    pattern,
                    amount,
                    opening,
                    refund,
                    status: Status::Open,
                },
            );
            Self::deposit_event(Event::Opened(id));
            Ok(())
        }

        #[pallet::call_index(2)]
        #[pallet::weight((Weight::from_parts(40_000_000_000, 12_288), DispatchClass::Operational))]
        #[frame_support::transactional]
        pub fn claim(origin: OriginFor<T>, id: H256, proof: ClaimProof) -> DispatchResult {
            let finder = ensure_signed(origin)?;
            let mut record = Self::check_claim(finder, id, &proof)?;
            if record.funder == finder {
                T::Currency::release(&HoldReason::Principal.into(), &finder, record.amount, Exact)?;
            } else {
                T::Currency::transfer_on_hold(
                    &HoldReason::Principal.into(),
                    &record.funder,
                    &finder,
                    record.amount,
                    Exact,
                    Free,
                    Polite,
                )?;
            }
            record.status = Status::Paid {
                finder,
                scalar: proof.scalar,
                height: Self::height(),
            };
            Bounties::<T>::insert(id, record);
            Self::deposit_event(Event::Paid(id, finder, proof.scalar));
            Ok(())
        }

        #[pallet::call_index(3)]
        #[pallet::weight(Weight::from_parts(500_000_000, 8192))]
        #[frame_support::transactional]
        pub fn refund(origin: OriginFor<T>, id: H256) -> DispatchResult {
            ensure_signed(origin)?;
            Self::settle(id, Self::height())
        }
    }

    impl<T: Config> Pallet<T> {
        pub fn height() -> u64 {
            frame_system::Pallet::<T>::block_number().saturated_into()
        }
        fn genesis() -> H256 {
            frame_system::Pallet::<T>::block_hash(BlockNumberFor::<T>::default())
        }

        pub fn check_claim(
            finder: H160,
            id: H256,
            proof: &ClaimProof,
        ) -> Result<Record, DispatchError> {
            let record = Bounties::<T>::get(id).ok_or(Error::<T>::Unknown)?;
            ensure!(record.status == Status::Open, Error::<T>::Status);
            ensure!(
                Self::height() > record.opening && Self::height() < record.refund,
                Error::<T>::Deadline
            );
            let address = wire::claim_address(Self::genesis(), id, finder, &record.buyer, proof)
                .ok_or(Error::<T>::Proof)?;
            let hex = hex::encode(address);
            let matches = if record.kind == 1 {
                hex.as_bytes().starts_with(&record.pattern)
            } else {
                hex.as_bytes().ends_with(&record.pattern)
            };
            ensure!(matches, Error::<T>::Pattern);
            Ok(record)
        }

        fn settle(id: H256, height: u64) -> DispatchResult {
            let record = Bounties::<T>::get(id).ok_or(Error::<T>::Unknown)?;
            ensure!(height >= record.refund, Error::<T>::Deadline);
            if record.status == Status::Open {
                T::Currency::release(
                    &HoldReason::Principal.into(),
                    &record.funder,
                    record.amount,
                    Exact,
                )?;
                Self::deposit_event(Event::Refunded(id));
            }
            Deadlines::<T>::remove((record.refund.to_be_bytes(), id));
            Bounties::<T>::remove(id);
            Ok(())
        }
    }
}
