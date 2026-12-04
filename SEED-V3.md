# Updating seed.vanite.org to public testnet v3

These commands are for the Ubuntu x86-64 seed at 51.222.245.30. The cutover is December 4, 2026 at 16:00 UTC. Public v3 starts from zero issuance. Its genesis is `0x0d07c2c24eba3c6adebcfa2145a63edcf60dc0a573f5483560eeedcfacfe49d1`. The seed keeps its existing peer ID and TCP port 30333. The v3 service uses a fresh database under `/var/lib/vanite-public-v3` and loopback RPC port 9946.

## Stage while v2 is running

Run these commands on the VPS as the Ubuntu operator. Use a new installation directory for this first staging.

```sh
set -e
work=$(mktemp -d)
cd "$work"
release=https://github.com/Vanite-VNTE/vanite-node/releases/download/v0.3.0
curl -fL --retry 3 -O "$release/vanite-node-0.3.0-linux-x86_64.tar.gz"
curl -fL --retry 3 -O "$release/SHA256SUMS"
sha256sum --check --ignore-missing SHA256SUMS
sudo mkdir -m 0755 /opt/vanite-public-v3
sudo tar --no-same-owner -xzf vanite-node-0.3.0-linux-x86_64.tar.gz -C /opt/vanite-public-v3
sudo python3 -B /opt/vanite-public-v3/packaging/seed.py stage
```

The staging command checks the running v2 genesis and peer ID, starts a temporary v3 node on loopback to verify the same identity and the public v3 genesis, then installs the systemd unit. It prints the expected peer ID `12D3KooWFQSqsLVb4e3aajUjKth2633dQF2MTUqCXBMAJurpP7MD`. If v2 uses a custom identity-file location, repeat the stage command with `--node-key-file /absolute/path/to/the/existing/key`. Keep that file on the VPS. If the archive is already extracted, rerun just the stage command.

## Switch at or after 16:00 UTC

```sh
sudo python3 -B /opt/vanite-public-v3/packaging/seed.py switch
systemctl status vanite-public-v3.service --no-pager
python3 -B /opt/vanite-public-v3/packaging/seed.py verify
```

The switch stops `vanitypow-bounty-v2.service`, starts v3, verifies its genesis and peer ID, and enables v3 at boot. A failed v3 startup restarts the previously running v2 service. Successful cutover leaves v2 stopped and disabled. A height of zero is expected until a miner produces the first block. The first joining peer should report the same genesis and advance to the same block hash.

For startup diagnostics use `sudo journalctl -u vanite-public-v3.service -n 80 --no-pager`. To restore v2 service manually, run `sudo systemctl disable --now vanite-public-v3.service` followed by `sudo systemctl enable --now vanitypow-bounty-v2.service`. Each service has its own data directory.
