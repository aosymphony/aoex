#!/usr/bin/env bash
# THE CATALOGUE SEARCH: `aoex families search <word>…` lists the installable
# families of the registry holding every word, installed or not, as text or
# JSON; retired and embedded families never show; the other `families`
# words still reach the install module.
. "$(dirname "${BASH_SOURCE[0]}")/common.sh"
estate_plane
cat >> "$AO_HOME/ao/REPOS.toml" <<'TOML'
[repo.moni]
offering = "product"
edition = "enterprise"
suite = "mobs"
what = "Monitoring of hosts and backup jobs"
TOML
sed -i 's/^\[repo.ao-prot\]/[repo.ao-prot]\nwhat = "Protect — backup and restore"/' "$AO_HOME/ao/REPOS.toml"
plugin moni

aoex families search backup > "$tmp/s.txt"
test "$(cut -f1 "$tmp/s.txt" | tr '\n' ' ')" = "moni prot "
grep -q "^moni	product	enterprise	mobs	installed	" "$tmp/s.txt"
grep -q "^prot	product	.*	-	Protect" "$tmp/s.txt"
test "$(aoex families search backup hosts | cut -f1)" = moni
out=$(aoex families search backup --output json); grep -q '"family":"moni"' <<<"$out"
out=$(aoex families search gone base) || true; ! grep -q . <<<"$out" || exit 1
test -z "$(aoex families search backup --class suite)"
printf '#!/bin/sh\necho "sdlc $*"\n' > "$AO_PLUGIN_DIR/aoex-sdlc"; chmod +x "$AO_PLUGIN_DIR/aoex-sdlc"
test "$(aoex families available)" = "sdlc families available"
