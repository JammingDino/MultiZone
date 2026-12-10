-- Boards, Workings phase 2: a typed item list (stroke, shape, text, note, image)
-- in place of strokes alone, plus paper, the pen's pressure feel and the one-finger mode per board.
-- The old `strokes` column stays as it was (a downgrade still finds them).
ALTER TABLE boards ADD COLUMN items TEXT NOT NULL DEFAULT '[]';
ALTER TABLE boards ADD COLUMN paper TEXT NOT NULL DEFAULT 'plain';
ALTER TABLE boards ADD COLUMN paper_color TEXT NOT NULL DEFAULT '';
ALTER TABLE boards ADD COLUMN touch TEXT NOT NULL DEFAULT 'draw';
ALTER TABLE boards ADD COLUMN pressure TEXT NOT NULL DEFAULT 'normal';
UPDATE boards SET items = (
  SELECT COALESCE(json_group_array(json_insert(value, '$.t', 'stroke')), '[]') FROM json_each(boards.strokes)
) WHERE json_valid(strokes) AND json_type(strokes) = 'array';
