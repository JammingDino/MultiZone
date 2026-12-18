-- Pictures beside the board (R30 option B): a live board's items now refer to their pictures as `blob:<sha256>` too, as
-- versions already did. A picture neither the board nor any version refers to is marked when that is first seen, and only
-- dropped a week later, so an undo in a tab still open can bring it back.
ALTER TABLE board_blobs ADD COLUMN gone_at INTEGER;
