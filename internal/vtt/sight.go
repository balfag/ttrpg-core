package vtt

import (
	"github.com/balfag/ttrpg-core/internal/ws"
	"github.com/balfag/ttrpg-core/internal/ws/protocol"
)

// markSpread is how far from the centre the corner marks of a token lie, as a
// part of its size: a token is in sight when its centre or a corner mark is.
const markSpread = 0.4

// eyes are the centres of the tokens v sees with: their own, not on layer gm.
func eyes(v ws.Viewer, tokens []protocol.Token) [][2]float64 {
	var out [][2]float64
	for _, t := range tokens {
		if t.Layer != "gm" && owns(t, v) {
			out = append(out, [2]float64{t.X, t.Y})
		}
	}
	return out
}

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
