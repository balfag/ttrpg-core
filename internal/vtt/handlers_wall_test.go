package vtt

import (
	"context"
	"encoding/json"
	"fmt"
	"testing"

	"github.com/balfag/ttrpg-core/internal/ws"
	"github.com/balfag/ttrpg-core/internal/ws/protocol"
)

func changedWalls(t *testing.T, env protocol.Envelope) []protocol.Wall {
	t.Helper()
	var d protocol.WallsChanged
	if env.T != protocol.TypeWallsChanged || json.Unmarshal(env.D, &d) != nil {
		t.Fatalf("got %+v %s, want walls.changed", env, env.D)
	}
	return d.Walls
}

// buildWalls has the GM add walls and returns their ids; the GM's own event
// and ack are read here.
func buildWalls(t *testing.T, gm *client, id, sceneID, walls string) []string {
	t.Helper()
	gm.send("wall.create", id, fmt.Sprintf(`{"sceneId":%q,"walls":%s}`, sceneID, walls))
	changedWalls(t, gm.recv())
	var ack protocol.WallCreateAck
	if err := json.Unmarshal(gm.wantAck(id).D, &ack); err != nil {
		t.Fatal(err)
	}
	return ack.WallIDs
}

func TestTheGMBuildsWallsEveryoneSees(t *testing.T) {
	tb := newTable(t)
	scene := tb.scene("Crypt")
	a, b, gm := tb.trio()

	ids := buildWalls(t, gm, "c-1", scene, `[{"c":[0,0,140,0]},{"c":[140,0,210,0],"door":"closed"}]`)
	if len(ids) != 2 {
		t.Fatalf("ids %v", ids)
	}
	for _, c := range []*client{a, b} {
		got := changedWalls(t, c.recv())
		if len(got) != 2 || got[0].Door != "none" || got[1].Door != "closed" || got[1].C != [4]float64{140, 0, 210, 0} {
			t.Errorf("walls %+v", got)
		}
	}

	// Players neither build nor remove walls.
	a.send("wall.create", "c-2", fmt.Sprintf(`{"sceneId":%q,"walls":[{"c":[0,0,1,1]}]}`, scene))
	a.wantErr("c-2", protocol.CodeForbidden)
	a.send("wall.delete", "c-3", fmt.Sprintf(`{"sceneId":%q,"wallIds":[%q]}`, scene, ids[0]))
	a.wantErr("c-3", protocol.CodeForbidden)

	// Bad walls are refused whole.
	gm.send("wall.create", "c-4", fmt.Sprintf(`{"sceneId":%q,"walls":[{"c":[0,0,5,5]},{"c":[1,1,1,1]}]}`, scene))
	gm.wantErr("c-4", protocol.CodeBadRequest)
	gm.send("wall.create", "c-5", fmt.Sprintf(`{"sceneId":%q,"walls":[{"c":[0,0,5,5],"door":"ajar"}]}`, scene))
	gm.wantErr("c-5", protocol.CodeBadRequest)

	snap := tb.snapshotScene(ws.Viewer{PlayerID: tb.pid(tb.player)})
	if len(snap.Walls) != 2 {
		t.Errorf("snapshot walls %+v", snap.Walls)
	}

	gm.send("wall.delete", "c-6", fmt.Sprintf(`{"sceneId":%q,"wallIds":[%q]}`, scene, ids[0]))
	for _, c := range []*client{gm, a, b} {
		env := c.want(protocol.TypeWallsRemoved)
		var d protocol.WallsRemoved
		if json.Unmarshal(env.D, &d) != nil || len(d.WallIDs) != 1 || d.WallIDs[0] != ids[0] {
			t.Errorf("removed %s", env.D)
		}
	}
	gm.wantAck("c-6")
	// A wall that is gone is not found, and nothing else goes with it.
	gm.send("wall.delete", "c-7", fmt.Sprintf(`{"sceneId":%q,"wallIds":[%q,%q]}`, scene, ids[0], ids[1]))
	gm.wantErr("c-7", protocol.CodeNotFound)
	if snap := tb.snapshotScene(ws.Viewer{IsGM: true}); len(snap.Walls) != 1 {
		t.Errorf("walls left %+v", snap.Walls)
	}
}

func TestPlayersOpenUnlockedDoorsNextToTheirTokens(t *testing.T) {
	tb := newTable(t)
	scene := tb.scene("Crypt")
	a, b, gm := tb.trio()
	aid := tb.pid(tb.player)

	// A's token stands right by the door; B has none.
	createToken(t, gm, "c-1", fmt.Sprintf(`{"sceneId":%q,"x":175,"y":35,"name":"Anna","owners":[%q]}`, scene, aid))
	a.want(protocol.TypeTokenChanged)
	b.want(protocol.TypeTokenChanged)
	ids := buildWalls(t, gm, "c-2", scene, `[{"c":[140,0,210,0],"door":"closed"},{"c":[0,0,140,0]},{"c":[2000,0,2070,0],"door":"closed"}]`)
	a.want(protocol.TypeWallsChanged)
	b.want(protocol.TypeWallsChanged)
	door, wall, far := ids[0], ids[1], ids[2]

	a.send("wall.update", "c-3", fmt.Sprintf(`{"wallId":%q,"door":"open"}`, door))
	for _, c := range []*client{a, b, gm} {
		if got := changedWalls(t, c.recv()); got[0].Door != "open" {
			t.Errorf("door %+v", got)
		}
	}
	a.wantAck("c-3")

	for i, tc := range []struct {
		who  *client
		data string
	}{
		{b, fmt.Sprintf(`{"wallId":%q,"door":"closed"}`, door)},               // no token of B's near
		{a, fmt.Sprintf(`{"wallId":%q,"door":"closed"}`, far)},                // too far
		{a, fmt.Sprintf(`{"wallId":%q,"door":"open"}`, wall)},                 // not a door
		{a, fmt.Sprintf(`{"wallId":%q,"door":"locked"}`, door)},               // only open or close
		{a, fmt.Sprintf(`{"wallId":%q,"c":[0,0,9,9]}`, door)},                 // never move
		{a, fmt.Sprintf(`{"wallId":%q,"door":"closed","c":[0,0,9,9]}`, door)}, // not even with a door
	} {
		id := fmt.Sprintf("c-%d", 10+i)
		tc.who.send("wall.update", id, tc.data)
		tc.who.wantErr(id, protocol.CodeForbidden)
	}

	// A locked door stays shut for players.
	gm.send("wall.update", "c-20", fmt.Sprintf(`{"wallId":%q,"door":"locked"}`, door))
	for _, c := range []*client{gm, a, b} {
		c.want(protocol.TypeWallsChanged)
	}
	gm.wantAck("c-20")
	a.send("wall.update", "c-21", fmt.Sprintf(`{"wallId":%q,"door":"open"}`, door))
	a.wantErr("c-21", protocol.CodeForbidden)
}

func TestNotesAreTheGMsOwn(t *testing.T) {
	tb := newTable(t)
	scene := tb.scene("Crypt")
	a, b, gm := tb.trio()

	gm.send("drawing.create", "c-1", fmt.Sprintf(`{"sceneId":%q,"kind":"rect","data":%s,"color":"#e53935","layer":"gm"}`, scene, testRect))
	note := changedDrawing(t, gm.recv())
	gm.wantAck("c-1")
	if note.Layer != "gm" {
		t.Errorf("layer %q", note.Layer)
	}
	plain := draw(t, gm, "c-2", scene, "rect", testRect)
	for _, c := range []*client{a, b} {
		// The note never reaches players, only its place in the sequence;
		// the plain drawing does.
		c.want(protocol.TypeNoop)
		if got := changedDrawing(t, c.recv()); got.ID != plain || got.Layer != "play" {
			t.Errorf("player got %+v", got)
		}
	}
	snap := tb.snapshotScene(ws.Viewer{PlayerID: tb.pid(tb.player)})
	if len(snap.Drawings) != 1 || snap.Drawings[0].ID != plain {
		t.Errorf("player snapshot drawings %+v", snap.Drawings)
	}
	if snap := tb.snapshotScene(ws.Viewer{IsGM: true}); len(snap.Drawings) != 2 {
		t.Errorf("gm snapshot drawings %+v", snap.Drawings)
	}

	gm.send("drawing.delete", "c-3", fmt.Sprintf(`{"drawingId":%q}`, note.ID))
	gm.want(protocol.TypeDrawingRemoved)
	gm.wantAck("c-3")
	a.want(protocol.TypeNoop)
	b.want(protocol.TypeNoop)

	a.send("drawing.create", "c-4", fmt.Sprintf(`{"sceneId":%q,"kind":"rect","data":%s,"color":"#e53935","layer":"gm"}`, scene, testRect))
	a.wantErr("c-4", protocol.CodeForbidden)
	a.send("drawing.create", "c-5", fmt.Sprintf(`{"sceneId":%q,"kind":"rect","data":%s,"color":"#e53935","layer":"map"}`, scene, testRect))
	a.wantErr("c-5", protocol.CodeBadRequest)
}

func (tb *table) snapshotScene(who ws.Viewer) protocol.SceneView {
	tb.t.Helper()
	var tbl protocol.SnapshotTable
	if err := tb.svc.FillSnapshot(context.Background(), who, tb.camp.ID, &tbl); err != nil {
		tb.t.Fatal(err)
	}
	if tbl.Scene == nil {
		tb.t.Fatal("no scene")
	}
	return *tbl.Scene
}
