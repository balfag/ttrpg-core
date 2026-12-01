package vtt

import (
	"slices"

	"github.com/balfag/ttrpg-core/internal/ws"
	"github.com/balfag/ttrpg-core/internal/ws/protocol"
)

// sceneState is what visibility needs to know about a token's scene at emit time.
type sceneState struct {
	Active bool         // the scene is the campaign's active scene
	Fog    protocol.Fog // the fog of the scene
	// With vision on: the walls and every token of the scene, after the
	// change being sent, and the size of a cell.
	Walls  []protocol.Wall
	Lights []protocol.Light
	Tokens []protocol.Token
	Cell   float64
}

// vision reports whether players see by the sight of their tokens.
func (s sceneState) vision() bool { return s.Fog.Enabled && s.Fog.Vision }

// with is s where the token t is as given (added if new).
func (s sceneState) with(t protocol.Token) sceneState {
	if !s.vision() {
		return s
	}
	tokens := make([]protocol.Token, 0, len(s.Tokens)+1)
	found := false
	for _, x := range s.Tokens {
		if x.ID == t.ID {
			x, found = t, true
		}
		tokens = append(tokens, x)
	}
	if !found {
		tokens = append(tokens, t)
	}
	s.Tokens = tokens
	return s
}

// without is s with no token tokenID.
func (s sceneState) without(tokenID string) sceneState {
	if !s.vision() {
		return s
	}
	s.Tokens = slices.DeleteFunc(slices.Clone(s.Tokens), func(t protocol.Token) bool { return t.ID == tokenID })
	return s
}

// stateOf is the state of a whole scene, its tokens all there.
func stateOf(scene protocol.SceneView, active bool) sceneState {
	return sceneState{Active: active, Fog: scene.Fog, Walls: scene.Walls, Lights: scene.Lights, Tokens: scene.Tokens, Cell: float64(scene.Grid.SizePx)}
}

// seenList is, for a player on a scene with vision, the tokens they see,
// sent along with an event so their list follows the sight; nil otherwise.
func seenList(v ws.Viewer, s sceneState) *[]protocol.Token {
	if v.IsGM || !s.vision() {
		return nil
	}
	list := visibleTokens(s.Tokens, v, s)
	return &list
}

// TokenVisible reports whether v sees t (protocol.md, «Видимость фишки для игрока»):
// the GM sees everything; a player sees tokens of the active scene only, never
// layer gm; an owner sees own tokens even when hidden; others see tokens that
// are not hidden and, with the fog on, stand in a revealed place or, with
// vision, in sight of a token of v.
func TokenVisible(t protocol.Token, v ws.Viewer, s sceneState) bool {
	if v.IsGM {
		return true
	}
	if !s.Active || t.Layer == "gm" {
		return false
	}
	if owns(t, v) {
		return true
	}
	if t.Hidden {
		return false
	}
	if s.vision() {
		return sees(v, s, marks(t, s.Cell))
	}
	return revealed(s.Fog, t.X, t.Y)
}

func owns(t protocol.Token, v ws.Viewer) bool {
	return v.PlayerID != "" && slices.Contains(t.Owners, v.PlayerID)
}

// RenderToken returns t as v sees it; the caller has checked TokenVisible.
// For a player: name is "" when nameVisibility is gm; bars keep visibility
// all, plus owners when v owns t; gm bars are dropped. The GM gets t unchanged.
// It never modifies t (slices are copied).
func RenderToken(t protocol.Token, v ws.Viewer) protocol.Token {
	out := t
	out.Owners = slices.Clone(t.Owners)
	out.Conditions = slices.Clone(t.Conditions)
	if out.Owners == nil {
		out.Owners = []string{}
	}
	if out.Conditions == nil {
		out.Conditions = []string{}
	}
	if t.Image != nil {
		img := *t.Image
		out.Image = &img
	}
	bars := make([]protocol.TokenBar, 0, len(t.Bars))
	for _, b := range t.Bars {
		if v.IsGM || b.Visibility == "all" || (b.Visibility == "owners" && owns(t, v)) {
			bars = append(bars, b)
		}
	}
	out.Bars = bars
	if !v.IsGM && t.NameVisibility == "gm" {
		out.Name = ""
	}
	return out
}

// visibleTokens returns the tokens v sees, rendered for v, in the order given.
func visibleTokens(all []protocol.Token, v ws.Viewer, s sceneState) []protocol.Token {
	out := make([]protocol.Token, 0, len(all))
	for _, t := range all {
		if TokenVisible(t, v, s) {
			out = append(out, RenderToken(t, v))
		}
	}
	return out
}

// sceneFor returns scene (whose Tokens hold every token of the scene) as v
// sees it. It copies the scene, so the original stays whole for other viewers.
func sceneFor(scene protocol.SceneView, v ws.Viewer, s sceneState) protocol.SceneView {
	scene.Tokens = visibleTokens(scene.Tokens, v, s)
	if !v.IsGM {
		drawings := make([]protocol.Drawing, 0, len(scene.Drawings))
		for _, d := range scene.Drawings {
			if d.Layer != "gm" {
				drawings = append(drawings, d)
			}
		}
		scene.Drawings = drawings
	}
	return scene
}
