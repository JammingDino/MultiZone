-- Tools on demand (docs/TOOLS_ON_DEMAND.md): the tool groups this chat's model
-- loaded with `load_tools`, a JSON array of group ids in load order. NULL is none.
ALTER TABLE chats ADD COLUMN loaded_tools TEXT;
