package httpapi

import (
	"encoding/json"
	"net/http"
	"testing"

	"github.com/balfag/ttrpg-core/internal/ws/protocol"
)

func TestCharactersAndActions(t *testing.T) {
	f := newAPIFixture(t)
	gm := withCookie(sessionCookie(t, f.createGM()))

	rec := f.do(http.MethodPost, "/api/campaigns", `{"name":"Кампания"}`, gm)
	if rec.Code != http.StatusCreated {
		t.Fatalf("create campaign: %d %s", rec.Code, rec.Body)
	}
	var camp struct {
		ID       string  `json:"id"`
		SystemID *string `json:"systemId"`
	}
	_ = json.Unmarshal(rec.Body.Bytes(), &camp)
	if camp.SystemID != nil {
		t.Fatalf("a new campaign has system %q", *camp.SystemID)
	}

	rec = f.do(http.MethodPut, "/api/campaigns/"+camp.ID+"/system", `{"systemId":"example"}`, gm)
	_ = json.Unmarshal(rec.Body.Bytes(), &camp)
	if rec.Code != http.StatusOK || camp.SystemID == nil || *camp.SystemID != "example" {
		t.Fatalf("set system: %d %s", rec.Code, rec.Body)
	}
	if rec := f.do(http.MethodPut, "/api/campaigns/"+camp.ID+"/system", `{"systemId":"Bad Id"}`, gm); rec.Code != http.StatusBadRequest {
		t.Errorf("bad system id: %d", rec.Code)
	}

	base := "/api/campaigns/" + camp.ID + "/characters"
	rec = f.do(http.MethodPost, base, `{"systemId":"example","name":" Ия ","values":{"body":3,"name":"Ия","shield":true}}`, gm)
	if rec.Code != http.StatusCreated {
		t.Fatalf("create character: %d %s", rec.Code, rec.Body)
	}
	var ch characterJSON
	_ = json.Unmarshal(rec.Body.Bytes(), &ch)
	if ch.Name != "Ия" || ch.SystemID != "example" {
		t.Errorf("character = %+v", ch)
	}
	for _, body := range []string{
		`{"systemId":"example","name":"","values":{}}`,
		`{"systemId":"example","name":"x","values":[1]}`,
		`{"systemId":"example","name":"x","values":{"a":{"b":1}}}`,
		`{"systemId":"../x","name":"x","values":{}}`,
	} {
		if rec := f.do(http.MethodPost, base, body, gm); rec.Code != http.StatusBadRequest {
			t.Errorf("%s: %d", body, rec.Code)
		}
	}

	rec = f.do(http.MethodPut, "/api/characters/"+ch.ID, `{"name":"Ия","values":{"body":5}}`, gm)
	if rec.Code != http.StatusOK || !json.Valid(rec.Body.Bytes()) {
		t.Fatalf("update: %d %s", rec.Code, rec.Body)
	}
	rec = f.do(http.MethodGet, base, "", gm)
	var list []characterJSON
	_ = json.Unmarshal(rec.Body.Bytes(), &list)
	if len(list) != 1 || string(list[0].Values) != `{"body":5}` {
		t.Fatalf("list = %s", rec.Body)
	}
	if list[0].OwnerPlayerID != nil || string(list[0].Computed) != `{}` {
		t.Errorf("a GM's character = %s", rec.Body)
	}
	if rec := f.do(http.MethodPut, "/api/characters/"+ch.ID+"/owner", `{"playerId":"nobody"}`, gm); rec.Code != http.StatusBadRequest {
		t.Errorf("owner not in the campaign: %d", rec.Code)
	}
	if rec := f.do(http.MethodPut, "/api/characters/"+ch.ID+"/owner", `{"playerId":""}`, gm); rec.Code != http.StatusOK {
		t.Errorf("owner back to the GM: %d %s", rec.Code, rec.Body)
	}
	if rec := f.do(http.MethodPut, "/api/characters/missing/owner", `{"playerId":""}`, gm); rec.Code != http.StatusNotFound {
		t.Errorf("owner of a missing character: %d", rec.Code)
	}

	action := protocol.ChatAction{
		SystemID: "example", ActionID: "attack", Label: "Удар", Character: "Ия",
		Lines: []string{"Ия бьёт: попадание 14"},
		Rolls: []protocol.ChatActionRoll{{Expr: "1d20+4", Total: 14, Dice: []protocol.ChatActionDie{{Sides: 20, Value: 10, Kept: true}}}},
	}
	rec = f.do(http.MethodPost, "/api/campaigns/"+camp.ID+"/actions", jsonBody(t, action), gm)
	if rec.Code != http.StatusCreated {
		t.Fatalf("post action: %d %s", rec.Code, rec.Body)
	}
	bad := action
	bad.Rolls = []protocol.ChatActionRoll{{Expr: "1d6", Total: 9, Dice: []protocol.ChatActionDie{{Sides: 6, Value: 9, Kept: true}}}}
	if rec := f.do(http.MethodPost, "/api/campaigns/"+camp.ID+"/actions", jsonBody(t, bad), gm); rec.Code != http.StatusBadRequest {
		t.Errorf("impossible die: %d", rec.Code)
	}

	rec = f.do(http.MethodGet, "/api/campaigns/"+camp.ID+"/chat", "", gm)
	var msgs []protocol.ChatMessage
	_ = json.Unmarshal(rec.Body.Bytes(), &msgs)
	if len(msgs) != 1 || msgs[0].Kind != "action" || msgs[0].Action == nil || msgs[0].Action.Lines[0] != action.Lines[0] {
		t.Fatalf("chat = %s", rec.Body)
	}

	if rec := f.do(http.MethodDelete, "/api/characters/"+ch.ID, "", gm); rec.Code != http.StatusNoContent {
		t.Errorf("delete: %d", rec.Code)
	}
	if rec := f.do(http.MethodDelete, "/api/characters/"+ch.ID, "", gm); rec.Code != http.StatusNotFound {
		t.Errorf("delete again: %d", rec.Code)
	}
	if rec := f.do(http.MethodGet, base, ""); rec.Code != http.StatusUnauthorized {
		t.Errorf("without a session: %d", rec.Code)
	}
}
