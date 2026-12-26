-- A usage-limit wait of a turn an agent asked for (a sub-agent's work for its lead): Stop of the lead ends it.
ALTER TABLE limit_resumes ADD COLUMN for_lead INTEGER NOT NULL DEFAULT 0;
