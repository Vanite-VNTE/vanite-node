# Vanite Node

Vanite Node validates and serves the Vanite (VNTE) proof-of-work testnet. Its embedded chain specification connects to the running v2 chain and retains its balances and bounty state. [Protocol and whitepaper](https://github.com/Vanite-VNTE/vanite-docs) · [Miner, wallet and explorer](https://github.com/Vanite-VNTE/vanite-tools)

## Run a release

Download the x86-64 archive for Windows or Linux and verify it against `SHA256SUMS`. Extract it and run the executable from the extracted directory. The Linux package is built on Debian 12. [Release downloads](https://github.com/Vanite-VNTE/vanite-node/releases)

~~~sh
./vanite-node --chain testnet --database paritydb --sync full
~~~

~~~powershell
.\vanite-node.exe --chain testnet --database paritydb --sync full
~~~

The first run initializes archive storage and fetches blocks from peers. Allow TCP 30333 inbound if other nodes should be able to reach yours. The default RPC endpoint for local applications is `http://127.0.0.1:9944`. Supply `--base-path PATH` to select the data directory. Existing operators can reuse their v2 data directory after stopping the old process. Keep the chain ID in the supplied spec so the SDK locates that database.

The specification lists one public bootnode. Peers discover each other after connecting. A new node with an empty peer store needs a reachable first peer. During a bootnode outage, supply another reachable operator's multiaddress with `--bootnodes /dns4/HOST/tcp/30333/p2p/PEER_ID`.

| Network identity | Value |
|---|---|
| Genesis hash | `0x695032bed18c99235e1f373a0621dadaebf0bbbcfc51e863dfbb26c58f50c290` |
| Raw spec file SHA-256 | `10ff1e7c4d947301d09e56642f8a44f8bbeea84a55b64106de25a8f640b4bf40` |
| Genesis runtime Wasm SHA-256 | `26cfcf57df5b3059bca3f399b0c8ae7639e9c54280cb219363e0f9d8e8e9021b` |
| Peer protocol | `vanitypow-bounty-v2` |
| Token | VNTE, 8 decimals |

## Building from source

The workspace adopts the Polkadot SDK at commit `9448fe4f252936d241b8d2663506813b884f94f3`. Cargo.lock pins the dependency tree. Build the native client with Rust 1.98 or 1.99, a C/C++ toolchain, CMake, libclang, pkg-config and protoc. On Debian install `build-essential clang libclang-dev cmake pkg-config protobuf-compiler perl`. The node embeds the deployed raw spec. Building the native client does not regenerate genesis.

~~~sh
cargo build --locked --release -p vanite-node
~~~

For a native Windows build use Visual Studio 2022 x64 Build Tools, Rust MSVC, LLVM (libclang), CMake, native Windows Perl, Python and protoc. Open an x64 Developer Command Prompt. The pinned upstream Git tree includes a Windows-reserved path outside the node dependencies. Run `cargo vendor --locked --versioned-dirs vendor` on a Linux filesystem, then copy its `vendor` directory and the emitted source-replacement TOML to Windows. Put the TOML in `.cargo/config.toml` and set its directory to the copied vendor directory. Set `LIBCLANG_PATH` to LLVM's bin directory and put protoc, Perl and CMake on PATH. Then build with the following command.

~~~sh
cargo build --locked --offline --release --target x86_64-pc-windows-msvc -p vanite-node
~~~

### Reproduce the deployed runtime

Use Rust 1.98.0 on x86-64 Debian 12. The reference build uses the `rust:1.98.0-bookworm` container with the checkout at `/src`, Cargo home at `/usr/local/cargo`, the Linux build dependencies above, and Python 3. From the checkout, run the following commands. The runtime keeps its deployed Cargo package name because that name affects the Wasm bytes.

~~~sh
rustup target add wasm32v1-none
export CARGO_INCREMENTAL=0
export CARGO_TARGET_DIR=/build
export CARGO_TARGET_WASM32V1_NONE_RUSTFLAGS='--cfg substrate_runtime -C link-arg=--export-table -C link-arg=--export=__heap_base -C link-arg=--import-memory'
cargo build --locked --profile wasm --target wasm32v1-none -p vanitypow-runtime --no-default-features
python3 packaging/verify_runtime.py /build/wasm32v1-none/wasm/vanitypow_runtime.wasm
~~~

The verifier compares the candidate byte for byte with `:code` in the raw specification and checks the SHA-256 against `network/network.json`. A successful comparison prints the genesis runtime hash shown above.

## Source layout and licenses

`node/` contains the SDK service, block importer, work verifier and RPC interface. `runtime/` assembles the FRAME runtime, and `pallets/vanity-bounties/` implements VNTE issuance, transfers and bounty settlement. Project source carries its original MIT notice. Dependencies have their own licenses. The SDK license texts are in `LICENSES/`. Binary packages include a dependency inventory and notices.
