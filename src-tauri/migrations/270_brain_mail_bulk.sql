-- A newsletter or list mailing (List-Unsubscribe, or Precedence: bulk/list/junk): its sender is not a person.
ALTER TABLE brain_mail ADD COLUMN bulk INTEGER NOT NULL DEFAULT 0;
