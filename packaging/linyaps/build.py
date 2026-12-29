"""Run python3 packaging/linyaps/build.py to export a UAB beside the release binary.

Requires Python 3.11+, the native Rust build dependencies and ll-builder.
Pass --offline to reuse cached Cargo crates and Linyaps layers.
"""

import argparse
import json
import os
import shutil
import subprocess
import tempfile
import tomllib
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]


def build_native(flags):
    env = os.environ.copy()
    # Rust panic locations can otherwise include the packager's home directory.
    remap = f"--remap-path-prefix={Path.home()}=/build"
    if "CARGO_ENCODED_RUSTFLAGS" in env:
        env["CARGO_ENCODED_RUSTFLAGS"] += "\x1f" + remap
    else:
        env["RUSTFLAGS"] = f"{env.get('RUSTFLAGS', '')} {remap}"
    result = subprocess.run(
        ["cargo", "build", "--release", "--locked", "--message-format=json-render-diagnostics", *flags],
        cwd=ROOT, env=env, check=True, stdout=subprocess.PIPE,
    )
    crates = set()
    binary = None
    for event in map(json.loads, result.stdout.splitlines()):
        if event["reason"] != "compiler-artifact":
            continue
        crate = Path(event["manifest_path"]).parent
        if crate != ROOT:
            crates.add(crate)
        elif event["executable"] and event["target"]["name"] == "raccoon-island":
            binary = Path(event["executable"])
    if binary is None:
        raise RuntimeError("Cargo did not produce raccoon-island")
    return binary, crates


def write_notices(path, crates):
    with path.open("wb") as out:
        out.write((ROOT / "THIRD-PARTY-NOTICES").read_bytes())
        for crate in sorted(crates):
            licenses = [p for p in crate.iterdir() if p.name.upper().startswith(
                ("COPYING", "LICENSE", "LICENCE", "NOTICE")
            )]
            licenses.extend(crate.glob("fonts/*.txt"))
            for license_file in sorted(licenses):
                if license_file.is_file():
                    out.write(f"\n\n--- {crate.name}/{license_file.relative_to(crate)} ---\n".encode())
                    out.write(license_file.read_bytes())


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--offline", action="store_true")
    flags = ["--offline"] if parser.parse_args().offline else []
    binary, crates = build_native(flags)
    with tempfile.TemporaryDirectory(dir=binary.parent, prefix="linyaps-") as temp:
        stage = Path(temp)
        for file in (binary, HERE / "linglong.yaml", ROOT / "raccoon-island.desktop", ROOT / "assets/icon.png"):
            shutil.copy2(file, stage)
        write_notices(stage / "THIRD-PARTY-NOTICES", crates)
        subprocess.run(
            ["ll-builder", "build", "--isolate-network", "--skip-strip-symbols", *flags],
            cwd=stage, check=True,
        )
        info = json.loads((stage / "linglong/output/binary/info.json").read_bytes())
        version = tomllib.loads((ROOT / "Cargo.toml").read_text())["package"]["version"]
        if info["version"].rsplit(".", 1)[0] != version:
            raise RuntimeError("Update the package version in linglong.yaml to match Cargo.toml")
        name = f"{info['id']}_{info['version']}_{info['arch'][0]}.uab"
        subprocess.run(["ll-builder", "export", "-o", name], cwd=stage, check=True)
        (stage / name).replace(binary.parent / name)
        print(binary.parent / name)


if __name__ == "__main__":
    main()
