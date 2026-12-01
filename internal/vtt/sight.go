package vtt

import (
	"math"

	"github.com/balfag/ttrpg-core/internal/ws"
	"github.com/balfag/ttrpg-core/internal/ws/protocol"
)

// markSpread is how far from the centre the corner marks of a token lie, as a
// part of its size: a token is in sight when its centre or a corner mark is.
const markSpread = 0.4

// eye is where a token of the viewer sees from and how far it sees in the
// dark, in pixels.
type eye struct {
	at         [2]float64
	darkvision float64
}

// eyes are the tokens v sees with: their own, not on layer gm.
func eyes(v ws.Viewer, tokens []protocol.Token, cell float64) []eye {
	var out []eye
	for _, t := range tokens {
		if t.Layer != "gm" && owns(t, v) {
			out = append(out, eye{at: [2]float64{t.X, t.Y}, darkvision: t.Darkvision * cell})
		}
	}
	return out
}

// lamp is a light where it shines from, its reach in pixels.
type lamp struct {
	at    [2]float64
	reach float64
}

// lamps are the lights of the scene and the lights tokens carry; a token on
// layer gm or hidden lights nothing, or it would give itself away.
func lamps(s sceneState) []lamp {
	var out []lamp
	for _, l := range s.Lights {
		if l.Dim > 0 {
			out = append(out, lamp{at: [2]float64{l.X, l.Y}, reach: l.Dim * s.Cell})
		}
	}
	for _, t := range s.Tokens {
		if t.Light.Dim > 0 && t.Layer != "gm" && !t.Hidden {
			out = append(out, lamp{at: [2]float64{t.X, t.Y}, reach: t.Light.Dim * s.Cell})
		}
	}
	return out
}

// sees reports whether some eye of v sees one of the points: in sight and, at
// night, lit or within its darkvision.
func sees(v ws.Viewer, s sceneState, points [][2]float64) bool {
	es := eyes(v, s.Tokens, s.Cell)
	if !s.Fog.Dark {
		at := make([][2]float64, len(es))
		for i, e := range es {
			at[i] = e.at
		}
		return inSight(at, points, s.Walls)
	}
	ls := lamps(s)
	for _, p := range points {
		lit := false
		litKnown := false
		for _, e := range es {
			if !clearLine(e.at, p, s.Walls) {
				continue
			}
			if dist(e.at, p) <= e.darkvision {
				return true
			}
			if !litKnown {
				lit, litKnown = isLit(p, ls, s.Walls), true
			}
			if lit {
				return true
			}
		}
	}
	return false
}

// isLit reports whether a lamp reaches p with no wall between.
func isLit(p [2]float64, ls []lamp, walls []protocol.Wall) bool {
	for _, l := range ls {
		if dist(l.at, p) <= l.reach && clearLine(l.at, p, walls) {
			return true
		}
	}
	return false
}

func dist(a, b [2]float64) float64 { return math.Hypot(a[0]-b[0], a[1]-b[1]) }

// marks are the points of t that may be seen: its centre and four points
// towards its corners. cell is the size of a cell in pixels.
func marks(t protocol.Token, cell float64) [][2]float64 {
	dx, dy := t.W*cell*markSpread, t.H*cell*markSpread
	return [][2]float64{
		{t.X, t.Y},
		{t.X - dx, t.Y - dy}, {t.X + dx, t.Y - dy},
		{t.X - dx, t.Y + dy}, {t.X + dx, t.Y + dy},
	}
}

// blocksSight reports whether a wall stops sight: any but an open door.
func blocksSight(w protocol.Wall) bool { return w.Door != "open" }

// inSight reports whether some eye sees some of the points: no wall that
// blocks sight crosses the line between them.
func inSight(eyes, points [][2]float64, walls []protocol.Wall) bool {
	for _, e := range eyes {
		for _, p := range points {
			if clearLine(e, p, walls) {
				return true
			}
		}
	}
	return false
}

func clearLine(a, b [2]float64, walls []protocol.Wall) bool {
	for _, w := range walls {
		if blocksSight(w) && crosses(a, b, [2]float64{w.C[0], w.C[1]}, [2]float64{w.C[2], w.C[3]}) {
			return false
		}
	}
	return true
}

// crosses reports whether segments ab and cd meet; touching counts, so sight
// does not slip through where two walls join.
func crosses(a, b, c, d [2]float64) bool {
	o1, o2 := orient(a, b, c), orient(a, b, d)
	o3, o4 := orient(c, d, a), orient(c, d, b)
	if o1*o2 < 0 && o3*o4 < 0 {
		return true
	}
	return (o1 == 0 && within(a, b, c)) || (o2 == 0 && within(a, b, d)) ||
		(o3 == 0 && within(c, d, a)) || (o4 == 0 && within(c, d, b))
}

// orient is the sign of the turn a -> b -> c: 1, -1 or 0 when in line.
func orient(a, b, c [2]float64) int {
	v := (b[0]-a[0])*(c[1]-a[1]) - (b[1]-a[1])*(c[0]-a[0])
	switch {
	case v > 1e-9:
		return 1
	case v < -1e-9:
		return -1
	}
	return 0
}

// within reports whether p, in line with ab, lies on the segment.
func within(a, b, p [2]float64) bool {
	return min(a[0], b[0]) <= p[0] && p[0] <= max(a[0], b[0]) &&
		min(a[1], b[1]) <= p[1] && p[1] <= max(a[1], b[1])
}
