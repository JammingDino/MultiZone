-- 0.23.3: zones that exist now and carry no library entry id keep matching
-- their entry by name ('by-name'): installed before 074, or pre-installed by
-- 0.23.2's first-run seeding, which stored none. A zone made by hand from here
-- on (NULL) is never taken for a library entry that shares its name, so the
-- library's Update or Remove can't land on it.
UPDATE zones SET library_entry_id = 'by-name' WHERE library_entry_id IS NULL;
