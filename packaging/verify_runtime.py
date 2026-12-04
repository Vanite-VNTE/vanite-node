"""Check a source-built runtime against the Wasm embedded in the local v3 genesis."""
import argparse
import hashlib
import json
from pathlib import Path


def genesis_code():
    network = Path(__file__).resolve().parents[1] / "network"
    manifest = json.loads((network / "local-v3-network.json").read_bytes())
    raw = (network / "local-v3.json").read_bytes()
    if hashlib.sha256(raw).hexdigest() != manifest["chain_sha256"]:
        raise ValueError("The local v3 chain specification checksum differs from the manifest")
    spec = json.loads(raw)
    code = bytes.fromhex(spec["genesis"]["raw"]["top"]["0x3a636f6465"].removeprefix("0x"))
    digest = hashlib.sha256(code).hexdigest()
    if digest != manifest["genesis_wasm_sha256"]:
        raise ValueError("The chain specification and genesis runtime checksum disagree")
    return code, digest


def verify(candidate):
    code, digest = genesis_code()
    if candidate.read_bytes() != code:
        raise ValueError("The supplied runtime differs from the local v3 genesis Wasm")
    return digest


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("wasm", type=Path)
    args = parser.parse_args()
    try:
        print(verify(args.wasm))
    except (OSError, ValueError) as error:
        parser.exit(1, f"{error}\n")
