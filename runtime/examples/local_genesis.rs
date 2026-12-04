//! Reproduce the v3 genesis from the built runtime. Pass --public for the public launch.
use sp_core::{H256, U256};
use sp_runtime::{
    traits::{BlakeTwo256, Hash, Header as _},
    BuildStorage, StateVersion,
};
use std::{collections::BTreeMap, env, fs, path::PathBuf};
use vanitypow_runtime::{Header, RuntimeGenesisConfig, TESTNET_PRESET};

const PUBLIC_ANCHOR: u64 = 1_796_400_000;
const PUBLIC_RATE: u64 = 500_000_000;
const BLOCK_SECONDS: u64 = 60;
const SEED: &str =
    "/ip4/51.222.245.30/tcp/30333/p2p/12D3KooWFQSqsLVb4e3aajUjKth2633dQF2MTUqCXBMAJurpP7MD";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = env::args_os().skip(1).map(PathBuf::from);
    let wasm = fs::read(args.next().ok_or("expected runtime Wasm")?)?;
    let output = args.next().ok_or("expected output specification path")?;
    let public = match args.next() {
        None => false,
        Some(flag) if flag.as_os_str() == "--public" && args.next().is_none() => true,
        _ => return Err("expected only --public after the output path".into()),
    };
    let wasm_hash = hex::encode(sp_io::hashing::sha2_256(&wasm));
    let mut state = RuntimeGenesisConfig::default().build_storage()?.top;
    state.insert(b":code".to_vec(), wasm);
    let (stamp, initial) = if public {
        (
            PUBLIC_ANCHOR,
            (U256::one() << 160) / (U256::from(PUBLIC_RATE) * BLOCK_SECONDS) - 1,
        )
    } else {
        (1_796_342_400, (U256::one() << 160) - 1)
    };
    let mut schedule = stamp.to_be_bytes().to_vec();
    schedule.extend_from_slice(&initial.to_big_endian()[12..]);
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
    let (name, id, chain_type, protocol, bootnodes) = if public {
        (
            "Vanite public testnet v3",
            "vanite-public-v3",
            "Live",
            "vanite-public-v3",
            vec![SEED],
        )
    } else {
        (
            "Vanite local testnet v3",
            TESTNET_PRESET,
            "Local",
            "vanite-local-v3",
            vec![],
        )
    };
    let spec = serde_json::json!({"name":name,"id":id,
        "chainType":chain_type,"bootNodes":bootnodes,"protocolId":protocol,"properties":{"tokenDecimals":8,"tokenSymbol":"VNTE"},
        "genesis":{"raw":{"top":top,"childrenDefault":{}}}});
    let raw = serde_json::to_string_pretty(&spec)? + "\n";
    fs::write(&output, &raw)?;
    if public {
        let manifest = serde_json::json!({
            "genesis": format!("{genesis:#x}"), "genesis_time": stamp,
            "chain_sha256": hex::encode(sp_io::hashing::sha2_256(raw.as_bytes())),
            "genesis_wasm_sha256": wasm_hash, "protocol_id": protocol,
            "initial_target": hex::encode(&initial.to_big_endian()[12..]),
            "launch_candidates_per_second": PUBLIC_RATE, "block_seconds": BLOCK_SECONDS,
            "genesis_issuance_atoms": "0", "token_decimals": 8
        });
        fs::write(
            output.with_file_name("public-v3-network.json"),
            serde_json::to_string_pretty(&manifest)? + "\n",
        )?;
    }
    println!("{genesis:#x}");
    Ok(())
}
