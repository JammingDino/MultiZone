-- The step limit became a 200-step backstop (0.23.3). Older builds saved every setting, so most installs store
-- maxToolSteps = 30, the old default, and would keep the old cap. Drop exactly that value; any other was chosen.
UPDATE settings
SET value = json_remove(value, '$.maxToolSteps')
WHERE key = 'app_settings' AND json_extract(value, '$.maxToolSteps') = 30;
