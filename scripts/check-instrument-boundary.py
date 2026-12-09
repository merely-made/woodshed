#!/usr/bin/env python3
"""Report the selected normal/build dependency closure; reject private adapters.

This is an artifact-composition check, not a license or hardware verdict.
Cargo.lock and metadata's full workspace package list also contain unselected
optional dependencies, so neither is a valid substitute for walking the graph.

With --suite, check every default graph named below on Linux, macOS and
Windows, run the negative controls, which must select a private crate, and
check that the radio-free builds leave out the BLE-MIDI peripheral crate.
`cargo metadata` needs every workspace member's packages on disk; where it
cannot run offline the walk falls back to `cargo tree` over the same selected
normal/build edges, and the report names the method used.
"""

import argparse
import json
import os
from pathlib import Path
import subprocess
import sys

PRIVATE = {"ringdown", "ringdown-client", "ringdown-ble", "ringdown-app-link", "btleplug"}
ROOT = Path(__file__).resolve().parent.parent
TARGETS = ["x86_64-unknown-linux-gnu", "aarch64-apple-darwin", "x86_64-pc-windows-msvc"]
# Default graphs that must not select a private crate.
DEFAULT_GRAPHS = [
    (ROOT / "Cargo.toml", package)
    for package in [
        "ringdown-model", "midi-runtime", "ringdown-session", "ringdown-views",
        "woodshed-core", "woodshed-views", "woodshed-genet",
    ]
] + [
    (ROOT / "ports/ringdown/Cargo.toml", "ringdown-probe"),
    # The Ringdown desktop app (GUI plan R4).
    (ROOT / "ports/ringdown/Cargo.toml", "ringdown-desktop"),
]
# Research builds that must select one: the probe's RPC diagnostics and the
# app with its private app link (GUI plan R6).
NEGATIVE_CONTROLS = [
    (ROOT / "ports/ringdown/Cargo.toml", "ringdown-probe", True, "hyvibe-rpc"),
    (ROOT / "ports/ringdown/Cargo.toml", "ringdown-desktop", False, "hyvibe-rpc"),
]
# Builds with default features off must leave the BLE-MIDI peripheral out:
# the app's `ble-midi` feature is optional all the way down.
RADIO = {"ble-peripheral-rust"}
RADIO_FREE = [
    (ROOT / "ports/ringdown/Cargo.toml", "ringdown-desktop"),
]


def cargo():
    return os.environ.get("CARGO", "cargo")


def via_metadata(manifest, package, target, no_default, features):
    command = [
        cargo(), "metadata", "--locked", "--offline",
        "--format-version", "1", "--manifest-path", str(manifest.resolve()),
        "--filter-platform", target,
    ]
    if no_default:
        command.append("--no-default-features")
    if features:
        command.extend(["--features", features])
    result = subprocess.run(command, check=True, capture_output=True, text=True)
    metadata = json.loads(result.stdout)
    packages = {p["id"]: p for p in metadata["packages"]}
    nodes = {n["id"]: n for n in metadata["resolve"]["nodes"]}
    roots = [p["id"] for p in packages.values() if p["name"] == package]
    if len(roots) != 1:
        raise SystemExit(f"Expected one {package} package, found {len(roots)}")
    pending = roots[:]
    selected = set()
    while pending:
        package_id = pending.pop()
        if package_id in selected:
            continue
        selected.add(package_id)
        for dep in nodes[package_id]["deps"]:
            if any(kind["kind"] in (None, "build") for kind in dep["dep_kinds"]):
                pending.append(dep["pkg"])
    return [
        {"name": packages[p]["name"], "version": packages[p]["version"],
         "features": nodes[p]["features"], "source": packages[p]["source"]}
        for p in selected
    ]


def via_tree(manifest, package, target, no_default, features):
    command = [
        cargo(), "tree", "--locked", "--offline", "--manifest-path", str(manifest.resolve()),
        "-p", package, "--target", target, "-e", "normal,build", "--prefix", "none",
        "--format", "{p}|{f}",
    ]
    if no_default:
        command.append("--no-default-features")
    if features:
        command.extend(["--features", features])
    result = subprocess.run(command, check=True, capture_output=True, text=True)
    seen = {}
    for line in result.stdout.splitlines():
        line = line.replace(" (*)", "").strip()
        if not line or "|" not in line:
            continue
        spec, feats = line.rsplit("|", 1)
        parts = spec.split(" ", 2)
        name, version = parts[0], parts[1].lstrip("v")
        source = parts[2].strip("()") if len(parts) > 2 else None
        seen[(name, version, source)] = {
            "name": name, "version": version,
            "features": [f for f in feats.split(",") if f], "source": source,
        }
    return list(seen.values())


def check(manifest, package, target, no_default=False, features=None):
    try:
        selected, method = via_metadata(manifest, package, target, no_default, features), "cargo metadata"
    except subprocess.CalledProcessError as metadata_error:
        try:
            selected, method = via_tree(manifest, package, target, no_default, features), "cargo tree"
        except subprocess.CalledProcessError as tree_error:
            detail = (tree_error.stderr or metadata_error.stderr or "").strip().splitlines()
            return {"package": package, "target": target, "resolved": False,
                    "error": detail[-1] if detail else "cargo failed"}
    private = sorted({p["name"] for p in selected} & PRIVATE)
    return {
        "package": package,
        "target": target,
        "default_features": not no_default,
        "requested_features": features,
        "method": method,
        "resolved": True,
        "scope": "Selected normal/build dependencies, excluding dev dependencies",
        "packages": sorted(selected, key=lambda p: (p["name"], p["version"])),
        "private_dependencies": private,
        "passed": not private,
        "limits": "Dependency composition only; no license clearance, device or platform execution",
    }


def suite():
    failed = False
    for manifest, package in DEFAULT_GRAPHS:
        for target in TARGETS:
            report = check(manifest, package, target)
            if not report["resolved"]:
                failed = True
                print(f"FAIL  {package} {target}: not resolved ({report['error']})")
            elif report["private_dependencies"]:
                failed = True
                print(f"FAIL  {package} {target}: selects {', '.join(report['private_dependencies'])}")
            else:
                print(f"pass  {package} {target}: {len(report['packages'])} packages, "
                      f"no private crate ({report['method']})")
    for manifest, package, no_default, features in NEGATIVE_CONTROLS:
        for target in TARGETS:
            report = check(manifest, package, target, no_default, features)
            label = f"{package} --features {features} {target}"
            if not report["resolved"]:
                print(f"NOT RUN  negative control {label}: {report['error']}")
            elif report["private_dependencies"]:
                print(f"pass  negative control {label}: selects "
                      f"{', '.join(report['private_dependencies'])}")
            else:
                failed = True
                print(f"FAIL  negative control {label}: selects no private crate")
    for manifest, package in RADIO_FREE:
        for target in TARGETS:
            report = check(manifest, package, target, no_default=True)
            label = f"{package} --no-default-features {target}"
            radio = sorted({p["name"] for p in report.get("packages", [])} & RADIO)
            if not report["resolved"]:
                failed = True
                print(f"FAIL  radio-free {label}: not resolved ({report['error']})")
            elif radio or report["private_dependencies"]:
                failed = True
                print(f"FAIL  radio-free {label}: selects "
                      f"{', '.join(radio + report['private_dependencies'])}")
            else:
                print(f"pass  radio-free {label}: {len(report['packages'])} packages, "
                      f"no BLE peripheral ({report['method']})")
    if failed:
        raise SystemExit("Boundary suite failed")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--suite", action="store_true",
                        help="check the default graphs and negative controls listed in this script")
    parser.add_argument("--manifest-path", type=Path)
    parser.add_argument("--package")
    parser.add_argument("--target")
    parser.add_argument("--no-default-features", action="store_true")
    parser.add_argument("--features")
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    if args.suite:
        suite()
        return
    if not (args.manifest_path and args.package and args.target):
        parser.error("--manifest-path, --package and --target are required without --suite")
    report = check(args.manifest_path, args.package, args.target,
                   args.no_default_features, args.features)
    if not report["resolved"]:
        raise SystemExit(f"Could not resolve {args.package}: {report['error']}")
    encoded = json.dumps(report, indent=2) + "\n"
    if args.output:
        args.output.write_text(encoded)
    else:
        print(encoded, end="")
    if report["private_dependencies"]:
        raise SystemExit("Private dependencies selected: " + ", ".join(report["private_dependencies"]))


if __name__ == "__main__":
    sys.exit(main())
