package vtt

import (
	"encoding/json"
	"fmt"
	"testing"

	"github.com/balfag/ttrpg-core/internal/ws/protocol"
)

func TestAtNightPlayersSeeWhatIsLitOrInTheirDarkvision(t *testing.T) {
	tb := newTable(t)
	scene := tb.scene("Crypt")
	a, b, gm := tb.trio()
	aid := tb.pid(tb.player)

	anna, _ := createToken(t, gm, "c-1", fmt.Sprintf(`{"sceneId":%q,"x":100,"y":100,"name":"Anna","owners":[%q]}`, scene, aid))
	a.want(protocol.TypeTokenChanged)
	b.want(protocol.TypeTokenChanged)
	goblin, _ := createToken(t, gm, "c-2", fmt.Sprintf(`{"sceneId":%q,"x":600,"y":100,"name":"Goblin"}`, scene))
	a.want(protocol.TypeTokenChanged)
	b.want(protocol.TypeTokenChanged)

	// Night falls: the goblin stands in the dark.
	gm.send("fog.set", "c-3", fmt.Sprintf(`{"sceneId":%q,"enabled":true,"vision":true,"dark":true}`, scene))
	var fog protocol.FogChanged
	if err := json.Unmarshal(gm.want(protocol.TypeFogChanged).D, &fog); err != nil || !fog.Fog.Dark {
		t.Fatalf("fog %+v %v", fog.Fog, err)
	}
	gm.wantAck("c-3")
	wantSeen(t, a.recv(), protocol.TypeFogChanged, "Anna")
	b.want(protocol.TypeFogChanged)

	// A brazier lights it.
	gm.send("light.create", "c-4", fmt.Sprintf(`{"sceneId":%q,"x":600,"y":160,"bright":1,"dim":2}`, scene))
	gm.want(protocol.TypeLightsChanged)
	var ack protocol.LightCreateAck
	if err := json.Unmarshal(gm.wantAck("c-4").D, &ack); err != nil || ack.LightID == "" {
		t.Fatalf("ack %+v %v", ack, err)
	}
	wantSeen(t, a.recv(), protocol.TypeLightsChanged, "Anna", "Goblin")
	b.want(protocol.TypeLightsChanged)

	// Too short to reach it.
	gm.send("light.update", "c-5", fmt.Sprintf(`{"lightId":%q,"bright":0,"dim":0.5}`, ack.LightID))
	gm.want(protocol.TypeLightsChanged)
	gm.wantAck("c-5")
	wantSeen(t, a.recv(), protocol.TypeLightsChanged, "Anna")
	b.want(protocol.TypeLightsChanged)

	gm.send("light.delete", "c-6", fmt.Sprintf(`{"lightId":%q}`, ack.LightID))
	gm.want(protocol.TypeLightsRemoved)
	gm.wantAck("c-6")
	wantSeen(t, a.recv(), protocol.TypeLightsRemoved, "Anna")
	b.want(protocol.TypeLightsRemoved)

	// The goblin's own torch gives it away, unless it is hidden.
	gm.send("token.update", "c-7", fmt.Sprintf(`{"tokenId":%q,"light":{"bright":1,"dim":2}}`, goblin))
	gm.want(protocol.TypeTokenChanged)
	gm.wantAck("c-7")
	wantSeen(t, a.recv(), protocol.TypeTokenChanged, "Anna", "Goblin")
	b.want(protocol.TypeTokenRemoved)
	gm.send("token.update", "c-8", fmt.Sprintf(`{"tokenId":%q,"hidden":true}`, goblin))
	gm.want(protocol.TypeTokenChanged)
	gm.wantAck("c-8")
	wantSeen(t, a.recv(), protocol.TypeTokenRemoved, "Anna")
	b.want(protocol.TypeTokenRemoved)
	gm.send("token.update", "c-9", fmt.Sprintf(`{"tokenId":%q,"hidden":false,"light":{"bright":0,"dim":0}}`, goblin))
	gm.want(protocol.TypeTokenChanged)
	gm.wantAck("c-9")
	wantSeen(t, a.recv(), protocol.TypeTokenRemoved, "Anna")
	b.want(protocol.TypeTokenRemoved)

	// Anna's darkvision reaches it.
	gm.send("token.update", "c-10", fmt.Sprintf(`{"tokenId":%q,"darkvision":12}`, anna))
	gm.want(protocol.TypeTokenChanged)
	gm.wantAck("c-10")
	wantSeen(t, a.recv(), protocol.TypeTokenChanged, "Anna", "Goblin")
	b.want(protocol.TypeTokenRemoved)

	// Players set no lights, and bad lights are refused.
	a.send("light.create", "c-11", fmt.Sprintf(`{"sceneId":%q,"x":10,"y":10,"bright":1,"dim":2}`, scene))
	a.wantErr("c-11", protocol.CodeForbidden)
	for i, data := range []string{
		fmt.Sprintf(`{"sceneId":%q,"x":10,"y":10,"bright":3,"dim":2}`, scene),
		fmt.Sprintf(`{"sceneId":%q,"x":10,"y":10,"bright":1,"dim":101}`, scene),
		fmt.Sprintf(`{"sceneId":%q,"x":-1,"y":10,"bright":1,"dim":2}`, scene),
	} {
		id := fmt.Sprintf("c-%d", 20+i)
		gm.send("light.create", id, data)
		gm.wantErr(id, protocol.CodeBadRequest)
	}
	gm.send("token.update", "c-30", fmt.Sprintf(`{"tokenId":%q,"darkvision":-1}`, anna))
	gm.wantErr("c-30", protocol.CodeBadRequest)
}
