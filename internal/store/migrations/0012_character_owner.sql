-- Player characters (MVP step 2): a character may belong to a participant,
-- and keeps the computed fields the GM's client last worked out for it, so a
-- player sees them without the game system's scripts.

ALTER TABLE character ADD COLUMN owner_player_id TEXT REFERENCES player (id) ON DELETE SET NULL;
ALTER TABLE character ADD COLUMN computed_values TEXT NOT NULL DEFAULT '{}'
    CHECK (json_valid(computed_values) AND json_type(computed_values) = 'object');
CREATE INDEX character_owner ON character (owner_player_id);
