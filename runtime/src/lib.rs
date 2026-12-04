#![cfg_attr(not(feature = "std"), no_std)]
extern crate alloc;

use alloc::vec::Vec;
use codec::{Decode, DecodeWithMemTracking, Encode};
use frame_support::{
    derive_impl, parameter_types,
    traits::{ConstU64, ConstU8, Contains, Imbalance, OnUnbalanced},
    weights::{ConstantMultiplier, Weight, WeightToFee},
};
use scale_info::TypeInfo;
use sp_core::{H160, H256};
use sp_runtime::{
    generic,
    traits::{BlakeTwo256, IdentifyAccount, IdentityLookup, Lazy, Verify},
};
use sp_version::RuntimeVersion;

pub type Header = generic::Header<u64, BlakeTwo256>;
pub type Block = generic::Block<Header, UncheckedExtrinsic>;
pub type OpaqueBlock = generic::Block<Header, sp_runtime::OpaqueExtrinsic>;
#[derive(Clone, Eq, PartialEq, Debug, Encode, Decode, DecodeWithMemTracking, TypeInfo)]
pub struct AccountSignature(pub [u8; 65]);
pub struct NativeSigner(H160);
impl IdentifyAccount for NativeSigner {
    type AccountId = H160;
    fn into_account(self) -> H160 {
        self.0
    }
}
impl Verify for AccountSignature {
    type Signer = NativeSigner;
    fn verify<L: Lazy<[u8]>>(&self, mut message: L, signer: &H160) -> bool {
        // Recoverable secp256k1 with canonical low S and an unshifted recovery ID.
        const HALF_ORDER: [u8; 32] = [
            0x7f, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
            0xff, 0xff, 0x5d, 0x57, 0x6e, 0x73, 0x57, 0xa4, 0x50, 0x1d, 0xdf, 0xe9, 0x2f, 0x46,
            0x68, 0x1b, 0x20, 0xa0,
        ];
        if self.0[64] > 1 || self.0[32..64] > HALF_ORDER[..] {
            return false;
        }
        let digest = sp_io::hashing::blake2_256(message.get());
        sp_io::crypto::secp256k1_ecdsa_recover(&self.0, &digest)
            .is_ok_and(|key| &sp_io::hashing::keccak_256(&key)[12..] == signer.as_bytes())
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Encode, Decode, DecodeWithMemTracking, TypeInfo)]
pub struct CheckBounty;
impl sp_runtime::traits::TransactionExtension<RuntimeCall> for CheckBounty {
    const IDENTIFIER: &'static str = "CheckBounty";
    type Implicit = ();
    type Val = ();
    type Pre = ();
    fn weight(&self, call: &RuntimeCall) -> Weight {
        match call {
            RuntimeCall::Bounties(vanity_bounties::Call::claim { .. }) => {
                Weight::from_parts(40_000_000_000, 4096)
            }
            _ => Weight::zero(),
        }
    }
    fn validate(
        &self,
        origin: RuntimeOrigin,
        call: &RuntimeCall,
        _: &sp_runtime::traits::DispatchInfoOf<RuntimeCall>,
        _: usize,
        _: (),
        _: &impl sp_runtime::traits::Implication,
        _: sp_runtime::transaction_validity::TransactionSource,
    ) -> sp_runtime::traits::ValidateResult<(), RuntimeCall> {
        use sp_runtime::transaction_validity::{InvalidTransaction, ValidTransaction};
        let sender = frame_system::ensure_signed(origin.clone())
            .map_err(|_| InvalidTransaction::BadSigner)?;
        let valid = match call {
            RuntimeCall::Bounties(vanity_bounties::Call::claim { id, proof }) => {
                let record = Bounties::check_claim(sender, *id, proof)
                    .map_err(|_| InvalidTransaction::Call)?;
                ValidTransaction::with_tag_prefix("VaniteClaim")
                    .and_provides(id)
                    .longevity(record.refund - Bounties::height())
                    .build()?
            }
            RuntimeCall::Bounties(_) => ValidTransaction::default(),
            _ => return Err(InvalidTransaction::Call.into()),
        };
        Ok((valid, (), origin))
    }
    sp_runtime::impl_tx_ext_default!(RuntimeCall; prepare);
}

pub type NativeExtensions = (
    frame_system::CheckNonZeroSender<Runtime>,
    frame_system::CheckSpecVersion<Runtime>,
    frame_system::CheckTxVersion<Runtime>,
    frame_system::CheckGenesis<Runtime>,
    frame_system::CheckEra<Runtime>,
    frame_system::CheckNonce<Runtime>,
    frame_system::CheckWeight<Runtime>,
    pallet_transaction_payment::ChargeTransactionPayment<Runtime>,
    CheckBounty,
);
pub type UncheckedExtrinsic =
    generic::UncheckedExtrinsic<H160, RuntimeCall, AccountSignature, NativeExtensions>;
pub type Executive = frame_executive::Executive<
    Runtime,
    Block,
    frame_system::ChainContext<Runtime>,
    Runtime,
    AllPalletsWithSystem,
>;

#[sp_version::runtime_version]
pub const VERSION: RuntimeVersion = RuntimeVersion {
    spec_name: alloc::borrow::Cow::Borrowed("vanite-testnet-v3"),
    impl_name: alloc::borrow::Cow::Borrowed("vanite-testnet-v3"),
    authoring_version: 1,
    spec_version: 3,
    impl_version: 1,
    apis: RUNTIME_API_VERSIONS,
    transaction_version: 3,
    system_version: 1,
};

#[frame_support::runtime]
mod runtime {
    #[runtime::runtime]
    #[runtime::derive(
        RuntimeCall,
        RuntimeEvent,
        RuntimeError,
        RuntimeOrigin,
        RuntimeFreezeReason,
        RuntimeHoldReason,
        RuntimeSlashReason,
        RuntimeLockId,
        RuntimeTask,
        RuntimeViewFunction
    )]
    pub struct Runtime;
    #[runtime::pallet_index(0)]
    pub type System = frame_system;
    #[runtime::pallet_index(1)]
    pub type Balances = pallet_balances;
    #[runtime::pallet_index(2)]
    pub type Bounties = vanity_bounties;
    #[runtime::pallet_index(3)]
    pub type TransactionPayment = pallet_transaction_payment;
}

parameter_types! { pub const Version: RuntimeVersion = VERSION; }
pub struct NativeCalls;
impl Contains<RuntimeCall> for NativeCalls {
    fn contains(call: &RuntimeCall) -> bool {
        matches!(call, RuntimeCall::Bounties(_))
    }
}
#[derive_impl(frame_system::config_preludes::SolochainDefaultConfig)]
impl frame_system::Config for Runtime {
    type Block = Block;
    type AccountId = H160;
    type Lookup = IdentityLookup<H160>;
    type AccountData = pallet_balances::AccountData<u64>;
    type BlockHashCount = ConstU64<2400>;
    type BaseCallFilter = NativeCalls;
    type Nonce = u64;
    type Version = Version;
}

#[derive_impl(pallet_balances::config_preludes::TestDefaultConfig)]
impl pallet_balances::Config for Runtime {
    type AccountStore = System;
    type WeightInfo = pallet_balances::weights::SubstrateWeight<Runtime>;
}
pub struct ExecutionFee;
impl WeightToFee for ExecutionFee {
    type Balance = u64;
    fn weight_to_fee(weight: &Weight) -> u64 {
        weight.ref_time().div_ceil(2000)
    }
}
type FeeCredit = frame_support::traits::fungible::Credit<H160, Balances>;
pub struct AuthorFees;
impl OnUnbalanced<FeeCredit> for AuthorFees {
    fn on_nonzero_unbalanced(credit: FeeCredit) {
        // Dropping credit reduces issuance. Finalization reissues the fee once to the PoW author.
        vanity_bounties::Fees::<Runtime>::mutate(|fees| {
            *fees = fees
                .checked_add(credit.peek())
                .expect("fees bounded by issuance")
        });
    }
}
parameter_types! { pub FeeMultiplier: pallet_transaction_payment::Multiplier = pallet_transaction_payment::Multiplier::from_u32(1); }
impl pallet_transaction_payment::Config for Runtime {
    type RuntimeEvent = RuntimeEvent;
    type OnChargeTransaction = pallet_transaction_payment::FungibleAdapter<Balances, AuthorFees>;
    type OperationalFeeMultiplier = ConstU8<5>;
    type WeightToFee = ExecutionFee;
    type LengthToFee = ConstantMultiplier<u64, ConstU64<100>>;
    type FeeMultiplierUpdate = pallet_transaction_payment::ConstFeeMultiplier<FeeMultiplier>;
    type WeightInfo = pallet_transaction_payment::weights::SubstrateWeight<Runtime>;
}
impl vanity_bounties::Config for Runtime {
    type Currency = Balances;
    type BountyHoldReason = RuntimeHoldReason;
}

pub mod ledger {
    use super::*;
    #[derive(Encode, Decode, TypeInfo)]
    pub struct Issuance {
        pub decimals: u8,
        pub halving_interval: u64,
        pub initial_subsidy: u64,
        pub supply_ceiling: u64,
        pub subsidy: u64,
        pub total_issuance: u64,
    }
    sp_api::decl_runtime_apis! {
        pub trait VanityLedger {
            fn account(who: H160) -> (u64, u64, u64);
            fn fee(xt: UncheckedExtrinsic, length: u32) -> u64;
            fn outcomes() -> Vec<(u32, bool, u64)>;
            fn bounty(id: H256) -> Option<vanity_bounties::Record>;
        }
        pub trait VanityIssuance {
            fn issuance(height: u64) -> Issuance;
        }
    }
}

pub const TESTNET_PRESET: &str = "vanite-testnet-v3";

sp_runtime::impl_opaque_keys! { pub struct SessionKeys {} }
use sp_runtime::traits::Block as BlockT;
sp_api::impl_runtime_apis! {
    impl sp_api::Core<Block> for Runtime {
        fn version() -> RuntimeVersion { VERSION }
        fn execute_block(block: <Block as BlockT>::LazyBlock) { Executive::execute_block(block); }
        fn initialize_block(header: &Header) -> sp_runtime::ExtrinsicInclusionMode { Executive::initialize_block(header) }
    }
    impl sp_api::Metadata<Block> for Runtime {
        fn metadata() -> sp_core::OpaqueMetadata { sp_core::OpaqueMetadata::new(Runtime::metadata().into()) }
        fn metadata_at_version(version: u32) -> Option<sp_core::OpaqueMetadata> { Runtime::metadata_at_version(version) }
        fn metadata_versions() -> Vec<u32> { Runtime::metadata_versions() }
    }
    impl sp_block_builder::BlockBuilder<Block> for Runtime {
        fn apply_extrinsic(xt: UncheckedExtrinsic) -> sp_runtime::ApplyExtrinsicResult { Executive::apply_extrinsic(xt) }
        fn finalize_block() -> Header { Executive::finalize_block() }
        fn inherent_extrinsics(data: sp_inherents::InherentData) -> Vec<UncheckedExtrinsic> { data.create_extrinsics() }
        fn check_inherents(block: <Block as BlockT>::LazyBlock, data: sp_inherents::InherentData) -> sp_inherents::CheckInherentsResult { data.check_extrinsics(&block) }
    }
    impl sp_transaction_pool::runtime_api::TaggedTransactionQueue<Block> for Runtime {
        fn validate_transaction(source: sp_runtime::transaction_validity::TransactionSource, tx: UncheckedExtrinsic, hash: H256) -> sp_runtime::transaction_validity::TransactionValidity {
            Executive::validate_transaction(source, tx, hash)
        }
    }
    impl sp_offchain::OffchainWorkerApi<Block> for Runtime {
        fn offchain_worker(header: &Header) { Executive::offchain_worker(header) }
    }
    impl sp_session::SessionKeys<Block> for Runtime {
        fn generate_session_keys(owner: Vec<u8>, seed: Option<Vec<u8>>) -> sp_session::OpaqueGeneratedSessionKeys { SessionKeys::generate(&owner, seed).into() }
        fn decode_session_keys(encoded: Vec<u8>) -> Option<Vec<(Vec<u8>, sp_core::crypto::KeyTypeId)>> { SessionKeys::decode_into_raw_public_keys(&encoded) }
    }
    impl sp_genesis_builder::GenesisBuilder<Block> for Runtime {
        fn build_state(config: Vec<u8>) -> sp_genesis_builder::Result { frame_support::genesis_builder_helper::build_state::<RuntimeGenesisConfig>(config) }
        fn get_preset(id: &Option<sp_genesis_builder::PresetId>) -> Option<Vec<u8>> {
            frame_support::genesis_builder_helper::get_preset::<RuntimeGenesisConfig>(id, |name| {
                (name == TESTNET_PRESET).then(|| br#"{"balances":{"balances":[]}}"#.to_vec())
            })
        }
        fn preset_names() -> Vec<sp_genesis_builder::PresetId> { alloc::vec![TESTNET_PRESET.into()] }
    }
    impl ledger::VanityIssuance<Block> for Runtime {
        fn issuance(height: u64) -> ledger::Issuance {
            use vanity_bounties::issuance::*;
            ledger::Issuance { decimals: DECIMALS, halving_interval: HALVING_INTERVAL,
                initial_subsidy: INITIAL_SUBSIDY, supply_ceiling: SUPPLY_CEILING,
                subsidy: subsidy(height), total_issuance: Balances::total_issuance() }
        }
    }
    impl ledger::VanityLedger<Block> for Runtime {
        fn account(who: H160) -> (u64, u64, u64) {
            use frame_support::traits::fungible::{Inspect, InspectHold};
            (Balances::balance(&who), Balances::total_balance_on_hold(&who), System::account_nonce(who))
        }
        fn fee(xt: UncheckedExtrinsic, length: u32) -> u64 {
            use frame_support::dispatch::GetDispatchInfo;
            let tip = match &xt.preamble {
                generic::Preamble::Signed(_, _, extensions) => extensions.7.tip(),
                _ => return 0,
            };
            TransactionPayment::compute_fee(length, &xt.get_dispatch_info(), tip)
        }
        fn outcomes() -> Vec<(u32, bool, u64)> {
            use alloc::collections::BTreeMap;
            let mut rows = BTreeMap::<u32,(bool,u64)>::new();
            for event in System::read_events_no_consensus() {
                if let frame_system::Phase::ApplyExtrinsic(index) = event.phase {
                    match &event.event {
                        RuntimeEvent::System(frame_system::Event::ExtrinsicSuccess { .. }) => rows.entry(index).or_default().0 = true,
                        RuntimeEvent::System(frame_system::Event::ExtrinsicFailed { .. }) => rows.entry(index).or_default().0 = false,
                        RuntimeEvent::TransactionPayment(pallet_transaction_payment::Event::TransactionFeePaid { actual_fee, .. }) => rows.entry(index).or_default().1 = *actual_fee,
                        _ => (),
                    }
                }
            }
            rows.into_iter().map(|(i,(ok,fee))| (i,ok,fee)).collect()
        }
        fn bounty(id: H256) -> Option<vanity_bounties::Record> { vanity_bounties::Bounties::<Runtime>::get(id) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use frame_support::traits::{
        fungible::Mutate,
        tokens::{Fortitude::Polite, Precision::Exact, Preservation::Expendable},
        Hooks,
    };
    use sp_runtime::{BuildStorage, Digest, DigestItem};
    use vanity_bounties::{issuance::COIN, Fees, Job, ENGINE};

    #[test]
    fn selected_block_authors_receive_scheduled_subsidies_and_recycled_fees() {
        let genesis = RuntimeGenesisConfig::default().build_storage().unwrap();
        sp_io::TestExternalities::new(genesis).execute_with(|| {
            let payer = H160::repeat_byte(1);
            let miner = H160::repeat_byte(2);
            let finalize = |height, recipient| {
                let job = Job {
                    timestamp: height,
                    recipient,
                    base: [0; 33],
                    extra: [0; 16],
                };
                System::set_block_number(height - 1);
                System::initialize(
                    &height,
                    &H256::default(),
                    &Digest {
                        logs: alloc::vec![DigestItem::PreRuntime(ENGINE, job.encode())],
                    },
                );
                Bounties::on_finalize(height);
            };
            assert_eq!(Balances::total_issuance(), 0);
            finalize(1, payer);
            assert_eq!(Balances::free_balance(payer), 50 * COIN);
            finalize(2_100_000, miner);
            finalize(2_100_001, miner);
            assert_eq!(Balances::free_balance(miner), 75 * COIN);
            finalize(69_300_000, miner);
            let supply = Balances::total_issuance();
            assert_eq!(supply, 125 * COIN + 1);
            Balances::burn_from(&payer, 17, Expendable, Exact, Polite).unwrap();
            Fees::<Runtime>::put(17);
            let fee_miner = H160::repeat_byte(3);
            let unpaid_miner = H160::repeat_byte(4);
            finalize(69_300_001, fee_miner);
            finalize(69_300_002, unpaid_miner);
            assert_eq!(Balances::total_issuance(), supply);
            assert_eq!(Balances::free_balance(miner), 75 * COIN + 1);
            assert_eq!(Balances::free_balance(fee_miner), 17);
            assert!(!frame_system::Account::<Runtime>::contains_key(
                unpaid_miner
            ));
            assert_eq!(Fees::<Runtime>::get(), 0);
        });
    }

    #[test]
    fn shared_deadline_admits_funded_jobs_and_cleanup_is_bounded() {
        use frame_support::{assert_ok, traits::fungible::InspectHold};
        let genesis = RuntimeGenesisConfig::default().build_storage().unwrap();
        sp_io::TestExternalities::new(genesis).execute_with(|| {
            System::set_block_number(1);
            let funder = H160::repeat_byte(1);
            let buyer: [u8; 33] =
                hex::decode("0279be667ef9dcbbac55a06295ce870b07029bfcdb2dce28d959f2815b16f81798")
                    .unwrap()
                    .try_into()
                    .unwrap();
            let count = vanity_bounties::CLEANUP_PER_BLOCK + 2;
            Balances::mint_into(&funder, (count as u64 + 1) * COIN).unwrap();
            for _ in 0..count {
                System::inc_account_nonce(funder);
                assert_ok!(Bounties::open(
                    RuntimeOrigin::signed(funder),
                    buyer,
                    1,
                    b"a".to_vec().try_into().unwrap(),
                    COIN,
                    6
                ));
            }
            assert_eq!(
                vanity_bounties::Deadlines::<Runtime>::iter_keys().count(),
                count
            );
            assert_eq!(
                Balances::total_balance_on_hold(&funder),
                count as u64 * COIN
            );
            System::set_block_number(7);
            Bounties::on_initialize(7);
            let remaining: Vec<_> = vanity_bounties::Bounties::<Runtime>::iter_keys().collect();
            assert_eq!(remaining.len(), 2);
            assert_ok!(Bounties::refund(
                RuntimeOrigin::signed(funder),
                remaining[0]
            ));
            Bounties::on_initialize(8);
            assert_eq!(Balances::total_balance_on_hold(&funder), 0);
            assert_eq!(vanity_bounties::Bounties::<Runtime>::iter_keys().count(), 0);
            assert_eq!(
                vanity_bounties::Deadlines::<Runtime>::iter_keys().count(),
                0
            );
        });
    }

    #[test]
    fn sdk_fee_and_nonce_apply_only_to_funded_signed_accounts() {
        use frame_support::dispatch::{DispatchClass, GetDispatchInfo};
        use sp_core::{ecdsa, Pair};
        use sp_runtime::traits::Get;
        use sp_runtime::{
            generic::{Era, SignedPayload},
            transaction_validity::TransactionSource,
        };
        let genesis = RuntimeGenesisConfig::default().build_storage().unwrap();
        sp_io::TestExternalities::new(genesis).execute_with(|| {
            let hash = H256::repeat_byte(7);
            let header = <Header as sp_runtime::traits::Header>::new(
                1,
                H256::zero(),
                H256::zero(),
                hash,
                Default::default(),
            );
            Executive::initialize_block(&header);
            let key = ecdsa::Pair::from_seed(&[7; 32]);
            let sender = vanity_bounties::wire::address(
                &vanity_bounties::wire::point(&key.public().0).unwrap(),
            );
            let call = RuntimeCall::Bounties(vanity_bounties::Call::transfer {
                to: H160::repeat_byte(8),
                amount: COIN,
            });
            let extra: NativeExtensions = (
                frame_system::CheckNonZeroSender::new(),
                frame_system::CheckSpecVersion::new(),
                frame_system::CheckTxVersion::new(),
                frame_system::CheckGenesis::new(),
                frame_system::CheckEra::from(Era::Immortal),
                frame_system::CheckNonce::from(0),
                frame_system::CheckWeight::new(),
                pallet_transaction_payment::ChargeTransactionPayment::from(19),
                CheckBounty,
            );
            let payload = SignedPayload::new(call.clone(), extra.clone()).unwrap();
            let sig = payload.using_encoded(|b| AccountSignature(key.sign(b).0));
            let xt = UncheckedExtrinsic::new_signed(call, sender, sig, extra);
            assert!(
                Executive::validate_transaction(TransactionSource::External, xt.clone(), hash)
                    .is_err()
            );
            assert!(!frame_system::Account::<Runtime>::contains_key(sender));
            Balances::mint_into(&sender, 5 * COIN).unwrap();
            let fee = TransactionPayment::compute_fee(
                xt.encoded_size() as u32,
                &xt.get_dispatch_info(),
                19,
            );
            assert!(fee > 19);
            assert!(Executive::apply_extrinsic(xt.clone()).unwrap().is_ok());
            assert_eq!(System::account_nonce(sender), 1);
            assert_eq!(Balances::free_balance(sender), 4 * COIN - fee);
            assert!(Executive::apply_extrinsic(xt).is_err());
            let weights: frame_system::limits::BlockWeights =
                <Runtime as frame_system::Config>::BlockWeights::get();
            assert!(
                weights
                    .get(DispatchClass::Operational)
                    .reserved
                    .unwrap()
                    .ref_time()
                    > 80_000_000_000
            );
        });
    }
}
