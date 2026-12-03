-- Short titles (3 Dec review): a fact may carry a 1-3 word `label`, given by
-- the model or the user. NULL means none was given; listings then derive one
-- from the content in Rust, so it never goes stale when the content changes.
-- (`title` stays the topic marker: a row with a title is a topic.)
ALTER TABLE memories ADD COLUMN label TEXT;
