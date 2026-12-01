-- Lights of a scene and the light and darkvision of tokens (data-model.md, «Свет»).

ALTER TABLE token ADD COLUMN light_bright REAL NOT NULL DEFAULT 0;
ALTER TABLE token ADD COLUMN light_dim    REAL NOT NULL DEFAULT 0;
ALTER TABLE token ADD COLUMN darkvision   REAL NOT NULL DEFAULT 0;

CREATE TABLE light (
    id         TEXT    PRIMARY KEY,
    scene_id   TEXT    NOT NULL REFERENCES scene (id) ON DELETE CASCADE,
    x          REAL    NOT NULL,
    y          REAL    NOT NULL,
    bright     REAL    NOT NULL,
    dim        REAL    NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
) STRICT;
CREATE INDEX light_scene_id ON light (scene_id);
