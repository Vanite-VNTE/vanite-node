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
pub type Wire = BoundedVec<u8, ConstU32<512>>;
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
    Reserved {
        finder: [u8; 33],
        offset: [u8; 33],
        height: u64,
    },
    Paid {
        finder: H160,
        scalar: [u8; 32],
        height: u64,
    },
    Expired,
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

#[frame_support::pallet]
pub mod pallet {
    use super::*;
    use crate::wire::{Action, Transaction};
    use codec::DecodeAll;
    use frame_support::{
        storage::{with_transaction, TransactionOutcome},
        traits::{
            fungible::{Inspect, Mutate, MutateHold},
            tokens::{
                Fortitude::Polite, Precision::Exact, Preservation::Expendable, Restriction::Free,
            },
        },
    };
    use frame_system::pallet_prelude::*;
    use sp_runtime::{traits::SaturatedConversion, DigestItem};

    #[pallet::config]
    pub trait Config: frame_system::Config<AccountId = H160, Hash = H256> {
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
    #[pallet::storage]
    pub type Expiries<T> =
        StorageMap<_, Twox64Concat, u64, BoundedVec<H256, ConstU32<32>>, ValueQuery>;
    #[pallet::storage]
    pub type Nonces<T> = StorageMap<_, Blake2_128Concat, H160, u64, ValueQuery>;
    #[pallet::storage]
    pub type Fees<T> = StorageValue<_, u64, ValueQuery>;

    #[pallet::event]
    #[pallet::generate_deposit(pub(super) fn deposit_event)]
    pub enum Event<T: Config> {
        Opened(H256),
        Reserved(H256, H160),
        Paid(H256, H160),
        Expired(H256),
    }

    #[pallet::error]
    pub enum Error<T> {
        Wire,
        Nonce,
        Funds,
        Overflow,
        Lifetime,
        ExpiryFull,
        Unknown,
        Status,
        Deadline,
        Proof,
        Match,
    }

    #[pallet::hooks]
    impl<T: Config> Hooks<BlockNumberFor<T>> for Pallet<T> {
        fn on_initialize(n: BlockNumberFor<T>) -> Weight {
            let height: u64 = n.saturated_into();
            let due = Expiries::<T>::take(height);
            let count = due.len() as u64;
            for id in due {
                Bounties::<T>::mutate(id, |record| {
                    let record = record
                        .as_mut()
                        .expect("expiry index refers to a live bounty");
                    T::Currency::release(
                        &HoldReason::Principal.into(),
                        &record.funder,
                        record.amount,
                        Exact,
                    )
                    .expect("indexed bounty principal is held");
                    frame_system::Pallet::<T>::dec_providers(&record.funder)
                        .expect("bounty owns its provider");
                    record.status = Status::Expired;
                });
                Self::deposit_event(Event::Expired(id));
            }
            Weight::from_parts(30_000_000 + 150_000_000 * count, 512 + 4096 * count)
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
        #[pallet::weight(Weight::from_parts(100_000_000_000, 12_288))]
        #[pallet::authorize(|_source, wire| Self::authorize_wire(wire))]
        #[pallet::weight_of_authorize(Weight::from_parts(100_000_000_000, 12_288))]
        #[frame_support::transactional]
        pub fn submit(origin: OriginFor<T>, wire: Wire) -> DispatchResult {
            frame_system::ensure_authorized(origin)?;
            let chain = frame_system::Pallet::<T>::block_hash(BlockNumberFor::<T>::default());
            let tx = Transaction::verify(&wire, chain).ok_or(Error::<T>::Wire)?;
            Self::apply(tx, chain)
        }
    }

    impl<T: Config> Pallet<T> {
        fn apply(tx: Transaction, chain: H256) -> DispatchResult {
            let height: u64 = frame_system::Pallet::<T>::block_number().saturated_into();
            ensure!(Nonces::<T>::get(tx.sender) == tx.nonce, Error::<T>::Nonce);
            let next = tx.nonce.checked_add(1).ok_or(Error::<T>::Overflow)?;
            T::Currency::burn_from(&tx.sender, tx.fee, Expendable, Exact, Polite)?;
            Fees::<T>::try_mutate(|v| {
                *v = v.checked_add(tx.fee).ok_or(Error::<T>::Overflow)?;
                Ok::<_, DispatchError>(())
            })?;
            match tx.action {
                Action::Transfer { to, amount } => {
                    ensure!(
                        amount > 0 && T::Currency::balance(&tx.sender) >= amount,
                        Error::<T>::Funds
                    );
                    T::Currency::transfer(&tx.sender, &to, amount, Expendable)?;
                }
                Action::Open {
                    buyer,
                    kind,
                    pattern,
                    amount,
                    lifetime,
                } => {
                    ensure!(
                        amount > 0 && (6..=1440).contains(&lifetime),
                        Error::<T>::Lifetime
                    );
                    ensure!(!Bounties::<T>::contains_key(tx.id), Error::<T>::Status);
                    let refund = height
                        .checked_add(lifetime as u64)
                        .ok_or(Error::<T>::Overflow)?;
                    Expiries::<T>::try_mutate(refund, |ids| {
                        let index = ids.binary_search(&tx.id).unwrap_err();
                        ids.try_insert(index, tx.id)
                            .map_err(|_| Error::<T>::ExpiryFull)?;
                        Ok::<_, DispatchError>(())
                    })?;
                    // The bounty owns a provider so its entire principal can be held, including the last coin.
                    frame_system::Pallet::<T>::inc_providers(&tx.sender);
                    T::Currency::hold(&HoldReason::Principal.into(), &tx.sender, amount)?;
                    Bounties::<T>::insert(
                        tx.id,
                        Record {
                            funder: tx.sender,
                            buyer,
                            kind,
                            pattern: pattern.try_into().map_err(|_| Error::<T>::Match)?,
                            amount,
                            opening: height,
                            refund,
                            status: Status::Open,
                        },
                    );
                    Self::deposit_event(Event::Opened(tx.id));
                }
                Action::Reserve { id, offset, proof } => {
                    Bounties::<T>::try_mutate(id, |entry| {
                        let r = entry.as_mut().ok_or(Error::<T>::Unknown)?;
                        ensure!(r.status == Status::Open, Error::<T>::Status);
                        ensure!(
                            height > r.opening && height <= r.refund - 5,
                            Error::<T>::Deadline
                        );
                        let candidate =
                            wire::reservation(chain, id, &tx.key, &offset, &proof, &r.buyer)
                                .ok_or(Error::<T>::Proof)?;
                        let hex = hex::encode(candidate.as_bytes());
                        let matches = if r.kind == 1 {
                            hex.as_bytes().starts_with(&r.pattern)
                        } else {
                            hex.as_bytes().ends_with(&r.pattern)
                        };
                        ensure!(matches, Error::<T>::Match);
                        r.status = Status::Reserved {
                            finder: tx.key,
                            offset,
                            height,
                        };
                        Ok::<_, DispatchError>(())
                    })?;
                    Self::deposit_event(Event::Reserved(id, tx.sender));
                }
                Action::Reveal { id, scalar } => {
                    let finder = Bounties::<T>::try_mutate(id, |entry| {
                        let r = entry.as_mut().ok_or(Error::<T>::Unknown)?;
                        let Status::Reserved {
                            finder,
                            offset,
                            height: reserved,
                        } = &r.status
                        else {
                            return Err(Error::<T>::Status.into());
                        };
                        ensure!(
                            height > *reserved && height < r.refund,
                            Error::<T>::Deadline
                        );
                        ensure!(wire::opens_offset(&scalar, offset), Error::<T>::Proof);
                        let payee = wire::address(&wire::point(finder).ok_or(Error::<T>::Proof)?);
                        if r.funder == payee {
                            T::Currency::release(
                                &HoldReason::Principal.into(),
                                &r.funder,
                                r.amount,
                                Exact,
                            )?;
                        } else {
                            T::Currency::transfer_on_hold(
                                &HoldReason::Principal.into(),
                                &r.funder,
                                &payee,
                                r.amount,
                                Exact,
                                Free,
                                Polite,
                            )?;
                        }
                        frame_system::Pallet::<T>::dec_providers(&r.funder)?;
                        Expiries::<T>::mutate_exists(r.refund, |bucket| {
                            if let Some(ids) = bucket {
                                ids.retain(|v| *v != id);
                                if ids.is_empty() {
                                    *bucket = None
                                }
                            }
                        });
                        r.status = Status::Paid {
                            finder: payee,
                            scalar,
                            height,
                        };
                        Ok::<_, DispatchError>(payee)
                    })?;
                    Self::deposit_event(Event::Paid(id, finder));
                }
            }
            Nonces::<T>::insert(tx.sender, next);
            Ok(())
        }

        fn authorize_wire(
            wire: &Wire,
        ) -> Result<(ValidTransaction, Weight), TransactionValidityError> {
            let chain = frame_system::Pallet::<T>::block_hash(BlockNumberFor::<T>::default());
            let tx = Transaction::verify(wire, chain).ok_or(InvalidTransaction::BadProof)?;
            let key = (tx.sender, tx.nonce);
            let applied: DispatchResult =
                with_transaction(|| TransactionOutcome::Rollback(Self::apply(tx, chain)));
            applied.map_err(|_| InvalidTransaction::Call)?;
            let valid = ValidTransaction::with_tag_prefix("VanityPoW")
                .and_provides(key)
                .longevity(64)
                .propagate(true)
                .build()?;
            Ok((valid, Weight::zero()))
        }
    }
}
