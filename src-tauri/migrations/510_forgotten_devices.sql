-- A device signed out and then removed from the list: the hash of its token and nothing else (no name, address or date),
-- so when it comes back it is still told "revoked" and clears the words it kept for this computer. Kept for good, since a
-- phone can come back at any time; a hash of a random token names nobody.
CREATE TABLE forgotten_devices (token_hash TEXT PRIMARY KEY) WITHOUT ROWID;
