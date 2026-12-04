# Vanite Node for local testnet v3

This branch starts a fresh proof-of-work chain with zero issuance, an archive database, and an empty bootnode list. Its peer protocol is `vanite-local-v3`. The embedded specification and identity are in [local-v3.json](network/local-v3.json) and [local-v3-network.json](network/local-v3-network.json).

## Build and run

Use Rust 1.98, CMake, libclang, pkg-config, a C/C++ toolchain, Perl and protoc. The workspace and lockfile pin Polkadot SDK commit `9448fe4f252936d241b8d2663506813b884f94f3`.

~~~sh
cargo build --locked --release -p vanite-node
target/release/vanite-node --chain local-v3 --base-path ./local-v3-data --no-mdns --listen-addr /ip4/127.0.0.1/tcp/30336
~~~

The wallet uses the validating node at `http://127.0.0.1:9946`. Run the miner against this endpoint to earn the first local VNTE. The local genesis uses an easy initial target for CPU testing. The chain archives historical state for buyer recovery.

## Reproduce genesis

The reference build uses x86-64 Debian with the repository at `/src` and Cargo home at `/usr/local/cargo`. The Wasm target flags are in [.cargo/config.toml](.cargo/config.toml).

~~~sh
rustup target add wasm32v1-none
export CARGO_TARGET_DIR=/build
cargo build --locked --profile wasm --target wasm32v1-none -p vanitypow-runtime --no-default-features
cargo run --locked -p vanitypow-runtime --example local_genesis -- /build/wasm32v1-none/wasm/vanitypow_runtime.wasm /tmp/vanite-local-v3.json
python3 packaging/verify_runtime.py /build/wasm32v1-none/wasm/vanitypow_runtime.wasm
cargo test --locked --workspace
~~~

The generator prints the SDK genesis header hash. The verifier checks the committed spec checksum and compares its embedded runtime byte for byte with the build. For this branch the genesis hash is `0x0dbc02ba297bf231e33bb7bd4f37a89812d1f666536efa8f8efc90eff796e804`.

## Transactions and bounties

The runtime accepts signed SCALE extrinsics with secp256k1 H160 accounts. The SDK checks the signed chain and runtime versions, era, nonce, weight and fee. The PoW author receives the charged fees and scheduled subsidy. Funded openings hold at least one VNTE for 6–1,440 blocks. A finder submits one signed claim with its work transcript and offset. Valid claims have operational block capacity and a per-bounty pool conflict tag.

A buyer's funds become refundable at the signed deadline. The runtime clears at most 32 due records per block, oldest first, and any signed account can request settlement of a due record. Paid receipts remain available from archive state at the last eligible block. The tools wallet pins the canonical opening when looking up an archived receipt.
