"""Check a source-built runtime against both distributed v3 genesis specifications."""
import argparse
import hashlib
import json
from pathlib import Path


def genesis_code(profile="public-v3"):
    if profile not in ("public-v3", "local-v3"):
        raise ValueError("Unknown v3 network profile")
    network = Path(__file__).resolve().parents[1] / "network"
    manifest = json.loads((network / f"{profile}-network.json").read_bytes())
    raw = (network / f"{profile}.json").read_bytes()
    if hashlib.sha256(raw).hexdigest() != manifest["chain_sha256"]:
        raise ValueError(f"The {profile} chain specification checksum differs from the manifest")
    spec = json.loads(raw)
    schedule = bytes.fromhex(spec["genesis"]["raw"]["top"]["0x" + b":vanitypow:asert:v1".hex()][2:])
    if int.from_bytes(schedule[:8], "big") != manifest["genesis_time"] or len(schedule) != 28:
        raise ValueError(f"The {profile} ASERT schedule differs from its manifest")
    if profile == "public-v3":
        target = (1 << 160) // (manifest["launch_candidates_per_second"] * manifest["block_seconds"]) - 1
        if (spec["chainType"] != "Live" or not spec["bootNodes"] or spec["protocolId"] != manifest["protocol_id"]
                or schedule[8:] != target.to_bytes(20, "big") or schedule[8:].hex() != manifest["initial_target"]):
            raise ValueError("Inconsistent public v3 network settings")
    code = bytes.fromhex(spec["genesis"]["raw"]["top"]["0x3a636f6465"].removeprefix("0x"))
    digest = hashlib.sha256(code).hexdigest()
    if digest != manifest["genesis_wasm_sha256"]:
        raise ValueError("The chain specification and genesis runtime checksum disagree")
    return code, digest


def verify(candidate):
    code, digest = genesis_code()
    if candidate.read_bytes() != code or genesis_code("local-v3")[0] != code:
        raise ValueError("The supplied runtime differs from a distributed v3 genesis Wasm")
    return digest


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("wasm", type=Path)
    args = parser.parse_args()
    try:
        print(verify(args.wasm))
    except (OSError, ValueError) as error:
        parser.exit(1, f"{error}\n")
