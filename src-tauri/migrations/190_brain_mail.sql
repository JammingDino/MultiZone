-- Everything, phase 3: email (docs/SECOND_BRAIN.md).
--
-- A mailbox is in Everything only when the user opts it in. A source is a
-- connected mailbox: an IMAP automation's account ('imap:<trigger id>', its
-- password in the keychain under the trigger) or the Google sign-in ('gmail').
-- Passwords and tokens are never stored here.
CREATE TABLE brain_mail_sources (
  id         TEXT PRIMARY KEY,
  enabled    INTEGER NOT NULL DEFAULT 0,
  folder     TEXT,                    -- IMAP folder, or Gmail label; NULL: INBOX / everything
  from_date  INTEGER,                 -- ms; older mail is not indexed
  facts      INTEGER NOT NULL DEFAULT 0, -- may decisions and to-dos be read out of this mail
  state      TEXT NOT NULL DEFAULT '{}', -- IMAP bookmark (UIDVALIDITY, last UID)
  error      TEXT,
  synced_at  INTEGER
);

-- The text of each indexed message, kept here (not re-fetched) so the read
-- view and a re-index never need the server. Removed with its source's opt-in.
CREATE TABLE brain_mail (
  id          TEXT PRIMARY KEY,
  source_id   TEXT NOT NULL REFERENCES brain_mail_sources(id) ON DELETE CASCADE,
  ext_id      TEXT NOT NULL,          -- IMAP '<validity>:<uid>' or the Gmail id
  subject     TEXT NOT NULL,
  sender      TEXT NOT NULL,
  recipients  TEXT NOT NULL DEFAULT '',
  at          INTEGER NOT NULL,
  folder      TEXT,
  body        TEXT NOT NULL,
  attachments TEXT NOT NULL DEFAULT '[]', -- [{name, text}]
  UNIQUE (source_id, ext_id)
);
CREATE INDEX idx_brain_mail_at ON brain_mail(at);

-- Decisions and to-dos read out of mail, only for a source with `facts` ticked.
CREATE TABLE brain_mail_facts (
  id         TEXT PRIMARY KEY,
  kind       TEXT NOT NULL,
  text       TEXT NOT NULL,
  mail_id    TEXT NOT NULL REFERENCES brain_mail(id) ON DELETE CASCADE,
  at         INTEGER NOT NULL,
  created_at INTEGER NOT NULL
);
CREATE INDEX idx_brain_mail_facts_mail ON brain_mail_facts(mail_id);
