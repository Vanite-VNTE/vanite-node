"""Stage, switch and verify the Ubuntu systemd seed at seed.vanite.org."""
import argparse
import json
import os
from pathlib import Path
import socket
import subprocess
import sys
import tempfile
import time
from urllib.error import URLError
from urllib.request import Request, urlopen

from verify_runtime import genesis_code

ROOT = Path(__file__).resolve().parents[1]
APP = Path("/opt/vanite-public-v3")
V2 = "vanitypow-bounty-v2.service"
V3 = "vanite-public-v3.service"
V2_GENESIS = "0x695032bed18c99235e1f373a0621dadaebf0bbbcfc51e863dfbb26c58f50c290"
CREDENTIAL = Path("/etc/vanite-public-v3/seed-key")


def rpc(port, method, *params):
    payload = json.dumps({"jsonrpc": "2.0", "id": 1, "method": method, "params": params}).encode()
    request = Request(f"http://127.0.0.1:{port}", payload, {"Content-Type": "application/json"})
    with urlopen(request, timeout=3) as response:
        result = json.load(response)
    if "error" in result:
        raise ValueError(f"{method} failed: {result['error']}")
    return result["result"]


def identity(port, genesis, peer):
    if rpc(port, "chain_getBlockHash", 0) != genesis or rpc(port, "system_localPeerId") != peer:
        raise ValueError(f"Unexpected chain or seed peer identity on port {port}.")


def wait_identity(port, genesis, peer, process=None):
    deadline = time.monotonic() + 60
    while time.monotonic() < deadline:
        if process is not None and process.poll() is not None:
            raise RuntimeError("The isolated v3 preflight node exited.")
        try:
            identity(port, genesis, peer)
            version = rpc(port, "state_getRuntimeVersion", genesis)
            if (version["specName"], version["specVersion"], version["transactionVersion"]) != ("vanite-testnet-v3", 3, 3):
                raise ValueError("Unexpected v3 runtime version.")
            return
        except (URLError, TimeoutError, ConnectionError):
            time.sleep(0.5)
    raise TimeoutError(f"The v3 node did not become ready on port {port}.")


def stage(spec, manifest, peer, key_path):
    identity(9944, V2_GENESIS, peer)
    if key_path is None:
        old = json.loads(Path("/opt/vanitypow-bounty-v2/seed-network/chain.json").read_bytes())
        if old["id"] != "vanitypow-bounty-testnet-v2":
            raise ValueError("Unexpected v2 data directory. Supply the active service's --node-key-file path.")
        key_path = Path("/var/lib/vanitypow-bounty-v2/chains") / old["id"] / "network/secret_ed25519"
    if not key_path.is_file():
        raise ValueError("Could not locate the existing peer key. Supply its path with --node-key-file.")
    # A copy of the public spec without discovery addresses can verify the existing peer key on loopback.
    with tempfile.TemporaryDirectory() as scratch:
        scratch = Path(scratch)
        isolated = scratch / "chain.json"
        isolated.write_text(json.dumps({**spec, "bootNodes": []}))
        with socket.socket() as sock:
            sock.bind(("127.0.0.1", 0))
            port = sock.getsockname()[1]
        args = [ROOT / "vanite-node", "--chain", isolated, "--base-path", scratch / "db",
                "--node-key-file", key_path, "--listen-addr", "/ip4/127.0.0.1/tcp/0",
                "--rpc-port", str(port), "--rpc-methods", "safe", "--reserved-only", "--no-mdns",
                "--no-telemetry", "--no-prometheus"]
        with subprocess.Popen(args, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL) as proc:
            try:
                wait_identity(port, manifest["genesis"], peer, proc)
            finally:
                proc.terminate()
                try:
                    proc.wait(timeout=20)
                except subprocess.TimeoutExpired:
                    proc.kill()
    CREDENTIAL.parent.mkdir(mode=0o700, exist_ok=True)
    if CREDENTIAL.exists() and CREDENTIAL.read_bytes() != key_path.read_bytes():
        raise ValueError("A different v3 peer key is already staged.")
    subprocess.run(["install", "-m", "0600", key_path, CREDENTIAL], check=True)
    unit = Path("/etc/systemd/system") / V3
    wanted = ROOT / "packaging" / V3
    if unit.exists() and unit.read_bytes() != wanted.read_bytes():
        raise ValueError(f"An existing {unit} has different settings.")
    subprocess.run(["install", "-m", "0644", wanted, unit], check=True)
    subprocess.run(["systemctl", "daemon-reload"], check=True)
    print(f"Staged {manifest['genesis']} with the existing peer ID {peer}.")


def active(unit):
    return subprocess.run(["systemctl", "is-active", "--quiet", unit]).returncode == 0


def switch(manifest, peer):
    if time.time() < manifest["genesis_time"]:
        raise ValueError("The cutover opens at 16:00 UTC on December 4, 2026. Run switch at or after that time.")
    if not CREDENTIAL.is_file() or not (Path("/etc/systemd/system") / V3).is_file():
        raise ValueError("Run stage on this seed before the cutover.")
    if active(V3):
        wait_identity(9946, manifest["genesis"], peer)
        subprocess.run(["systemctl", "enable", V3], check=True)
        subprocess.run(["systemctl", "disable", "--now", V2], check=True)
        return
    was_active = active(V2)
    if was_active:
        identity(9944, V2_GENESIS, peer)
        subprocess.run(["systemctl", "stop", V2], check=True)
    try:
        subprocess.run(["systemctl", "start", V3], check=True)
        wait_identity(9946, manifest["genesis"], peer)
        subprocess.run(["systemctl", "enable", V3], check=True)
    except BaseException:
        subprocess.run(["systemctl", "disable", "--now", V3], check=True)
        if was_active:
            subprocess.run(["systemctl", "start", V2], check=True)
        raise
    subprocess.run(["systemctl", "disable", V2], check=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=("stage", "switch", "verify"))
    parser.add_argument("--node-key-file", type=Path, help="existing v2 network identity file on this VPS")
    args = parser.parse_args()
    if ROOT != APP or (args.action != "verify" and os.geteuid() != 0):
        raise ValueError(f"Extract the verified node archive at {APP}. Use sudo for stage and switch.")
    genesis_code()
    spec = json.loads((ROOT / "network/public-v3.json").read_bytes())
    manifest = json.loads((ROOT / "network/public-v3-network.json").read_bytes())
    peer = spec["bootNodes"][0].rsplit("/p2p/", 1)[1]
    if args.action == "stage":
        stage(spec, manifest, peer, args.node_key_file)
        return
    if args.action == "switch":
        switch(manifest, peer)
    identity(9946, manifest["genesis"], peer)
    print(json.dumps({"peer_id": peer, "tip": rpc(9946, "vanity_tip"), "health": rpc(9946, "system_health")}, indent=2))


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, RuntimeError, subprocess.SubprocessError) as exc:
        sys.exit(str(exc))
