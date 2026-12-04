-- Compete mode (0.23.3): a candidate sub-chat works in its own copy of the
-- project; resolve_working_dir reads this before the project's directory.
ALTER TABLE chats ADD COLUMN work_dir TEXT;
