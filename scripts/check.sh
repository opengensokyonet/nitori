#!/usr/bin/env bash
# Runs every check of this repository. Keep going after a failure and exit 1 at the end.
#
# Items:
#   git sources     cargo fetch --locked; every git dependency declared in Cargo.toml is locked
#                   at exactly its declared rev (scripts/check_git_sources.py)
#   fmt             cargo fmt --all --check
#   clippy          workspace, all targets, default features and --all-features, -D warnings
#   doc             workspace --no-deps, default features and --all-features, -D warnings
#   no_std          for each package whose src/lib.rs declares no_std (scripts/no_std_packages.py):
#                   clippy on x86_64-unknown-none --no-default-features; plus nitori_call with
#                   --features bytes, nitori with --features core and a full no_std build of nitori_tlv
#   test            workspace --all-targets and --doc, default and --all-features;
#                   nitori_io with --features tokio and with --features futures
#   boundaries      examples/data-frame-codec/scripts/check_boundaries.py
#   examples        macro_demo, expansion_demo, call_composition, limited_read, expand_example.py
#
# Environment (read by cargo, not set here): CARGO_NET_OFFLINE, CARGO_BUILD_JOBS,
# RUST_TEST_THREADS, CARGO_TARGET_DIR, RUSTFLAGS.
set -u
cd "$(dirname "${BASH_SOURCE[0]}")/.."

failed=()
run() {
  local name=$1
  shift
  echo "== $name"
  "$@"
  local status=$?
  if [ "$status" -eq 0 ]; then
    echo "ok"
  else
    echo "FAILED (exit $status)"
    failed+=("$name")
  fi
}

git_sources() {
  local metadata
  metadata=$(mktemp) || return 1
  cargo fetch --locked &&
    cargo metadata --locked --format-version 1 >"$metadata" &&
    python3 scripts/check_git_sources.py "$metadata"
  local status=$?
  rm -f "$metadata"
  return $status
}

no_std_packages=$(python3 scripts/no_std_packages.py) || {
  echo "cannot derive the no_std package list"
  exit 1
}
[ -n "$no_std_packages" ] || { echo "no_std package list is empty"; exit 1; }

run "git sources" git_sources
run "fmt" cargo fmt --all --check
run "clippy" cargo clippy --locked --workspace --all-targets -- -D warnings
run "clippy --all-features" cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
run "doc" env RUSTDOCFLAGS="-D warnings" cargo doc --locked --workspace --no-deps
run "doc --all-features" env RUSTDOCFLAGS="-D warnings" cargo doc --locked --workspace --no-deps --all-features
run "no_std build: nitori_tlv" cargo build --locked -p nitori_tlv --target x86_64-unknown-none --no-default-features
for package in $no_std_packages; do
  run "no_std: $package" cargo clippy --locked -p "$package" --target x86_64-unknown-none --no-default-features -- -D warnings
done
run "no_std: nitori --features core" cargo clippy --locked -p nitori --target x86_64-unknown-none --no-default-features --features core -- -D warnings
run "no_std: nitori_call --features bytes" cargo clippy --locked -p nitori_call --target x86_64-unknown-none --no-default-features --features bytes -- -D warnings
run "test" cargo test --locked --workspace --all-targets
run "test --all-features" cargo test --locked --workspace --all-targets --all-features
run "doctest" cargo test --locked --workspace --doc
run "doctest --all-features" cargo test --locked --workspace --doc --all-features
run "test nitori_io tokio" cargo test --locked -p nitori_io --features tokio
run "test nitori_io futures" cargo test --locked -p nitori_io --features futures
run "boundaries" python3 examples/data-frame-codec/scripts/check_boundaries.py
run "example macro_demo" cargo run --locked --example macro_demo
run "example expansion_demo" cargo run --locked --example expansion_demo
run "example call_composition" cargo run --locked -p nitori_call --example call_composition
run "example limited_read" cargo run --locked -p nitori_io --example limited_read
run "expand_example" python3 examples/data-frame-codec/scripts/expand_example.py

echo
if [ "${#failed[@]}" -ne 0 ]; then
  echo "FAILED items:"
  printf '  %s\n' "${failed[@]}"
  exit 1
fi
echo "all checks ok"
