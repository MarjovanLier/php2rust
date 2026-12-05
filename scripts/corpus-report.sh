#!/usr/bin/env bash
# The stop report of ADR 0011 (P2R-621 to P2R-623): php2rust once per core file of a
# WordPress release and once per target, the fixtures of the differential harness under
# each PHP binary given as an argument, and the change against the previous report.
#
#   scripts/corpus-report.sh [php-binary ...]
#
# PHP2RUST_CORPUS names the corpus (default corpus/), PHP2RUST_WORDPRESS the release
# (default 7.1.5) and PHP2RUST_BIN the php2rust binary (default: a release build).
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
version=${PHP2RUST_WORDPRESS:-7.1.5}
corpus=${PHP2RUST_CORPUS:-$root/corpus}
if [ ! -d "$corpus/wordpress-$version" ]; then
    echo "no WordPress $version in $corpus; run scripts/corpus.sh first" >&2
    exit 1
fi
corpus=$(cd "$corpus" && pwd)
release=$corpus/wordpress-$version
manifest=$corpus/wordpress-$version.manifest
targets="8.4 8.5 8.6"

if [ -n "${PHP2RUST_BIN:-}" ]; then
    bin=$PHP2RUST_BIN
else
    cargo build --release --locked --quiet --manifest-path "$root/Cargo.toml"
    bin=${CARGO_TARGET_DIR:-$root/target}/release/php2rust
fi

# A checkout owned by another user, as in a container, needs safe.directory.
commit=$(git -c safe.directory='*' -C "$root" describe --always --dirty)
mkdir -p "$corpus/reports"
report=$corpus/reports/$(date -u +%F)-wordpress-$version-$commit
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# The newest earlier report of this release, read before this run can replace it (P2R-623).
previous=$(ls -t "$corpus/reports/"*"-wordpress-$version-"*.tsv 2>/dev/null | head -n 1 || true)
if [ -n "$previous" ]; then
    cp "$previous" "$work/previous.tsv"
fi

# wp-includes/, wp-admin/ and the root *.php files; never wp-content/ (P2R-621).
(
    cd "$release"
    find wp-includes wp-admin -type f -name '*.php'
    find . -maxdepth 1 -type f -name '*.php' | sed 's|^\./||'
) | LC_ALL=C sort >"$work/files"

jobs=$(getconf _NPROCESSORS_ONLN 2>/dev/null || echo 4)
for target in $targets; do
    mkdir -p "$work/$target"
    # From inside the release, so a stop names the file by its path in the release.
    (cd "$release" && tr '\n' '\0' <"$work/files" | xargs -0 -n 1 -P "$jobs" sh -c '
        key=$(printf %s "$5" | tr / %)
        "$1" --php "$2" --include "$3" "$5" >/dev/null 2>"$4/$key.err"
        echo $? >"$4/$key.rc"' sh "$bin" "$target" "$release" "$work/$target")
    : >"$work/$target.rc"
    : >"$work/$target.stops"
    while IFS= read -r file; do
        key=${file//\//%}
        read -r rc <"$work/$target/$key.rc"
        printf '%s\t%s\n' "$rc" "$file" >>"$work/$target.rc"
        if [ "$rc" = 1 ]; then
            cat "$work/$target/$key.err" >>"$work/$target.stops"
        fi
    done <"$work/files"

    awk -F '\t' -v t="$target" '
        { count[$1]++; files++ }
        END {
            printf "summary\t%s\tfiles\t%d\n", t, files
            printf "summary\t%s\tconvert\t%d\n", t, count[0]
            printf "summary\t%s\tstop\t%d\n", t, count[1]
            # An exit other than 0 and 1 is an error (2) or a crash; both fail.
            printf "summary\t%s\tfail\t%d\n", t, files - count[0] - count[1]
        }' "$work/$target.rc" >>"$work/summary.tsv"
    printf 'summary\t%s\tstop lines\t%d\n' "$target" "$(wc -l <"$work/$target.stops")" >>"$work/summary.tsv"

    # A stop line is path:line:column: message; the message ends with its requirement ID.
    awk -v t="$target" '
        {
            if (match($0, /^[^:]*:[0-9]+:[0-9]+: /)) {
                at = substr($0, 1, RLENGTH - 2); message = substr($0, RLENGTH + 1)
            } else if (match($0, /^[^:]*: /)) {
                at = substr($0, 1, RLENGTH - 2); message = substr($0, RLENGTH + 1)
            } else {
                at = ""; message = $0
            }
            file = at; sub(/:.*/, "", file)
            id = "none"
            if (match(message, /\(P2R-[0-9]+\)$/)) id = substr(message, RSTART + 1, RLENGTH - 2)
            idof[message] = id
            reasonlines[message]++
            if (!((message, file) in seenreason)) { seenreason[message, file] = 1; reasonfiles[message]++ }
            if (reasonlines[message] <= 3) examples[message] = examples[message] (reasonlines[message] > 1 ? "; " : "") at
            idlines[id]++
            if (!((id, file) in seenid)) { seenid[id, file] = 1; idfiles[id]++ }
        }
        END {
            for (id in idlines) printf "id\t%s\t%s\t%d\t%d\n", t, id, idfiles[id], idlines[id]
            for (m in reasonlines) printf "reason\t%s\t%s\t%d\t%d\t%s\t%s\n", t, idof[m], reasonfiles[m], reasonlines[m], m, examples[m]
        }' "$work/$target.stops" | LC_ALL=C sort -t "$(printf '\t')" -k1,1 -k4,4nr -k5,5nr -k3,3 -k6,6 >>"$work/rows.tsv"
done
cat "$work/summary.tsv" "$work/rows.tsv" >"$report.tsv"

# P2R-622: each fixture of each tier under each PHP binary given.
fixtures() {
    if [ $# -eq 0 ]; then
        echo "No PHP binary was given, so no fixture ran."
        return
    fi
    for php in "$@"; do
        local v
        v=$("$php" -n -r 'echo PHP_MAJOR_VERSION, ".", PHP_MINOR_VERSION;')
        echo "### PHP $v ($php)"
        echo
        for tier in unit feature golden e2e; do
            local log=$work/fixtures-$v-$tier.log
            PHP2RUST_PHP=$php cargo test --locked --manifest-path "$root/Cargo.toml" \
                --features apps --test differential "$tier" >"$log" 2>&1 || true
            for fixture in "$root/tests/differential/$tier/"*.json; do
                local name state
                name=$(basename "$fixture")
                if grep -q "skipped [0-9]* Laravel fixture(s) of $tier:" "$log" \
                    && grep -q '"laravel": *true' "$fixture"; then
                    state=skipped
                elif grep -q '^test result: ok' "$log"; then
                    state=pass
                elif grep -qF "$tier/$name:" "$log"; then
                    state=fail
                # A failed tier names its failed fixtures, so the others passed; a log with
                # neither line is a run that never reached the fixtures.
                elif grep -q 'fixture(s) failed' "$log"; then
                    state=pass
                else
                    state=fail
                fi
                echo "- $tier/$name: $state"
            done
        done
        echo
    done
}

# P2R-623: the counts and requirement IDs that changed, per target.
change() {
    if [ ! -f "$work/previous.tsv" ]; then
        echo "no earlier report"
        return
    fi
    echo "Against \`$(basename "$previous")\`:"
    echo
    awk -F '\t' '
        FNR == 1 { file++ }
        $1 == "summary" { key = $2 "\t" $3; if (file == 1) old[key] = $4; else { now[key] = $4; order[++n] = key } }
        $1 == "id" { key = $2 "\t" $3; if (file == 1) oldid[key] = $4; else nowid[key] = $4 }
        END {
            for (i = 1; i <= n; i++) {
                split(order[i], part, "\t")
                if (old[order[i]] != now[order[i]]) { printf "- PHP %s: %s %d -> %d\n", part[1], part[2], old[order[i]], now[order[i]]; changed++ }
            }
            for (key in nowid) if (oldid[key] != nowid[key]) { split(key, part, "\t"); ids[key] = sprintf("- PHP %s: %s %d -> %d", part[1], part[2], oldid[key], nowid[key]) }
            for (key in oldid) if (!(key in nowid)) { split(key, part, "\t"); ids[key] = sprintf("- PHP %s: %s %d -> 0", part[1], part[2], oldid[key]) }
            for (key in ids) { print ids[key] | "LC_ALL=C sort"; changed++ }
            close("LC_ALL=C sort")
            if (!changed) print "no change"
        }' "$work/previous.tsv" "$report.tsv"
}

{
    echo "# Stop report: WordPress $version"
    echo
    echo "- php2rust: $commit"
    echo "- report: $(date -u +%F)"
    if [ -f "$manifest" ]; then
        sed 's/^/- /' "$manifest"
    fi
    for target in $targets; do
        echo
        echo "## PHP $target"
        echo
        awk -F '\t' -v t="$target" '$1 == "summary" && $2 == t { printf "- %s: %d\n", $3, $4 }' "$report.tsv"
        echo
        echo "| Requirement | Files | Lines |"
        echo "|---|---|---|"
        awk -F '\t' -v t="$target" '$1 == "id" && $2 == t { printf "| %s | %d | %d |\n", $3, $4, $5 }' "$report.tsv"
        echo
        echo "| Requirement | Message | Files | Lines | Examples |"
        echo "|---|---|---|---|---|"
        awk -F '\t' -v t="$target" '$1 == "reason" && $2 == t && ++n <= 40 {
            m = $6; gsub(/\|/, "\\|", m)
            printf "| %s | %s | %d | %d | %s |\n", $3, m, $4, $5, $7
        } END { if (n > 40) printf "\n%d more rows in the .tsv.\n", n - 40 }' "$report.tsv"
    done
    echo
    echo "## Fixtures"
    echo
    fixtures "$@"
    echo
    echo "## Change against the previous report"
    echo
    change
} >"$report.md"
echo "$report.md"
