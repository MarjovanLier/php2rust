#!/usr/bin/env bash
# Runs the demo site on PHP, as the PHP side of a site's http case would: assembles a site
# from the corpus release, the SQLite plugin and the files of this directory in a new
# temporary directory, installs it into a new SQLite database, serves it with php -S and
# saves the status line, headers and body of each request, then the server's and
# WordPress's logs and the database. Nothing of WordPress is copied into the repository (ADR 0011).
#
#   tests/differential/apps/wordpress/run.sh <php-binary> <output-directory>
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../../.." && pwd)
php=$1
out=$2
version=${PHP2RUST_WORDPRESS:-7.1.5}
corpus=${PHP2RUST_CORPUS:-$root/corpus}
sqlite=$corpus/sqlite-database-integration-${PHP2RUST_SQLITE:-3.1.3}
# WordPress writes its home URL into every page, so the server listens where that URL points.
export PHP2RUST_WP_HOME=${PHP2RUST_WP_HOME:-http://127.0.0.1:8737}
listen=${PHP2RUST_WP_HOME#http://}
listen=${listen%%/*}
for dir in "$corpus/wordpress-$version" "$sqlite"; do
    if [ ! -d "$dir" ]; then
        echo "no $dir; run scripts/corpus.sh first" >&2
        exit 1
    fi
done
if [ -e "$out" ] && [ -n "$(ls -A "$out")" ]; then
    echo "$out is not empty; give a new or empty directory" >&2
    exit 1
fi

site=$(mktemp -d)
server=
trap 'kill "$server" 2>/dev/null || true; rm -rf "$site"' EXIT
cp -R "$corpus/wordpress-$version/." "$site"
cp -R "$sqlite" "$site/wp-content/plugins/sqlite-database-integration"
cp "$here/wp-config.php" "$here/setup.php" "$site"
cp -R "$here/wp-content/themes/php2rust-demo" "$site/wp-content/themes/"
cp -R "$here/wp-content/plugins/php2rust-demo" "$site/wp-content/plugins/"
mkdir -p "$site/wp-content/database" "$out"

flags=(-d error_reporting=-1 -d display_errors=stderr -d log_errors=0 -d memory_limit=512M)
"$php" "${flags[@]}" "$site/setup.php" >"$out/setup.txt" 2>"$out/setup-errors.txt"
id() { awk -v want="$1" '$0 ~ want { print $2; exit }' "$out/setup.txt"; }

(cd "$site" && exec "$php" "${flags[@]}" -S "$listen" -t "$site") 2>"$out/server.log" &
server=$!
for _ in $(seq 1 50); do
    if curl -s -o /dev/null "http://$listen/wp-includes/version.php"; then break; fi
    sleep 0.1
done

n=0
for path in "/" "/?p=$(id 'First notes')" "/?p=$(id 'Second notes')" \
    "/?page_id=$(id 'About')" "/?post_type=demo_book&p=$(id 'Zen of Rust')" "/?p=9999"; do
    n=$((n + 1))
    echo "$n $path" >>"$out/requests.txt"
    curl -s -D "$out/$n.headers" -o "$out/$n.body" "http://$listen$path"
done

kill "$server"
wait "$server" 2>/dev/null || true
server=
cp "$site/wp-content/debug.log" "$out/debug.log" 2>/dev/null || : >"$out/debug.log"
cp "$site/wp-content/database/demo.sqlite" "$out/demo.sqlite"
