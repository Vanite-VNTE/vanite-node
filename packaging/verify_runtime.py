"""Check a source-built runtime against the Wasm deployed at testnet genesis."""
import argparse
import hashlib
import json
from pathlib import Path


def genesis_code():
    network = Path(__file__).resolve().parents[1] / "network"
    manifest = json.loads((network / "network.json").read_bytes())
    spec = json.loads((network / "testnet.json").read_bytes())
    code = bytes.fromhex(spec["genesis"]["raw"]["top"]["0x3a636f6465"].removeprefix("0x"))
    digest = hashlib.sha256(code).hexdigest()
    if digest != manifest["genesis_wasm_sha256"]:
        raise ValueError("The chain specification and genesis runtime checksum disagree")
    return code, digest


def verify(candidate):
    code, digest = genesis_code()
    if candidate.read_bytes() != code:
        raise ValueError("The supplied runtime differs from the deployed genesis Wasm")
    return digest


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("wasm", type=Path)
    args = parser.parse_args()
    try:
        print(verify(args.wasm))
    except (OSError, ValueError) as error:
        parser.exit(1, f"{error}\n")
