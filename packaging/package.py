"""Package an x86-64 release node with its network files and dependency notices."""
import argparse
import hashlib
import io
from pathlib import Path
import tarfile
import tomllib
import zipfile
from verify_runtime import genesis_code


ROOT = Path(__file__).resolve().parents[1]


def notices(vendor):
    inventory = []
    texts = {}
    locked = tomllib.loads((ROOT / "Cargo.lock").read_text(encoding="utf-8"))
    for dep in locked["package"]:
        if not dep.get("source"):
            continue
        name = f"{dep['name']}-{dep['version']}"
        path = vendor / name
        meta = tomllib.loads((path / "Cargo.toml").read_text(encoding="utf-8"))["package"]
        label = meta.get("license", meta.get("license-file", "See upstream notices"))
        files = {f for f in path.iterdir() if f.is_file() and f.name.upper().startswith(("LICENSE","LICENCE","COPYING","NOTICE","UNLICENSE"))}
        if meta.get("license-file"):
            f = (path / meta["license-file"]).resolve()
            if f.is_relative_to(path.resolve()) and f.is_file():
                files.add(f)
        ids = []
        for f in sorted(files):
            content = f.read_text(encoding="utf-8", errors="replace").strip()
            ident = hashlib.sha256(content.encode()).hexdigest()[:16]
            texts[ident] = content
            ids.append(ident)
        inventory.append(f"{name} | {label} | {meta.get('repository', '')} | {', '.join(ids)}")
    return ("\n".join(inventory) + "\n\n" + "\n\n".join(f"[{key}]\n{value}" for key,value in sorted(texts.items())) + "\n").encode()


def package(binary, vendor, platform, destination):
    genesis_code()
    version = tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))["workspace"]["package"]["version"]
    windows = platform == "windows"
    contents = {f"vanite-node{'.exe' if windows else ''}": binary.read_bytes(),
                "THIRD-PARTY-NOTICES.txt": notices(vendor)}
    for name in ["README.md","LICENSE","network/public-v3.json","network/public-v3-network.json",
                 "network/local-v3.json","network/local-v3-network.json","packaging/verify_runtime.py",
                 "packaging/seed.py","packaging/vanite-public-v3.service","SEED-V3.md"]:
        contents[name] = (ROOT / name).read_bytes()
    for f in sorted((ROOT / "LICENSES").iterdir()):
        contents["LICENSES/" + f.name] = f.read_bytes()
    destination.mkdir(parents=True, exist_ok=True)
    archive = destination / (f"vanite-node-{version}-{platform}-x86_64" + (".zip" if windows else ".tar.gz"))
    if windows:
        with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as out:
            for name, data in contents.items():
                out.writestr(name, data)
    else:
        with tarfile.open(archive, "w:gz") as out:
            for name, data in contents.items():
                info = tarfile.TarInfo(name)
                info.mode = 0o755 if name == "vanite-node" else 0o644
                info.size = len(data)
                out.addfile(info, io.BytesIO(data))
    print(f"{hashlib.sha256(archive.read_bytes()).hexdigest()}  {archive.name}")


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--binary", type=Path, required=True)
    p.add_argument("--vendor", type=Path, required=True, help="cargo vendor --versioned-dirs output")
    p.add_argument("--platform", choices=("linux","windows"), required=True)
    p.add_argument("--out", type=Path, default=Path("dist"))
    args = p.parse_args()
    package(args.binary, args.vendor, args.platform, args.out)
