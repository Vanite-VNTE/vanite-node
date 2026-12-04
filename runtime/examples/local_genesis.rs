//! Build the isolated, empty local v3 chain specification and print its genesis hash.
use sp_core::H256;
use sp_runtime::{
    traits::{BlakeTwo256, Hash, Header as _},
    BuildStorage, StateVersion,
};
use std::{collections::BTreeMap, env, fs, path::PathBuf};
use vanitypow_runtime::{Header, RuntimeGenesisConfig, TESTNET_PRESET};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = env::args_os().skip(1).map(PathBuf::from);
    let wasm = fs::read(args.next().ok_or("expected runtime Wasm")?)?;
    let output = args.next().ok_or("expected output specification path")?;
    let mut state = RuntimeGenesisConfig::default().build_storage()?.top;
    state.insert(b":code".to_vec(), wasm);
    // Local rehearsal target permits CPU mining on an isolated chain.
    let mut schedule = 1_796_342_400u64.to_be_bytes().to_vec();
    schedule.extend_from_slice(&[255u8; 20]);
    state.insert(b":vanitypow:asert:v1".to_vec(), schedule);
    let root = BlakeTwo256::trie_root(state.clone().into_iter().collect(), StateVersion::V1);
    let empty = BlakeTwo256::ordered_trie_root(Vec::new(), StateVersion::V1);
    let genesis = Header::new(0, empty, root, H256::zero(), Default::default()).hash();
    let top: BTreeMap<_, _> = state
        .into_iter()
        .map(|(k, v)| {
            (
                format!("0x{}", hex::encode(k)),
                format!("0x{}", hex::encode(v)),
            )
        })
        .collect();
    let spec = serde_json::json!({"name":"Vanite local testnet v3","id":TESTNET_PRESET,
        "chainType":"Local","bootNodes":[],"protocolId":"vanite-local-v3","properties":{"tokenDecimals":8,"tokenSymbol":"VNTE"},
        "genesis":{"raw":{"top":top,"childrenDefault":{}}}});
    fs::write(output, serde_json::to_string_pretty(&spec)? + "\n")?;
    println!("{genesis:#x}");
    Ok(())
}
