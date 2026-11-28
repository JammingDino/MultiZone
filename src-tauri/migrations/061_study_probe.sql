-- A probe ("Find my level") is a quiz whose questions each name a topic and a
-- difficulty (1 basic, 2 working, 3 deep), so the next question can follow the
-- learner's answers and each topic ends known, unknown, or at the edge between.
-- Both stay NULL on an ordinary quiz.
ALTER TABLE study_questions ADD COLUMN topic TEXT;
ALTER TABLE study_questions ADD COLUMN difficulty INTEGER;
