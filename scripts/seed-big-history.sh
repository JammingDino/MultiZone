#!/bin/sh
# Seeds a STOPPED test-profile db with 10,000 chats (3 messages each) and one chat of 5,000 messages.
# Usage: scripts/seed-big-history.sh <path/to/multizone.db>   (never run on the user's own profile)
set -e
sqlite3 "$1" <<'SQL'
PRAGMA trusted_schema=ON;
WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<10000)
INSERT INTO chats(id,title,created_at,updated_at)
SELECT 'big-'||i,'Seeded chat '||i||' '||CASE i%7 WHEN 0 THEN 'refactor' WHEN 1 THEN 'invoice' WHEN 2 THEN 'banana' ELSE 'notes' END,
       1700000000000+i*60000, 1700000000000+i*60000 FROM n;
WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<30000)
INSERT INTO messages(id,chat_id,role,content,created_at)
SELECT 'bm-'||i,'big-'||((i-1)/3+1),CASE i%3 WHEN 1 THEN 'user' ELSE 'assistant' END,
       json_array(json_object('type','text','text','Message '||i||' about '||CASE i%5 WHEN 0 THEN 'zebra' ELSE 'topic' END)),
       1700000000000+i FROM n;
INSERT INTO chats(id,title,created_at,updated_at) VALUES('huge','Huge chat',1800000000000,1800000000000);
WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<5000)
INSERT INTO messages(id,chat_id,role,content,created_at)
SELECT 'hm-'||i,'huge',CASE i%2 WHEN 1 THEN 'user' ELSE 'assistant' END,
       json_array(json_object('type','text','text','Huge message '||i||char(10)||'Some longer body text to render. '||replace(hex(zeroblob(200)),'00','lorem '))),
       1800000000000+i FROM n;
SQL
