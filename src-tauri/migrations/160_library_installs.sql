-- Library installs (sharing phase 2, docs/PACKS.md): where an installed pack came
-- from and at which version, with the pack as installed (the base a later update
-- is compared against) and a fingerprint of each item as installed (a different
-- one now means the user edited it).
CREATE TABLE IF NOT EXISTS library_installs (
  id           TEXT PRIMARY KEY,
  source       TEXT NOT NULL,
  pack_id      TEXT NOT NULL,
  name         TEXT NOT NULL,
  version      TEXT NOT NULL,
  base_pack    TEXT NOT NULL,
  items        TEXT NOT NULL DEFAULT '[]',
  mcp_map      TEXT NOT NULL DEFAULT '{}',
  installed_at INTEGER NOT NULL,
  updated_at   INTEGER NOT NULL,
  UNIQUE (source, pack_id)
);
