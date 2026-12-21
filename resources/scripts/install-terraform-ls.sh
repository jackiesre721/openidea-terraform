#!/usr/bin/env bash
# Installs terraform-ls into OpenIDEA's managed tools directory (when present)
# and ~/.local/bin, so completion/diagnostics/formatting can start.
# Usage: resources/scripts/install-terraform-ls.sh [version]
set -euo pipefail
version="${1:-0.39.1}"
case "$(uname -s)" in
  Darwin) os=darwin ;;
  Linux) os=linux ;;
  *) echo "unsupported OS: $(uname -s)" >&2; exit 1 ;;
esac
case "$(uname -m)" in
  arm64 | aarch64) arch=arm64 ;;
  x86_64 | amd64) arch=amd64 ;;
  *) echo "unsupported arch: $(uname -m)" >&2; exit 1 ;;
esac
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
cd "$tmp"
name="terraform-ls_${version}_${os}_${arch}.zip"
base="https://releases.hashicorp.com/terraform-ls/${version}"
echo "downloading $name ..."
curl -fsSL -o "$name" "$base/$name"
curl -fsSL -o SHA256SUMS "$base/terraform-ls_${version}_SHA256SUMS"
grep " $name\$" SHA256SUMS | sha256sum -c - 2>/dev/null || {
  expected="$(grep " $name\$" SHA256SUMS | awk '{print $1}')"
  actual="$(shasum -a 256 "$name" | awk '{print $1}')"
  [ "$expected" = "$actual" ] || { echo "checksum mismatch" >&2; exit 1; }
}
unzip -oq "$name" terraform-ls
chmod +x terraform-ls
./terraform-ls version
install -d "$HOME/.local/bin"
cp terraform-ls "$HOME/.local/bin/terraform-ls"
if [ "$(uname -s)" = Darwin ] && [ -d "$HOME/Library/Application Support/ai.l0ng.openidea/tools" ]; then
  tools="$HOME/Library/Application Support/ai.l0ng.openidea/tools/terraform-ls"
  install -d "$tools/bin"
  cp terraform-ls "$tools/bin/terraform-ls"
  printf '{\n  "version": "%s",\n  "source": "%s/%s"\n}\n' "$version" "$base" "$name" > "$tools/.openidea-tool.json"
elif [ -n "${OPENIDEA_TOOLS_DIR:-}" ]; then
  install -d "$OPENIDEA_TOOLS_DIR/terraform-ls/bin"
  cp terraform-ls "$OPENIDEA_TOOLS_DIR/terraform-ls/bin/terraform-ls"
fi
echo "installed terraform-ls $version. Restart/Reload OpenIDEA and the language server."
