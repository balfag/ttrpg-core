package vtt

import (
	"context"
	"database/sql"
	"errors"
	"fmt"

	"github.com/balfag/ttrpg-core/internal/ws/protocol"
)

// Limits of the lights (protocol.md, «Свет»).
const (
	maxLightsPerScene = 500
	// maxReach is the longest radius of a light or of darkvision, in cells.
	maxReach = 100
)

const lightSelect = `SELECT l.id, l.scene_id, l.x, l.y, l.bright, l.dim FROM light l`

func scanLight(r rowScanner) (protocol.Light, error) {
	var l protocol.Light
	err := r.Scan(&l.ID, &l.SceneID, &l.X, &l.Y, &l.Bright, &l.Dim)
	return l, err
}

// listLights reads every light of a scene, by id.
func listLights(ctx context.Context, q queryer, sceneID string) ([]protocol.Light, error) {
	rows, err := q.QueryContext(ctx, lightSelect+` WHERE l.scene_id = ? ORDER BY l.id`, sceneID)
	if err != nil {
		return nil, fmt.Errorf("list lights: %w", err)
	}
	defer func() { _ = rows.Close() }()
	out := []protocol.Light{}
	for rows.Next() {
		l, err := scanLight(rows)
		if err != nil {
			return nil, fmt.Errorf("scan light: %w", err)
		}
		out = append(out, l)
	}
	if err := rows.Err(); err != nil {
		return nil, fmt.Errorf("list lights: %w", err)
	}
	return out, nil
}

// validGlow checks radii in cells: 0..maxReach, the dim one no shorter.
func validGlow(g protocol.Glow) error {
	if !finite(g.Bright, g.Dim) || g.Bright < 0 || g.Dim < 0 || g.Bright > maxReach || g.Dim > maxReach {
		return invalid("light radii must be 0..%d cells", maxReach)
	}
	if g.Dim < g.Bright {
		return invalid("the dim radius must not be shorter than the bright one")
	}
	return nil
}

// validLight checks a light within its scene.
func validLight(l protocol.Light, sc tokenScene) error {
	if !finite(l.X, l.Y) || l.X < 0 || l.Y < 0 || l.X > float64(sc.width) || l.Y > float64(sc.height) {
		return invalid("a light must be within the scene")
	}
	return validGlow(protocol.Glow{Bright: l.Bright, Dim: l.Dim})
}

// LightsResult is lights after a change, whether their scene was active, and
// the scene after it, for the sight of the players.
type LightsResult struct {
	SceneID string
	Lights  []protocol.Light
	Active  bool
	State   sceneState
}

// CreateLight adds a light to a scene of the campaign; the GM only.
func (s *Service) CreateLight(ctx context.Context, campaignID string, in protocol.LightCreate) (LightsResult, error) {
	res := LightsResult{SceneID: in.SceneID}
	err := s.tx(ctx, func(tx *sql.Tx) error {
		sc, err := loadTokenScene(ctx, tx, campaignID, in.SceneID)
		if err != nil {
			return err
		}
		l := protocol.Light{ID: newID(), SceneID: in.SceneID, X: in.X, Y: in.Y, Bright: in.Bright, Dim: in.Dim}
		if err := validLight(l, sc); err != nil {
			return err
		}
		var count int
		if err := tx.QueryRowContext(ctx, `SELECT count(*) FROM light WHERE scene_id = ?`, in.SceneID).Scan(&count); err != nil {
			return fmt.Errorf("count lights: %w", err)
		}
		if count >= maxLightsPerScene {
			return invalid("a scene holds at most %d lights", maxLightsPerScene)
		}
		nowMs := s.now().UnixMilli()
		if _, err := tx.ExecContext(ctx,
			`INSERT INTO light (id, scene_id, x, y, bright, dim, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?)`,
			l.ID, l.SceneID, l.X, l.Y, l.Bright, l.Dim, nowMs, nowMs); err != nil {
			return fmt.Errorf("insert light: %w", err)
		}
		res.Lights, res.Active = []protocol.Light{l}, sc.active
		res.State, err = sightAfter(ctx, tx, campaignID, in.SceneID)
		return err
	})
	return res, err
}

// loadLight reads a light of the campaign; another campaign's is ErrNotFound.
func loadLight(ctx context.Context, tx *sql.Tx, campaignID, lightID string) (protocol.Light, error) {
	l, err := scanLight(tx.QueryRowContext(ctx,
		lightSelect+` JOIN scene s ON s.id = l.scene_id WHERE l.id = ? AND s.campaign_id = ?`, lightID, campaignID))
	if errors.Is(err, sql.ErrNoRows) {
		return l, ErrNotFound
	}
	if err != nil {
		return l, fmt.Errorf("load light: %w", err)
	}
	return l, nil
}

// UpdateLight moves a light or changes its radii; the GM only.
func (s *Service) UpdateLight(ctx context.Context, campaignID string, in protocol.LightUpdate) (LightsResult, error) {
	var res LightsResult
	err := s.tx(ctx, func(tx *sql.Tx) error {
		l, err := loadLight(ctx, tx, campaignID, in.LightID)
		if err != nil {
			return err
		}
		sc, err := loadTokenScene(ctx, tx, campaignID, l.SceneID)
		if err != nil {
			return err
		}
		for _, f := range []struct {
			v   *float64
			dst *float64
		}{{in.X, &l.X}, {in.Y, &l.Y}, {in.Bright, &l.Bright}, {in.Dim, &l.Dim}} {
			if f.v != nil {
				*f.dst = *f.v
			}
		}
		if err := validLight(l, sc); err != nil {
			return err
		}
		if _, err := tx.ExecContext(ctx, `UPDATE light SET x = ?, y = ?, bright = ?, dim = ?, updated_at = ? WHERE id = ?`,
			l.X, l.Y, l.Bright, l.Dim, s.now().UnixMilli(), l.ID); err != nil {
			return fmt.Errorf("update light: %w", err)
		}
		res = LightsResult{SceneID: l.SceneID, Lights: []protocol.Light{l}, Active: sc.active}
		res.State, err = sightAfter(ctx, tx, campaignID, l.SceneID)
		return err
	})
	return res, err
}

// DeleteLight removes a light; the GM only.
func (s *Service) DeleteLight(ctx context.Context, campaignID, lightID string) (LightsResult, error) {
	var res LightsResult
	err := s.tx(ctx, func(tx *sql.Tx) error {
		l, err := loadLight(ctx, tx, campaignID, lightID)
		if err != nil {
			return err
		}
		active, err := sceneIsActive(ctx, tx, campaignID, l.SceneID)
		if err != nil {
			return err
		}
		if _, err := tx.ExecContext(ctx, `DELETE FROM light WHERE id = ?`, l.ID); err != nil {
			return fmt.Errorf("delete light: %w", err)
		}
		res = LightsResult{SceneID: l.SceneID, Lights: []protocol.Light{l}, Active: active}
		res.State, err = sightAfter(ctx, tx, campaignID, l.SceneID)
		return err
	})
	return res, err
}
