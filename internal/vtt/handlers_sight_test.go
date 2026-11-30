package vtt

import (
	"encoding/json"
	"fmt"
	"slices"
	"testing"

	"github.com/balfag/ttrpg-core/internal/ws"
	"github.com/balfag/ttrpg-core/internal/ws/protocol"
)

// seen is the names of the tokens an event replaces a player's list with;
// nil when it carries no list.
func seen(t *testing.T, env protocol.Envelope) []string {
	t.Helper()
	var d struct {
		Tokens *[]protocol.Token `json:"tokens"`
	}
	if err := json.Unmarshal(env.D, &d); err != nil {
		t.Fatal(err)
	}
	if d.Tokens == nil {
		return nil
	}
	names := []string{}
	for _, x := range *d.Tokens {
		names = append(names, x.Name)
	}
	slices.Sort(names)
	return names
}

func wantSeen(t *testing.T, env protocol.Envelope, typ string, names ...string) {
	t.Helper()
	if env.T != typ {
		t.Fatalf("got %s %s, want %s", env.T, env.D, typ)
	}
	got := seen(t, env)
	if names == nil {
		names = []string{}
	}
	if got == nil || !slices.Equal(got, names) {
		t.Errorf("%s: sees %v, want %v", typ, got, names)
	}
}

func TestPlayersSeeWhatTheirTokensSee(t *testing.T) {
	tb := newTable(t)
	scene := tb.scene("Crypt")
	a, b, gm := tb.trio()
	aid := tb.pid(tb.player)

	// Anna (A's) stands above a wall with a closed door; the goblin is below.
	anna, _ := createToken(t, gm, "c-1", fmt.Sprintf(`{"sceneId":%q,"x":500,"y":100,"name":"Anna","owners":[%q]}`, scene, aid))
	a.want(protocol.TypeTokenChanged)
	b.want(protocol.TypeTokenChanged)
	goblin, _ := createToken(t, gm, "c-2", fmt.Sprintf(`{"sceneId":%q,"x":500,"y":400,"name":"Goblin"}`, scene))
	a.want(protocol.TypeTokenChanged)
	b.want(protocol.TypeTokenChanged)
	ids := buildWalls(t, gm, "c-3", scene, `[{"c":[0,250,400,250]},{"c":[400,250,600,250],"door":"closed"},{"c":[600,250,1400,250]}]`)
	a.want(protocol.TypeWallsChanged)
	b.want(protocol.TypeWallsChanged)
	door := ids[1]

	gm.send("fog.set", "c-4", fmt.Sprintf(`{"sceneId":%q,"enabled":true,"vision":true,"explored":true}`, scene))
	gm.want(protocol.TypeFogChanged)
	gm.wantAck("c-4")
	wantSeen(t, a.recv(), protocol.TypeFogChanged, "Anna")
	wantSeen(t, b.recv(), protocol.TypeFogChanged) // B has no token to see with

	// The door opens: Anna sees the goblin through it.
	gm.send("wall.update", "c-5", fmt.Sprintf(`{"wallId":%q,"door":"open"}`, door))
	if seen(t, gm.want(protocol.TypeWallsChanged)) != nil {
		t.Error("the GM got a list of tokens")
	}
	gm.wantAck("c-5")
	wantSeen(t, a.recv(), protocol.TypeWallsChanged, "Anna", "Goblin")
	wantSeen(t, b.recv(), protocol.TypeWallsChanged)

	// Shut again, and the goblin walks around the wall to Anna.
	gm.send("wall.update", "c-6", fmt.Sprintf(`{"wallId":%q,"door":"closed"}`, door))
	gm.want(protocol.TypeWallsChanged)
	gm.wantAck("c-6")
	wantSeen(t, a.recv(), protocol.TypeWallsChanged, "Anna")
	wantSeen(t, b.recv(), protocol.TypeWallsChanged)
	gm.send("token.move", "c-7", fmt.Sprintf(`{"tokenId":%q,"x":300,"y":150}`, goblin))
	gm.want(protocol.TypeTokenChanged)
	gm.wantAck("c-7")
	wantSeen(t, a.recv(), protocol.TypeTokenChanged, "Anna", "Goblin")
	wantSeen(t, b.recv(), protocol.TypeTokenRemoved)

	if got := tb.snapshotTokens(ws.Viewer{PlayerID: aid}); len(got) != 2 {
		t.Errorf("A's snapshot %+v", got)
	}

	// A's only token goes: A sees nothing.
	gm.send("token.delete", "c-8", fmt.Sprintf(`{"tokenId":%q}`, anna))
	gm.want(protocol.TypeTokenRemoved)
	gm.wantAck("c-8")
	wantSeen(t, a.recv(), protocol.TypeTokenRemoved)
	wantSeen(t, b.recv(), protocol.TypeTokenRemoved)

	// The GM makes the players forget what they explored.
	gm.send("fog.forget", "c-9", fmt.Sprintf(`{"sceneId":%q}`, scene))
	var d protocol.FogChanged
	if err := json.Unmarshal(gm.want(protocol.TypeFogChanged).D, &d); err != nil || d.Fog.Epoch != 1 || !d.Fog.Vision || !d.Fog.Explored {
		t.Errorf("fog %+v %v", d.Fog, err)
	}
	gm.wantAck("c-9")
	a.want(protocol.TypeFogChanged)
	b.want(protocol.TypeFogChanged)
	a.send("fog.forget", "c-10", fmt.Sprintf(`{"sceneId":%q}`, scene))
	a.wantErr("c-10", protocol.CodeForbidden)
}

func TestSightStopsAtWalls(t *testing.T) {
	walls := []protocol.Wall{
		{C: [4]float64{0, 10, 10, 10}, Door: "none"},
		{C: [4]float64{10, 10, 20, 10}, Door: "open"},
	}
	eye := [][2]float64{{5, 0}}
	for _, tc := range []struct {
		name string
		at   [2]float64
		want bool
	}{
		{"same side", [2]float64{5, 5}, true},
		{"behind the wall", [2]float64{5, 20}, false},
		{"through the open door", [2]float64{17, 20}, true},
		{"past the end of the wall", [2]float64{-20, 20}, true},
	} {
		if got := inSight(eye, [][2]float64{tc.at}, walls); got != tc.want {
			t.Errorf("%s: %v, want %v", tc.name, got, tc.want)
		}
	}
	// Where two blocking walls meet, sight does not slip between them.
	joint := []protocol.Wall{{C: [4]float64{0, 10, 10, 10}, Door: "none"}, {C: [4]float64{10, 10, 20, 10}, Door: "closed"}}
	if inSight([][2]float64{{10, 0}}, [][2]float64{{10, 20}}, joint) {
		t.Error("sight slipped through a joint")
	}
}
