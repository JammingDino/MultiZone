-- Answers that became the main conversation's when their zone was deleted (before 800) go back beside it, where the log proves they were.
-- Any other row stays: a main answer in a side column would be worse than a side answer in the main one.
-- What it works with is in TEMP tables, which leave no empty pages in the library.

-- 1. An answer to ask_zone: no other message has a consult_id, and its lane in the log is '<zone>~<consult_id>'.
CREATE TEMP TABLE side_asks (consult TEXT PRIMARY KEY, zone TEXT NOT NULL);
INSERT OR IGNORE INTO side_asks
SELECT substr(zone_id, instr(zone_id, '~') + 1), substr(zone_id, 1, instr(zone_id, '~') - 1)
  FROM session_events WHERE kind = 'turn_start' AND instr(zone_id, '~') > 1;
UPDATE messages SET zone_id = (SELECT zone FROM side_asks WHERE consult = consult_id)
 WHERE EXISTS (SELECT 1 FROM side_asks) AND zone_id IS NULL AND consult_id IN (SELECT consult FROM side_asks);

-- 2. An answer beside the main one: a live main answer always has its active_zone_id (012). What else has none was imported (its chat is
-- left out), came from another device (its origin in sync_log), or was there before the turn's question (its rowid, whatever the clock said).
CREATE TEMP TABLE side_turns (id INTEGER PRIMARY KEY, chat_id TEXT NOT NULL, zone_id TEXT NOT NULL, began INTEGER NOT NULL, ended INTEGER);
INSERT INTO side_turns (chat_id, zone_id, began, ended)
SELECT s.chat_id, s.zone_id, s.created_at,
       (SELECT MIN(e.created_at) FROM session_events e
         WHERE e.chat_id = s.chat_id AND e.turn_id = s.turn_id AND e.zone_id = s.zone_id AND e.created_at >= s.created_at
           AND e.kind IN ('turn_end', 'turn_error', 'cancelled', 'spend_limit', 'answer_cut_off'))
  FROM session_events s
 WHERE s.kind = 'turn_start' AND instr(s.zone_id, '~') = 0
   AND s.zone_id NOT IN (SELECT id FROM zones) AND s.chat_id NOT IN (SELECT chat_id FROM imported_chats);
CREATE INDEX temp.side_turns_ended ON side_turns (chat_id, ended, began);

-- The newest row of the questions up to each one.
CREATE TEMP TABLE side_questions (chat_id TEXT NOT NULL, at INTEGER NOT NULL, newest INTEGER NOT NULL);
INSERT INTO side_questions
SELECT chat_id, created_at, MAX(rowid) OVER (PARTITION BY chat_id ORDER BY created_at)
  FROM messages WHERE role = 'user' AND chat_id IN (SELECT chat_id FROM side_turns);
CREATE INDEX temp.side_questions_at ON side_questions (chat_id, at);

-- Of two deleted zones answering at once, the turn that ended first after the answer: an answer is saved just before its turn ends.
CREATE TEMP TABLE side_rows (id TEXT PRIMARY KEY, chat_id TEXT NOT NULL, turn INTEGER NOT NULL);
INSERT INTO side_rows
SELECT m.id, m.chat_id, t.id
  FROM messages m
  JOIN side_turns t ON t.id = (SELECT id FROM side_turns WHERE chat_id = m.chat_id AND ended >= m.created_at AND began <= m.created_at ORDER BY ended LIMIT 1)
 WHERE m.chat_id IN (SELECT chat_id FROM side_turns)
   AND m.role = 'assistant' AND m.zone_id IS NULL AND m.active_zone_id IS NULL AND m.consult_id IS NULL
   AND m.rowid > (SELECT newest FROM side_questions WHERE chat_id = m.chat_id AND at <= t.began ORDER BY at DESC LIMIT 1)
   AND NOT EXISTS (SELECT 1 FROM sync_log WHERE tbl = 'messages' AND row_id = m.id AND origin IS NOT NULL);

-- Its tool results follow by the call's id. A turn is left alone if another answer in the chat used that id too, or if its calls can't be
-- read (a locked chat): a call and its result stay together.
CREATE TEMP TABLE side_calls (chat_id TEXT NOT NULL, call TEXT, id TEXT NOT NULL);
INSERT INTO side_calls
SELECT m.chat_id, CASE WHEN c.type = 'object' THEN json_extract(c.value, '$.id') END, m.id
  FROM messages m, json_each(CASE WHEN json_valid(m.tool_calls) THEN m.tool_calls ELSE '[null]' END) c
 WHERE m.chat_id IN (SELECT chat_id FROM side_rows) AND m.role = 'assistant' AND m.tool_calls IS NOT NULL;
CREATE INDEX temp.side_calls_call ON side_calls (chat_id, call);
DELETE FROM side_rows WHERE turn IN (
  SELECT r.turn FROM side_rows r JOIN side_calls c ON c.id = r.id
   WHERE c.call IS NULL OR EXISTS (SELECT 1 FROM side_calls o WHERE o.chat_id = c.chat_id AND o.call = c.call AND o.id != c.id));
DELETE FROM side_calls WHERE id NOT IN (SELECT id FROM side_rows);

UPDATE messages SET zone_id = (SELECT t.zone_id FROM side_rows r JOIN side_turns t ON t.id = r.turn WHERE r.id = messages.id)
 WHERE id IN (SELECT id FROM side_rows);
UPDATE messages SET zone_id = (SELECT m.zone_id FROM side_calls c JOIN messages m ON m.id = c.id WHERE c.chat_id = messages.chat_id AND c.call = messages.tool_call_id)
 WHERE chat_id IN (SELECT chat_id FROM side_calls) AND role = 'tool' AND zone_id IS NULL AND consult_id IS NULL
   AND EXISTS (SELECT 1 FROM side_calls c WHERE c.chat_id = messages.chat_id AND c.call = messages.tool_call_id);

DROP TABLE side_calls;
DROP TABLE side_rows;
DROP TABLE side_questions;
DROP TABLE side_turns;
DROP TABLE side_asks;
