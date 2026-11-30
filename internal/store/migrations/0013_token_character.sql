-- Initiative (MVP step 5): a token may stand for a character of the
-- campaign, so the GM's client rolls its initiative by the game system with
-- the character's fields.

ALTER TABLE token ADD COLUMN character_id TEXT REFERENCES character (id) ON DELETE SET NULL;
CREATE INDEX token_character ON token (character_id);
