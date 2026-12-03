#![cfg_attr(not(feature = "std"), no_std)]
extern crate alloc;

use alloc::vec::Vec;
use codec::{Decode, DecodeWithMemTracking, Encode};
use frame_support::{
    derive_impl, parameter_types,
    traits::{ConstU64, Contains},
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
// Native envelopes carry their own chain-bound signature. SCALE admits no alternate outer signature.
#[derive(Clone, Eq, PartialEq, Debug, Encode, Decode, DecodeWithMemTracking, TypeInfo)]
pub enum NativeEnvelopeSignature {}
pub struct NativeSigner(H160);
impl IdentifyAccount for NativeSigner {
    type AccountId = H160;
    fn into_account(self) -> H160 {
        self.0
    }
}
impl Verify for NativeEnvelopeSignature {
    type Signer = NativeSigner;
    fn verify<L: Lazy<[u8]>>(&self, _: L, _: &H160) -> bool {
        match *self {}
    }
}
pub type NativeExtensions = (
    frame_system::AuthorizeCall<Runtime>,
    frame_system::CheckWeight<Runtime>,
);
pub type UncheckedExtrinsic =
    generic::UncheckedExtrinsic<H160, RuntimeCall, NativeEnvelopeSignature, NativeExtensions>;
pub fn native_extrinsic(wire: vanity_bounties::Wire) -> UncheckedExtrinsic {
    let call = RuntimeCall::Bounties(vanity_bounties::Call::submit { wire });
    UncheckedExtrinsic::new_transaction(
        call,
        (
            frame_system::AuthorizeCall::new(),
            frame_system::CheckWeight::new(),
        ),
    )
}
pub type Executive = frame_executive::Executive<
    Runtime,
    Block,
    frame_system::ChainContext<Runtime>,
    Runtime,
    AllPalletsWithSystem,
>;

#[sp_version::runtime_version]
pub const VERSION: RuntimeVersion = RuntimeVersion {
    spec_name: alloc::borrow::Cow::Borrowed("vanitypow-sdk-dev"),
    impl_name: alloc::borrow::Cow::Borrowed("vanitypow-sdk-dev"),
    authoring_version: 1,
    spec_version: 2,
    impl_version: 1,
    apis: RUNTIME_API_VERSIONS,
    transaction_version: 1,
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
            fn bounty(id: H256) -> Option<vanity_bounties::Record>;
        }
        pub trait VanityIssuance {
            fn issuance(height: u64) -> Issuance;
        }
    }
}

pub const TESTNET_PRESET: &str = "vanitypow-bounty-testnet-v2";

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
            (Balances::balance(&who), Balances::total_balance_on_hold(&who), vanity_bounties::Nonces::<Runtime>::get(who))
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
}
