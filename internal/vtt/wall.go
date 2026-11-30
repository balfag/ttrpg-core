package vtt

import (
	"context"
	"database/sql"
	"encoding/json"
	"errors"
	"fmt"
	"math"

	"github.com/balfag/ttrpg-core/internal/ws"
	"github.com/balfag/ttrpg-core/internal/ws/protocol"
)

// Limits of the walls (protocol.md, «Стены и двери»).
const (
	maxWallsPerCommand = 500
	maxWallsPerScene   = 5000
	// doorReach is how far past its own edge a player's token reaches a door, in cells.
	doorReach = 1.5
)

const wallSelect = `SELECT w.id, w.scene_id, w.x1, w.y1, w.x2, w.y2, w.door FROM wall w`

func scanWall(r rowScanner) (protocol.Wall, error) {
	var w protocol.Wall
	err := r.Scan(&w.ID, &w.SceneID, &w.C[0], &w.C[1], &w.C[2], &w.C[3], &w.Door)
	return w, err
}

// listWalls reads every wall of a scene, by id.
func listWalls(ctx context.Context, q queryer, sceneID string) ([]protocol.Wall, error) {
	rows, err := q.QueryContext(ctx, wallSelect+` WHERE w.scene_id = ? ORDER BY w.id`, sceneID)
	if err != nil {
		return nil, fmt.Errorf("list walls: %w", err)
	}
	defer func() { _ = rows.Close() }()
	out := []protocol.Wall{}
	for rows.Next() {
		w, err := scanWall(rows)
		if err != nil {
			return nil, fmt.Errorf("scan wall: %w", err)
		}
		out = append(out, w)
	}
	if err := rows.Err(); err != nil {
		return nil, fmt.Errorf("list walls: %w", err)
	}
	return out, nil
}

// validWall checks the ends of a wall: finite, within ±maxCoord and apart.
func validWall(c [4]float64) error {
	if !validCoord(c[0], c[1], c[2], c[3]) {
		return invalid("wall ends must be within ±%d", maxCoord)
	}
	if c[0] == c[2] && c[1] == c[3] {
		return invalid("wall ends must differ")
	}
	return nil
}

func validDoor(door string) error {
	if !validEnum(door, "none", "closed", "open", "locked") {
		return invalid("door must be none, closed, open or locked")
	}
	return nil
}

// WallsResult is walls after a change and whether their scene was active.
// State is the scene after the change, for the sight of the players.
type WallsResult struct {
	SceneID string
	Walls   []protocol.Wall
	Active  bool
	State   sceneState
}

// sightAfter is the state of a scene after a change of its walls: with vision
// on, every wall and token, so the players' lists follow a door.
func sightAfter(ctx context.Context, tx *sql.Tx, campaignID, sceneID string) (sceneState, error) {
	sc, err := loadTokenScene(ctx, tx, campaignID, sceneID)
	return sc.state(), err
}

// CreateWalls adds walls to a scene of the campaign; the GM only.
func (s *Service) CreateWalls(ctx context.Context, campaignID string, in protocol.WallCreate) (WallsResult, error) {
	res := WallsResult{SceneID: in.SceneID}
	if len(in.Walls) < 1 || len(in.Walls) > maxWallsPerCommand {
		return res, invalid("walls must hold 1..%d walls", maxWallsPerCommand)
	}
	err := s.tx(ctx, func(tx *sql.Tx) error {
		active, err := sceneIsActive(ctx, tx, campaignID, in.SceneID)
		if err != nil {
			return err
		}
		var count int
		if err := tx.QueryRowContext(ctx, `SELECT count(*) FROM wall WHERE scene_id = ?`, in.SceneID).Scan(&count); err != nil {
			return fmt.Errorf("count walls: %w", err)
		}
		if count+len(in.Walls) > maxWallsPerScene {
			return invalid("a scene holds at most %d walls", maxWallsPerScene)
		}
		nowMs := s.now().UnixMilli()
		for _, n := range in.Walls {
			if err := validWall(n.C); err != nil {
				return err
			}
			door := n.Door
			if door == "" {
				door = "none"
			}
			if err := validDoor(door); err != nil {
				return err
			}
			w := protocol.Wall{ID: newID(), SceneID: in.SceneID, C: n.C, Door: door}
			if _, err := tx.ExecContext(ctx,
				`INSERT INTO wall (id, scene_id, x1, y1, x2, y2, door, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)`,
				w.ID, w.SceneID, w.C[0], w.C[1], w.C[2], w.C[3], w.Door, nowMs, nowMs); err != nil {
				return fmt.Errorf("insert wall: %w", err)
			}
			res.Walls = append(res.Walls, w)
		}
		res.Active = active
		res.State, err = sightAfter(ctx, tx, campaignID, in.SceneID)
		return err
	})
	return res, err
}

// UpdateWall moves a wall or changes its door. The GM may change anything; a
// player may only open or close an unlocked door of the active scene that a
// token of theirs stands next to.
func (s *Service) UpdateWall(ctx context.Context, campaignID string, v ws.Viewer, in protocol.WallUpdate) (WallsResult, error) {
	var res WallsResult
	err := s.tx(ctx, func(tx *sql.Tx) error {
		w, err := scanWall(tx.QueryRowContext(ctx,
			wallSelect+` JOIN scene s ON s.id = w.scene_id WHERE w.id = ? AND s.campaign_id = ?`, in.WallID, campaignID))
		if errors.Is(err, sql.ErrNoRows) {
			return ErrNotFound
		}
		if err != nil {
			return fmt.Errorf("load wall: %w", err)
		}
		active, err := sceneIsActive(ctx, tx, campaignID, w.SceneID)
		if err != nil {
			return err
		}
		if !v.IsGM {
			if err := s.mayUseDoor(ctx, tx, campaignID, v, w, active, in); err != nil {
				return err
			}
		}
		if in.C != nil {
			if err := validWall(*in.C); err != nil {
				return err
			}
			w.C = *in.C
		}
		if in.Door != nil {
			if err := validDoor(*in.Door); err != nil {
				return err
			}
			w.Door = *in.Door
		}
		if _, err := tx.ExecContext(ctx, `UPDATE wall SET x1 = ?, y1 = ?, x2 = ?, y2 = ?, door = ?, updated_at = ? WHERE id = ?`,
			w.C[0], w.C[1], w.C[2], w.C[3], w.Door, s.now().UnixMilli(), w.ID); err != nil {
			return fmt.Errorf("update wall: %w", err)
		}
		res = WallsResult{SceneID: w.SceneID, Walls: []protocol.Wall{w}, Active: active}
		res.State, err = sightAfter(ctx, tx, campaignID, w.SceneID)
		return err
	})
	return res, err
}

func (s *Service) mayUseDoor(ctx context.Context, tx *sql.Tx, campaignID string, v ws.Viewer, w protocol.Wall, active bool, in protocol.WallUpdate) error {
	forbidden := func(msg string) error { return ws.Errorf(protocol.CodeForbidden, "%s", msg) }
	switch {
	case !active:
		return errPlayerScene()
	case in.C != nil || in.Door == nil:
		return forbidden("a player may only open or close a door")
	case w.Door == "none":
		return forbidden("this is not a door")
	case w.Door == "locked":
		return forbidden("the door is locked")
	case *in.Door != "open" && *in.Door != "closed":
		return forbidden("a player may only open or close a door")
	}
	row, err := loadScene(ctx, tx, campaignID, w.SceneID)
	if err != nil {
		return err
	}
	tokens, err := listTokens(ctx, tx, w.SceneID)
	if err != nil {
		return err
	}
	cell := float64(row.grid.SizePx)
	for _, t := range tokens {
		if !owns(t, v) || t.Layer == "gm" {
			continue
		}
		reach := (math.Max(t.W, t.H)/2 + doorReach) * cell
		if segmentDistance(t.X, t.Y, w.C) <= reach {
			return nil
		}
	}
	return forbidden("no token of yours is next to the door")
}

// segmentDistance is the distance from (x, y) to the segment c.
func segmentDistance(x, y float64, c [4]float64) float64 {
	dx, dy := c[2]-c[0], c[3]-c[1]
	t := 0.0
	if l := dx*dx + dy*dy; l > 0 {
		t = math.Max(0, math.Min(1, ((x-c[0])*dx+(y-c[1])*dy)/l))
	}
	return math.Hypot(x-(c[0]+t*dx), y-(c[1]+t*dy))
}

// DeleteWalls removes walls of a scene of the campaign; the GM only. Every id
// must be a wall of that scene.
func (s *Service) DeleteWalls(ctx context.Context, campaignID string, in protocol.WallDelete) (WallsResult, error) {
	res := WallsResult{SceneID: in.SceneID}
	if len(in.WallIDs) < 1 || len(in.WallIDs) > maxWallsPerCommand {
		return res, invalid("wallIds must hold 1..%d ids", maxWallsPerCommand)
	}
	err := s.tx(ctx, func(tx *sql.Tx) error {
		active, err := sceneIsActive(ctx, tx, campaignID, in.SceneID)
		if err != nil {
			return err
		}
		seen := map[string]bool{}
		for _, id := range in.WallIDs {
			if seen[id] {
				return invalid("wallIds must not repeat")
			}
			seen[id] = true
		}
		ids, err := json.Marshal(in.WallIDs)
		if err != nil {
			return fmt.Errorf("encode wall ids: %w", err)
		}
		r, err := tx.ExecContext(ctx,
			`DELETE FROM wall WHERE scene_id = ? AND id IN (SELECT value FROM json_each(?))`, in.SceneID, string(ids))
		if err != nil {
			return fmt.Errorf("delete walls: %w", err)
		}
		n, err := r.RowsAffected()
		if err != nil {
			return fmt.Errorf("delete walls: %w", err)
		}
		if int(n) != len(in.WallIDs) {
			return ErrNotFound
		}
		for _, id := range in.WallIDs {
			res.Walls = append(res.Walls, protocol.Wall{ID: id, SceneID: in.SceneID})
		}
		res.Active = active
		res.State, err = sightAfter(ctx, tx, campaignID, in.SceneID)
		return err
	})
	return res, err
}
