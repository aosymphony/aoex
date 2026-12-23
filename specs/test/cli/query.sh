#!/usr/bin/env bash
# --query: the family is asked for JSON (AO_OUTPUT=json) and the expression
# selects from it — paths, filters, projections, functions, JSON lines; a
# bad expression is 2 and nothing runs; a failed command's output and code
# pass unchanged; output that is no JSON is 1.
. "$(dirname "${BASH_SOURCE[0]}")/common.sh"
ran="$tmp/ran"
cat > "$AO_PLUGIN_DIR/aoex-demo" <<SH
#!/bin/sh
echo run >> "$ran"
case "\$1" in
  jobs) [ "\$AO_OUTPUT" = json ] || { echo "not json"; exit 0; }
        echo '{"jobs":[{"id":1,"state":"done"},{"id":2,"state":"running"},{"id":3,"state":"running"}]}' ;;
  lines) echo '{"n":"a"}'; echo '{"n":"b"}' ;;
  fail) echo '{"error":"x"}'; exit 4 ;;
  text) echo 'plain' ;;
esac
SH
chmod +x "$AO_PLUGIN_DIR/aoex-demo"

test "$(aoex --query "jobs[?state=='running'].id" demo jobs)" = "[2,3]"
test "$(aoex --query 'length(jobs)' demo jobs)" = "3"
test "$(aoex -e --query='jobs[0].{i: id, s: state}' demo jobs 2>/dev/null)" = '{"i":1,"s":"done"}'
test "$(aoex --query '[*].n' demo lines)" = '["a","b"]'
rc=0; out="$(aoex --query 'id' demo fail)" || rc=$?
test "$rc" = 4
test "$out" = '{"error":"x"}'
rc=0; aoex --query 'id' demo text 2> "$tmp/e.txt" || rc=$?
test "$rc" = 1
grep -q 'no JSON' "$tmp/e.txt"
: > "$ran"
rc=0; aoex --query 'jobs[' demo jobs 2> "$tmp/e2.txt" || rc=$?
test "$rc" = 2
test ! -s "$ran"                                    # nothing ran
