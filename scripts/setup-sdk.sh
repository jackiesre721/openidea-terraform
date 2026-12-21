#!/usr/bin/env bash
# Links the OpenIDEA plugin SDK into sdk/openidea-plugin (ignored by git).
# The SDK is not part of this repository: it is reused from a local openidea
# checkout when present, otherwise fetched sparsely into .cache/.
set -euo pipefail
cd "$(dirname "$0")/.."

if [ -n "${OPENIDEA_SDK:-}" ]; then
  sdk="$OPENIDEA_SDK"
else
  sdk=""
  for candidate in "../../sdk/rust/openidea-plugin" "$HOME/openidea/sdk/rust/openidea-plugin"; do
    if [ -f "$candidate/Cargo.toml" ]; then
      sdk="$candidate"
      break
    fi
  done
  if [ -z "$sdk" ]; then
    cache=".cache/openidea"
    if [ ! -f "$cache/sdk/rust/openidea-plugin/Cargo.toml" ]; then
      repo="${OPENIDEA_REPO:-https://github.com/l0ng-ai/openidea.git}"
      rev="${OPENIDEA_REV:-main}"
      rm -rf "$cache"
      mkdir -p "$cache"
      echo "fetching OpenIDEA plugin SDK from $repo ($rev) ..."
      git clone --depth 1 --filter=blob:none --sparse --branch "$rev" "$repo" "$cache"
      git -C "$cache" sparse-checkout set sdk/rust/openidea-plugin
    fi
    sdk="$cache/sdk/rust/openidea-plugin"
  fi
fi

if [ ! -f "$sdk/Cargo.toml" ]; then
  echo "OpenIDEA plugin SDK not found at $sdk" >&2
  exit 1
fi
mkdir -p sdk
ln -sfn "$(cd "$sdk" && pwd)" sdk/openidea-plugin
echo "SDK ready: sdk/openidea-plugin -> $(readlink sdk/openidea-plugin)"
