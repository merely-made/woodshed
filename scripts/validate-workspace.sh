#!/usr/bin/env bash
set -euo pipefail

if [[ $# -ne 2 ]]; then
  echo "usage: $0 <lockfile|test> <woodshed|hocket|redshank|ringdown>" >&2
  exit 2
fi

mode="$1"
workspace="$2"
root="$(cd "$(dirname "$0")/.." && pwd)"
case "$workspace" in
  woodshed)
    workspace_dir="$root"
    packages=(-p woodshedding -p audio-primitives -p timed-text
      -p woodshed-audio -p woodshed-playback -p woodshed-core -p woodshed-graph
      -p woodshed-views -p woodshed-instrument -p woodshed-genet)
    ;;
  hocket)
    workspace_dir="$root/ports/hocket"
    packages=(-p hocket-genet -p hocket-headless)
    ;;
  redshank)
    workspace_dir="$root/ports/redshank"
    packages=(-p redshank-model -p redshank-storage -p redshank-cache
      -p redshank-feed -p redshank-playback -p redshank-surfaces
      -p redshank-desktop)
    ;;
  ringdown)
    workspace_dir="$root/ports/ringdown"
    packages=(--workspace)
    ;;
  *)
    echo "unknown workspace: $workspace" >&2
    exit 2
    ;;
esac

case "$mode" in
  lockfile|test) ;;
  *) echo "unknown validation mode: $mode" >&2; exit 2 ;;
esac

toolchain_file="$workspace_dir/rust-toolchain.toml"
if [[ ! -f "$toolchain_file" ]]; then
  toolchain_file="$root/rust-toolchain.toml"
fi
toolchain="$(sed -n 's/^channel = "\([^"]*\)".*/\1/p' "$toolchain_file")"
if [[ -z "$toolchain" ]]; then
  echo "missing toolchain channel in $toolchain_file" >&2
  exit 2
fi

validation_dir="$(mktemp -d "${TMPDIR:-/tmp}/woodshed-validation.XXXXXX")"
trap 'rm -rf "$validation_dir"' EXIT
cd "$validation_dir"
echo "$workspace: $mode (Rust $toolchain; outside repository Cargo config)"

validate_manifest() {
  local manifest="$1"
  shift
  if [[ "$mode" == lockfile ]]; then
    cargo "+$toolchain" metadata --manifest-path "$manifest" \
      --locked --format-version 1 > /dev/null
  else
    cargo "+$toolchain" test --manifest-path "$manifest" --locked "$@"
  fi
}

if [[ "$workspace" == hocket ]]; then
  # Check the portable app by itself. The desktop port supplies these services.
  cargo "+$toolchain" tree --locked --manifest-path "$root/Cargo.toml" -p hocket-app \
    --target all --edges normal,build,dev --prefix none > "$validation_dir/hocket-app.tree"
  if grep -E '^(hocket-host|hocket-engine|audio-runtime|cpal|firewheel([-_][^ ]+)?|rfd|genet-clipboard|cambium-desktop|tabard-workshop) ' "$validation_dir/hocket-app.tree" >&2; then
    echo "hocket-app depends on a desktop or audio host library" >&2
    exit 1
  fi
  cargo "+$toolchain" tree --locked --manifest-path "$root/Cargo.toml" -p woodshed-views \
    --edges normal --prefix none > "$validation_dir/woodshed-views.tree"
  if grep -E '^(hocket-host|hocket-engine|cpal|firewheel([-_][^ ]+)?) ' "$validation_dir/woodshed-views.tree" >&2; then
    echo "woodshed-views depends on the native recorder host or audio driver" >&2
    exit 1
  fi
  # Cargo needs each package's own workspace to run its tests with dev-dependencies.
  validate_manifest "$root/Cargo.toml" -p hocket-model -p hocket-project \
    -p hocket-recorder -p hocket-views -p hocket-engine -p hocket-app -p hocket-host
fi
validate_manifest "$workspace_dir/Cargo.toml" "${packages[@]}"
