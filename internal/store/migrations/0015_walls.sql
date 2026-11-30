-- Walls and doors of a scene, and drawings only the GM sees (data-model.md, «Стены и двери»).

ALTER TABLE drawing ADD COLUMN layer TEXT NOT NULL DEFAULT 'play' CHECK (layer IN ('play', 'gm'));

CREATE TABLE wall (
    id         TEXT    PRIMARY KEY,
    scene_id   TEXT    NOT NULL REFERENCES scene (id) ON DELETE CASCADE,
    x1         REAL    NOT NULL,
    y1         REAL    NOT NULL,
    x2         REAL    NOT NULL,
    y2         REAL    NOT NULL,
    door       TEXT    NOT NULL CHECK (door IN ('none', 'closed', 'open', 'locked')),
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
) STRICT;
CREATE INDEX wall_scene_id ON wall (scene_id);
