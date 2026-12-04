# Vanite Node for public testnet v3

The public v3 chain starts on December 4, 2026 at 16:00 UTC with zero issuance, an archive database and the existing seed at `seed.vanite.org:30333`. Its genesis is `0x0d07c2c24eba3c6adebcfa2145a63edcf60dc0a573f5483560eeedcfacfe49d1`. The initial mining target uses the v2 launch estimate of 500 million candidates per second and a 60-second block interval. [Public network settings](network/public-v3-network.json) · [Seed operator cutover](SEED-V3.md)

## Build and run

Use Rust 1.98, CMake, libclang, pkg-config, a C/C++ toolchain, Perl and protoc. The workspace and lockfile pin Polkadot SDK commit `9448fe4f252936d241b8d2663506813b884f94f3`.

~~~sh
cargo build --locked --release -p vanite-node
target/release/vanite-node --chain public-v3 --base-path ./public-v3-data --no-mdns
~~~

The wallet uses the validating node at `http://127.0.0.1:9946`. Run the miner against this endpoint to earn test VNTE. The chain archives historical state for buyer recovery. For an isolated rehearsal use `--chain local-v3`, its own base path, and `VANITE_NETWORK=local-v3` in the clients. The rehearsal chain has an easy initial target and an empty bootnode list.

## Reproduce genesis

The reference build uses x86-64 Debian with the repository at `/src` and Cargo home at `/usr/local/cargo`. The Wasm target flags are in [.cargo/config.toml](.cargo/config.toml).

~~~sh
rustup target add wasm32v1-none
export CARGO_TARGET_DIR=/build
cargo build --locked --profile wasm --target wasm32v1-none -p vanitypow-runtime --no-default-features
cargo run --locked -p vanitypow-runtime --example local_genesis -- /build/wasm32v1-none/wasm/vanitypow_runtime.wasm /tmp/vanite-local-v3.json
cargo run --locked -p vanitypow-runtime --example local_genesis -- /build/wasm32v1-none/wasm/vanitypow_runtime.wasm /tmp/public-v3.json --public
python3 packaging/verify_runtime.py /build/wasm32v1-none/wasm/vanitypow_runtime.wasm
cargo test --locked --workspace
~~~

The generator prints the SDK genesis header hash. The verifier checks the committed specification checksums and compares the embedded runtime byte for byte with the build. The isolated rehearsal genesis is `0x0dbc02ba297bf231e33bb7bd4f37a89812d1f666536efa8f8efc90eff796e804`.

## Transactions and bounties

The runtime accepts signed SCALE extrinsics with secp256k1 H160 accounts. The SDK checks the signed chain and runtime versions, era, nonce, weight and fee. The PoW author receives the charged fees and scheduled subsidy. Funded openings hold at least one VNTE for 6–1,440 blocks. A finder submits one signed claim with its work transcript and offset. Valid claims have operational block capacity and a per-bounty pool conflict tag.

A buyer's funds become refundable at the signed deadline. The runtime clears at most 32 due records per block, oldest first, and any signed account can request settlement of a due record. Paid receipts remain available from archive state at the last eligible block. The tools wallet pins the canonical opening when looking up an archived receipt.
