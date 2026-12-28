-- The file a path was, through the links on the way, when the turn left it: undo is of that file.
-- NULL: not known (taken before this), and undone as before.
ALTER TABLE checkpoint_files ADD COLUMN led_to TEXT;
