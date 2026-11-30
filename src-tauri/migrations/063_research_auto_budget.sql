-- Deep research where the agent sets its own budget (30 Nov): the run starts at
-- a ceiling and the model's first research_note says what the question needs.
ALTER TABLE research_runs ADD COLUMN auto_budget INTEGER NOT NULL DEFAULT 0;
