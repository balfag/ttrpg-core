-- Game systems (ADR-0016): the campaign's system, characters built from its
-- package, and chat messages with the outcome of a sheet action.

ALTER TABLE campaign ADD COLUMN system_id TEXT;

CREATE TABLE character (
    id          TEXT    PRIMARY KEY,
    campaign_id TEXT    NOT NULL REFERENCES campaign (id) ON DELETE CASCADE,
    system_id   TEXT    NOT NULL,
    name        TEXT    NOT NULL,
    -- Field values by field id; the package defines them, the server only
    -- checks that they are scalars.
    field_values TEXT   NOT NULL CHECK (json_valid(field_values) AND json_type(field_values) = 'object'),
    created_at  INTEGER NOT NULL,
    updated_at  INTEGER NOT NULL
) STRICT;
CREATE INDEX character_campaign ON character (campaign_id, created_at);

-- The new kind needs new CHECKs, so chat_message is rebuilt. Foreign keys are
-- on during migrations: chat_message_asset is set aside first so dropping
-- chat_message cannot cascade into it.
CREATE TABLE chat_message_asset_keep AS SELECT message_id, asset_id FROM chat_message_asset;
DROP TABLE chat_message_asset;

CREATE TABLE chat_message_new (
    id               TEXT    PRIMARY KEY,
    campaign_id      TEXT    NOT NULL REFERENCES campaign (id) ON DELETE CASCADE,
    game_session_id  TEXT    REFERENCES game_session (id) ON DELETE SET NULL,
    author_player_id TEXT    REFERENCES player (id),
    kind             TEXT    NOT NULL CHECK (kind IN ('text', 'roll', 'system', 'handout', 'action')),
    visibility       TEXT    NOT NULL CHECK (visibility IN ('public', 'private', 'gm', 'self', 'blind')),
    recipients       TEXT    NOT NULL CHECK (json_valid(recipients)),
    payload          TEXT    NOT NULL CHECK (json_valid(payload)),
    created_at       INTEGER NOT NULL,
    CHECK (visibility <> 'private' OR kind IN ('text', 'handout')),
    CHECK (visibility NOT IN ('gm', 'self', 'blind') OR kind = 'roll'),
    CHECK (kind <> 'handout' OR visibility IN ('public', 'private')),
    CHECK (kind <> 'action' OR visibility = 'public')
) STRICT;
INSERT INTO chat_message_new (id, campaign_id, game_session_id, author_player_id, kind, visibility, recipients, payload, created_at)
    SELECT id, campaign_id, game_session_id, author_player_id, kind, visibility, recipients, payload, created_at FROM chat_message;
DROP TABLE chat_message;
ALTER TABLE chat_message_new RENAME TO chat_message;
CREATE INDEX chat_message_campaign_id ON chat_message (campaign_id, id);

CREATE TABLE chat_message_asset (
    message_id TEXT NOT NULL REFERENCES chat_message (id) ON DELETE CASCADE,
    asset_id   TEXT NOT NULL REFERENCES asset (id) ON DELETE RESTRICT,
    PRIMARY KEY (message_id, asset_id)
) STRICT;
CREATE INDEX chat_message_asset_asset ON chat_message_asset (asset_id);
INSERT INTO chat_message_asset (message_id, asset_id) SELECT message_id, asset_id FROM chat_message_asset_keep;
DROP TABLE chat_message_asset_keep;
