#!/usr/bin/env bash
# Fetches the WordPress corpus of ADR 0011 (P2R-620): the release from wordpress.org,
# checked against the SHA-1 that wordpress.org publishes, and wordpress-develop at the
# same tag, with a manifest. Nothing it fetches is committed (P2R-624).
#
# PHP2RUST_CORPUS names the corpus (default corpus/), PHP2RUST_WORDPRESS the release
# (default 7.1.5).
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
version=${PHP2RUST_WORDPRESS:-7.1.5}
corpus=${PHP2RUST_CORPUS:-$root/corpus}
release_url=https://wordpress.org/wordpress-$version.tar.gz
develop_url=https://github.com/WordPress/wordpress-develop
release=$corpus/wordpress-$version
develop=$corpus/wordpress-develop-$version
manifest=$corpus/wordpress-$version.manifest

if [ -f "$manifest" ]; then
    echo "WordPress $version is already in $corpus"
    exit 0
fi
# The manifest is written last, so a release without one is the rest of a run that stopped.
for dir in "$release" "$develop"; do
    if [ -e "$dir" ]; then
        echo "$dir exists without $manifest; remove it and run again" >&2
        exit 1
    fi
done

sha1() {
    if command -v sha1sum >/dev/null; then sha1sum; else shasum -a 1; fi | cut -d ' ' -f 1
}

# Everything is fetched outside the corpus first, so a failed check leaves nothing in it.
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
curl -fsSL -o "$work/release.tar.gz" "$release_url"
want=$(curl -fsSL "$release_url.sha1" | tr -d '[:space:]')
got=$(sha1 <"$work/release.tar.gz")
if [ "$got" != "$want" ]; then
    echo "$release_url has SHA-1 $got, but wordpress.org publishes $want" >&2
    exit 1
fi
tar -xzf "$work/release.tar.gz" -C "$work"
git -c advice.detachedHead=false clone --quiet --depth 1 --branch "$version" "$develop_url" "$work/develop"
commit=$(git -C "$work/develop" rev-parse HEAD)

mkdir -p "$corpus"
mv "$work/wordpress" "$release"
mv "$work/develop" "$develop"
cat >"$manifest" <<EOF
version: $version
release: $release_url
sha1: $got
develop: $develop_url
tag: $version
commit: $commit
fetched: $(date -u +%F)
EOF
echo "WordPress $version is in $corpus"
