-- The model's create_skill and update_skill stamped skills in seconds while
-- everything else (Settings, the API) uses milliseconds, so GET /api/skills
-- mixed the two (sweep 33). Seconds since 1970 stay under 10^11 until the year
-- 5138; milliseconds passed it in 1973.
UPDATE skills SET created_at = created_at * 1000 WHERE created_at < 100000000000;
UPDATE skills SET updated_at = updated_at * 1000 WHERE updated_at < 100000000000;
