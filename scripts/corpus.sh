#!/usr/bin/env bash
# Fetches the WordPress corpus of ADR 0011 (P2R-620): the release from wordpress.org,
# checked against the SHA-1 that wordpress.org publishes, and wordpress-develop at the
# same tag, with a manifest; then the SQLite Database Integration plugin that the demo
# site runs on, each file checked against the SHA-256 that wordpress.org publishes, with
# its own manifest. Nothing it fetches is committed (P2R-624).
#
# PHP2RUST_CORPUS names the corpus (default corpus/), PHP2RUST_WORDPRESS the release
# (default 7.1.5) and PHP2RUST_SQLITE the plugin's version (default 3.1.3). It reads the
# plugin's checksum list with PHP.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
version=${PHP2RUST_WORDPRESS:-7.1.5}
sqlite_version=${PHP2RUST_SQLITE:-3.1.3}
corpus=${PHP2RUST_CORPUS:-$root/corpus}

sha1() {
    if command -v sha1sum >/dev/null; then sha1sum; else shasum -a 1; fi | cut -d ' ' -f 1
}
sha256() {
    if command -v sha256sum >/dev/null; then sha256sum; else shasum -a 256; fi | cut -d ' ' -f 1
}

# Each part is fetched outside the corpus first, so a failed check leaves nothing in it, and
# its manifest is written last, so a part without one is the rest of a run that stopped.
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
fresh() {
    local manifest=$1
    shift
    if [ -f "$manifest" ]; then
        return 1
    fi
    for dir in "$@"; do
        if [ -e "$dir" ]; then
            echo "$dir exists without $manifest; remove it and run again" >&2
            exit 1
        fi
    done
}

release=$corpus/wordpress-$version
develop=$corpus/wordpress-develop-$version
manifest=$corpus/wordpress-$version.manifest
if fresh "$manifest" "$release" "$develop"; then
    release_url=https://wordpress.org/wordpress-$version.tar.gz
    develop_url=https://github.com/WordPress/wordpress-develop
    curl -fsSL -o "$work/release.tar.gz" "$release_url"
    want=$(curl -fsSL "$release_url.sha1" | tr -d '[:space:]')
    got=$(sha1 <"$work/release.tar.gz")
    if [ "$got" != "$want" ]; then
        echo "$release_url has SHA-1 $got, but wordpress.org publishes $want" >&2
        exit 1
    fi
    tar -xzf "$work/release.tar.gz" -C "$work"
    git -c advice.detachedHead=false clone --quiet --depth 1 --branch "$version" \
        "$develop_url" "$work/develop"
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
else
    echo "WordPress $version is already in $corpus"
fi

slug=sqlite-database-integration
plugin=$corpus/$slug-$sqlite_version
manifest=$corpus/$slug-$sqlite_version.manifest
if fresh "$manifest" "$plugin"; then
    zip_url=https://downloads.wordpress.org/plugin/$slug.$sqlite_version.zip
    sums_url=https://downloads.wordpress.org/plugin-checksums/$slug/$sqlite_version.json
    curl -fsSL -o "$work/plugin.zip" "$zip_url"
    curl -fsSL -o "$work/sums.json" "$sums_url"
    unzip -q "$work/plugin.zip" -d "$work/plugin"
    php -r '
        $sums = json_decode((string) file_get_contents($argv[1]), true);
        foreach ($sums["files"] ?? [] as $file => $hashes) {
            echo $hashes["sha256"], "  ", $file, "\n";
        }' "$work/sums.json" | LC_ALL=C sort -k 2 >"$work/want.txt"
    (
        cd "$work/plugin/$slug"
        find . -type f | sed 's|^\./||' | LC_ALL=C sort | while IFS= read -r file; do
            printf '%s  %s\n' "$(sha256 <"$file")" "$file"
        done
    ) >"$work/got.txt"
    if [ ! -s "$work/want.txt" ] || ! cmp -s "$work/want.txt" "$work/got.txt"; then
        echo "$zip_url does not match the SHA-256 list at $sums_url:" >&2
        diff "$work/want.txt" "$work/got.txt" >&2 || true
        exit 1
    fi
    mkdir -p "$corpus"
    mv "$work/plugin/$slug" "$plugin"
    cat >"$manifest" <<EOF
plugin: $slug
version: $sqlite_version
zip: $zip_url
zip-sha256: $(sha256 <"$work/plugin.zip")
checksums: $sums_url
files: $(wc -l <"$work/got.txt" | tr -d ' ')
fetched: $(date -u +%F)
EOF
    echo "$slug $sqlite_version is in $corpus"
else
    echo "$slug $sqlite_version is already in $corpus"
fi
