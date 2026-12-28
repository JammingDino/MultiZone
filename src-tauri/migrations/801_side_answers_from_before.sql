-- Answers that became the main conversation's when their zone was deleted (before 800) go back beside it, where the log proves they were
-- beside it. Any other row stays: a main answer in a side column would be worse than a side answer in the main one.
-- When two deleted zones answered at once, the log says of nearly every row which one's it was (side_signs). Where it doesn't, the row was
-- still one of theirs, and goes to the likelier: beside the wrong deleted zone it does less harm than in what the model reads as its own.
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
CREATE TEMP TABLE side_turns (id INTEGER PRIMARY KEY, chat_id TEXT NOT NULL, zone_id TEXT NOT NULL, turn_id TEXT, began INTEGER NOT NULL, ended INTEGER);
INSERT INTO side_turns (chat_id, zone_id, turn_id, began, ended)
SELECT s.chat_id, s.zone_id, s.turn_id, s.created_at,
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

-- The deleted zone's turn that ended first after the answer: an answer is saved just before its turn ends.
CREATE TEMP TABLE side_rows (id TEXT PRIMARY KEY, chat_id TEXT NOT NULL, turn INTEGER NOT NULL);
INSERT INTO side_rows
SELECT m.id, m.chat_id, t.id
  FROM messages m
  JOIN side_turns t ON t.id = (SELECT id FROM side_turns WHERE chat_id = m.chat_id AND ended >= m.created_at AND began <= m.created_at ORDER BY ended LIMIT 1)
 WHERE m.chat_id IN (SELECT chat_id FROM side_turns)
   AND m.role = 'assistant' AND m.zone_id IS NULL AND m.active_zone_id IS NULL AND m.consult_id IS NULL
   AND m.rowid > (SELECT newest FROM side_questions WHERE chat_id = m.chat_id AND at <= t.began ORDER BY at DESC LIMIT 1)
   AND NOT EXISTS (SELECT 1 FROM sync_log WHERE tbl = 'messages' AND row_id = m.id AND origin IS NOT NULL);

-- Another deleted zone's turn in that time could be the one as well. One without an ending (a crash) lasts until its zone's next.
CREATE TEMP TABLE side_rivals (turn INTEGER NOT NULL, rival INTEGER NOT NULL);
INSERT INTO side_rivals
SELECT t.id, r.id
  FROM side_turns t JOIN side_turns r ON r.chat_id = t.chat_id AND r.zone_id != t.zone_id AND r.began <= t.ended
 WHERE COALESCE(r.ended, (SELECT MIN(n.began) FROM side_turns n WHERE n.chat_id = r.chat_id AND n.zone_id = r.zone_id AND n.began > r.began), t.ended) >= t.began;
INSERT INTO side_rivals SELECT DISTINCT turn, turn FROM side_rivals;
CREATE INDEX temp.side_rivals_turn ON side_rivals (turn);

-- What each of them logged says whose the answer is; the lowest sign wins. Every version logs a tool's run just before it saves the result: the
-- time between the two, for each call of the step. An answer without calls: when that turn next ended or was sent on, if it ran no tool before.
CREATE TEMP TABLE side_signs (id TEXT NOT NULL, turn INTEGER NOT NULL, step INTEGER NOT NULL, at INTEGER NOT NULL, sign INTEGER, n INTEGER NOT NULL);
INSERT INTO side_signs
WITH signs AS MATERIALIZED ( -- else each sign is worked out twice
        SELECT m.id, t.id AS turn, m.tool_calls IS NOT NULL AS step, m.created_at AS at, t.ended,
               CASE WHEN m.tool_calls IS NULL THEN
                 (SELECT CASE WHEN e.kind NOT IN ('tool_call', 'tool_error', 'denial') THEN e.created_at END FROM session_events e
                   WHERE e.chat_id = m.chat_id AND e.turn_id = t.turn_id AND e.zone_id = t.zone_id AND e.created_at >= m.created_at
                     AND e.kind IN ('tool_call', 'tool_error', 'denial', 'turn_end', 'turn_error', 'cancelled', 'spend_limit', 'answer_cut_off',
                                    'stream_error', 'nudge', 'runaway', 'checks_passed', 'checks_failed', 'checks_held', 'cut_off')
                   ORDER BY e.created_at, e.rowid LIMIT 1)
               ELSE
                 (SELECT SUM(COALESCE((SELECT MIN(a.created_at - e.created_at) FROM session_events e
                           WHERE e.chat_id = m.chat_id AND e.turn_id = t.turn_id AND e.zone_id = t.zone_id AND e.created_at BETWEEN m.created_at AND a.created_at
                             AND e.kind IN ('tool_call', 'tool_error', 'denial')
                             AND CASE WHEN json_valid(e.detail) THEN json_extract(e.detail, '$.tool') END = CASE WHEN c.type = 'object' THEN json_extract(c.value, '$.function.name') END), 1000000000))
                    FROM json_each(CASE WHEN json_valid(m.tool_calls) THEN m.tool_calls ELSE '[]' END) c
                    JOIN messages a ON a.chat_id = m.chat_id AND a.role = 'tool' AND a.created_at BETWEEN m.created_at AND COALESCE(t.ended, m.created_at + 86400000)
                     AND a.tool_call_id = CASE WHEN c.type = 'object' THEN json_extract(c.value, '$.id') END) -- CASE: on anything else json_extract is an error
               END AS sign
          FROM side_rows s JOIN side_rivals v ON v.turn = s.turn JOIN side_turns t ON t.id = v.rival JOIN messages m ON m.id = s.id
         WHERE t.began <= m.created_at AND COALESCE(t.ended, m.created_at) >= m.created_at
           AND m.rowid > (SELECT newest FROM side_questions WHERE chat_id = m.chat_id AND at <= t.began ORDER BY at DESC LIMIT 1)
)
SELECT id, turn, step, at, sign, ROW_NUMBER() OVER (PARTITION BY id ORDER BY sign IS NULL, sign, ended IS NULL, ended, turn) FROM signs;
CREATE INDEX temp.side_signs_id ON side_signs (id, n);
UPDATE side_rows SET turn = (SELECT turn FROM side_signs g WHERE g.id = side_rows.id AND n = 1) WHERE id IN (SELECT id FROM side_signs);

-- Two answers and one ending: the turns ended in the same second (Stop ends all of them), and each has one of the two.
UPDATE side_rows SET turn = o.turn
  FROM (SELECT id, sign, ROW_NUMBER() OVER (PARTITION BY turn, sign ORDER BY at) AS nth FROM side_signs WHERE n = 1 AND step = 0) f
  JOIN side_signs o ON o.id = f.id AND o.n = f.nth AND o.sign - f.sign < 1000
 WHERE side_rows.id = f.id AND f.nth > 1;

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
DROP TABLE side_signs;
DROP TABLE side_rivals;
DROP TABLE side_rows;
DROP TABLE side_questions;
DROP TABLE side_turns;
DROP TABLE side_asks;
