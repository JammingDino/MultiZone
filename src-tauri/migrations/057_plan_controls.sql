-- Plan controls (0.22.1).
--
-- `chats.plan_entry`: this chat's own answer to "may the model enter plan mode
-- by itself" ('auto' | 'ask' | 'manual'), or NULL to inherit the project's and
-- then the app's `planEntry`.
--
-- `plans.approved_via`: how the plan was approved. NULL for the button or the
-- API route; 'message' when the user's own reply ("looks good, go ahead") was
-- read as the approval, which the plan strip says out loud.
ALTER TABLE chats ADD COLUMN plan_entry TEXT;
ALTER TABLE plans ADD COLUMN approved_via TEXT;
