#!/bin/bash
# Idle cost of a MultiZone build in a real window (macOS). Repeatable: see docs/PERFORMANCE_IDLE.md.
# Usage: scripts/perf-idle.sh <app-binary> <profile> [seed] [minutes...]     e.g. perf-idle.sh target/release/multizone pi1 seed 1 10
# - profile is a MULTIZONE_PROFILE name of your own (created if missing; NEVER the user's). "seed" adds 200 chats / 20 boards first.
# - Own API on 127.0.0.1:8795, mock provider not needed (no chat is sent). Work folder is a scratch dir.
# - Prints: API up / UI ready (ms), then per minute mark: footprint (MB) and RSS (MB) of the app and the WebKit processes
#   it started, CPU % and idle wakeups/s over a 30 s window (top), and the threads count.
set -euo pipefail
BIN=${1:?app binary}; PROF=${2:?profile name}; shift 2; SEED=no; [ "${1:-}" = seed ] && { SEED=yes; shift; }
MARKS=${*:-1 10}
DATA="$HOME/Library/Application Support/com.multizone.desktop/profiles/$PROF"; DB="$DATA/multizone.db"
W=${PERF_DIR:-${TMPDIR:-/tmp}/perf-idle-$PROF}; mkdir -p "$W/work"
PORT=8795; TOK=perfidle
printf '#!/bin/sh\nexit 0\n' > "$W/fake-tailscale"; chmod +x "$W/fake-tailscale"
env_() { exec env MULTIZONE_PROFILE=$PROF BROWSER=/usr/bin/true MULTIZONE_SECRETS=db MULTIZONE_TAILSCALE="$W/fake-tailscale" "$@"; }  # exec: $! is the app itself
ms() { perl -MTime::HiRes=time -e 'printf "%d\n", time * 1000'; }
webkit() { pgrep -f 'WebKit.framework/Versions/A/XPCServices' | sort; }
fp() { footprint -p "$1" 2>/dev/null | sed -nE 's/.*Footprint: ([0-9.]+) (KB|MB|GB).*/\1 \2/p' | awk '{ m=$1; if ($2=="KB") m/=1024; if ($2=="GB") m*=1024; printf "%.0f", m }'; }
cpu() { ps -o cputime= -p "$1" | tr -d " "; }   # CPU time used so far (the trend is the idle cost; top rounds to 0.0)
rss() { ps -o rss= -p "$1" | awk '{printf "%.0f", $1/1024}'; }
# top's second sample is the rate over -s seconds: "cpu% idlew/s"
rate() { awk -v p="$1" '$1==p {l=$0} END {print l}' "$W/top.txt" | awk '{printf "cpu %s%% wake %s/s thr %s", $2, $3, $4}'; }

if [ ! -f "$DB" ]; then   # first run: let the app make the database, then stop it
  ( env_ "$BIN" ) > "$W/first.log" 2>&1 & p=$!
  for _ in $(seq 200); do [ -f "$DB" ] && sqlite3 "$DB" "select 1 from settings limit 1" >/dev/null 2>&1 && break; sleep 0.3; done
  sleep 3; kill $p; wait $p 2>/dev/null || true
fi
sqlite3 "$DB" "INSERT OR IGNORE INTO settings(key,value) VALUES('app_settings','{}');
UPDATE settings SET value=json_set(value,'\$.openIn','window','\$.apiEnabled',json('true'),'\$.apiPort',$PORT,'\$.apiToken','$TOK','\$.defaultDirectory','$W/work') WHERE key='app_settings';"
if [ $SEED = yes ] && [ "$(sqlite3 "$DB" "select count(*) from chats where id like 'pi-%'")" = 0 ]; then
sqlite3 "$DB" <<'SQL'
PRAGMA trusted_schema=ON;
WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<200)
INSERT INTO chats(id,title,created_at,updated_at) SELECT 'pi-'||i,'Perf chat '||i||' about '||CASE i%5 WHEN 0 THEN 'invoices' ELSE 'notes' END,1700000000000+i*60000,1700000000000+i*60000 FROM n;
WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<4000)
INSERT INTO messages(id,chat_id,role,content,created_at) SELECT 'pim-'||i,'pi-'||((i-1)/20+1),CASE i%2 WHEN 1 THEN 'user' ELSE 'assistant' END,
  json_array(json_object('type','text','text','Message '||i||' '||replace(hex(zeroblob(300)),'00','lorem '))),1700000000000+i FROM n;
WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<20)
INSERT INTO boards(id,title,items,created_at,updated_at) SELECT 'pib-'||i,'Perf board '||i,
  (SELECT json_group_array(json_object('id','it'||k,'type','note','x',k*30,'y',k*20,'w',160,'h',80,'text','Note '||k)) FROM (WITH RECURSIVE m(k) AS (SELECT 1 UNION ALL SELECT k+1 FROM m WHERE k<30) SELECT k FROM m)),
  1700000000000+i,1700000000000+i FROM n;
SQL
fi

before=$(webkit); t0=$(ms)
( env_ "$BIN" ) > "$W/app.log" 2>&1 & pid=$!
trap 'kill $pid 2>/dev/null || true' EXIT
H="Authorization: Bearer $TOK"
for _ in $(seq 600); do curl -sf -o /dev/null -H "$H" http://127.0.0.1:$PORT/api/zones && break; sleep 0.1; done; t_api=$(( $(ms) - t0 ))
for _ in $(seq 600); do curl -sf -H "$H" http://127.0.0.1:$PORT/api/layout | grep -q '"layout":{' && break; sleep 0.1; done; t_ui=$(( $(ms) - t0 ))
new=$(comm -13 <(echo "$before") <(webkit))   # the WebKit processes that appeared with the window (run nothing else with a window meanwhile)
echo "[$PROF] $(basename "$BIN") seed=$SEED: API up ${t_api} ms, window ready ${t_ui} ms"
start=$(date +%s)
for m in $MARKS; do
  left=$(( start + m*60 - 32 - $(date +%s) )); [ $left -gt 0 ] && sleep $left   # the 30 s rate window ends at the mark
  top -l 2 -s 30 -stats pid,cpu,idlew,threads > "$W/top.txt" 2>/dev/null   # second sample = rate over 30 s
  echo "after ${m} min: app footprint $(fp $pid) MB, RSS $(rss $pid) MB; CPU time $(cpu $pid); $(rate $pid)"
  tf=$(fp $pid); tr=$(rss $pid)
  for p in $new; do
    k=$(ps -o comm= -p "$p" | sed -E 's/.*com\.apple\.WebKit\.([A-Za-z]+).*/\1/'); f=$(fp "$p"); r=$(rss "$p"); tf=$((tf+f)); tr=$((tr+r))
    echo "   $k pid $p footprint $f MB, RSS $r MB; CPU time $(cpu $p); $(rate $p)"
  done
  echo "   TOTAL footprint ${tf} MB, RSS ${tr} MB"
done
kill $pid; wait $pid 2>/dev/null || true; trap - EXIT
