package character

import (
	"context"
	"encoding/json"
	"fmt"
	"io"
	"log/slog"
	"net/http"
	"net/http/httptest"
	"path/filepath"
	"strings"
	"sync"
	"testing"
	"time"

	"github.com/coder/websocket"

	"github.com/balfag/ttrpg-core/internal/auth"
	"github.com/balfag/ttrpg-core/internal/chat"
	"github.com/balfag/ttrpg-core/internal/game"
	"github.com/balfag/ttrpg-core/internal/store"
	"github.com/balfag/ttrpg-core/internal/ws"
	"github.com/balfag/ttrpg-core/internal/ws/protocol"
)

type identity struct {
	acc      auth.Account
	sess     auth.Session
	playerID string
}

// fixture is a hub with the character and chat handlers, a started game of a
// campaign with a game system, a GM and two players.
type fixture struct {
	t     *testing.T
	chars *Service
	srv   *httptest.Server
	camp  game.Campaign
	gm    identity
	anna  identity
	boris identity

	mu  sync.Mutex
	who identity
}

func newFixture(t *testing.T) *fixture {
	t.Helper()
	ctx := context.Background()
	st, err := store.Open(ctx, filepath.Join(t.TempDir(), "test.db"))
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = st.Close() })
	authSvc, err := auth.NewService(st.DB(), auth.Options{})
	if err != nil {
		t.Fatal(err)
	}
	gameSvc := game.NewService(st.DB(), game.Options{})
	f := &fixture{t: t, chars: NewService(st.DB(), Options{})}
	hub := ws.NewHub(gameSvc, slog.New(slog.NewTextHandler(io.Discard, nil)), ws.Options{
		IdleTimeout: 30 * time.Second, RatePerSec: 1000, RateBurst: 1000,
	})
	chatSvc := chat.NewService(st.DB(), chat.Options{})
	Register(hub, f.chars, chatSvc)

	setup, err := authSvc.IssueSetupToken()
	if err != nil {
		t.Fatal(err)
	}
	gmAcc, err := authSvc.CreateGM(ctx, setup, "master", "master-password")
	if err != nil {
		t.Fatal(err)
	}
	_, gmSess, err := authSvc.CreateSession(ctx, gmAcc.ID, time.Hour)
	if err != nil {
		t.Fatal(err)
	}
	f.camp, err = gameSvc.CreateCampaign(ctx, "Strahd")
	if err != nil {
		t.Fatal(err)
	}
	if err := f.chars.SetCampaignSystem(ctx, f.camp.ID, "example"); err != nil {
		t.Fatal(err)
	}
	gs, _, err := gameSvc.StartGameSession(ctx, f.camp.ID, gmAcc)
	if err != nil {
		t.Fatal(err)
	}
	gmPlayer, err := gameSvc.PlayerForAccount(ctx, f.camp.ID, gmAcc.ID)
	if err != nil {
		t.Fatal(err)
	}
	f.gm = identity{acc: gmAcc, sess: gmSess, playerID: gmPlayer.ID}
	addPlayer := func(login, name string) identity {
		acc, p, err := gameSvc.RegisterPlayer(ctx, gs, login, "player-password", name)
		if err != nil {
			t.Fatal(err)
		}
		token, _, err := authSvc.CreatePlayerSession(ctx, acc.ID, gs.ID)
		if err != nil {
			t.Fatal(err)
		}
		acc, sess, err := authSvc.ResolveSession(ctx, token)
		if err != nil {
			t.Fatal(err)
		}
		return identity{acc: acc, sess: sess, playerID: p.ID}
	}
	f.anna = addPlayer("anna", "Anna")
	f.boris = addPlayer("boris", "Boris")

	f.srv = httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		f.mu.Lock()
		who := f.who
		f.mu.Unlock()
		hub.Serve(w, r, who.acc, who.sess)
	}))
	t.Cleanup(f.srv.Close)
	return f
}

// conn is a test connection that skips presence and ping traffic.
type conn struct {
	t *testing.T
	c *websocket.Conn
}

func (f *fixture) join(who identity) (*conn, protocol.Snapshot) {
	f.t.Helper()
	f.mu.Lock()
	f.who = who
	f.mu.Unlock()
	ctx, cancel := context.WithTimeout(context.Background(), 2*time.Second)
	defer cancel()
	c, resp, err := websocket.Dial(ctx, "ws"+strings.TrimPrefix(f.srv.URL, "http"), nil)
	if err != nil {
		f.t.Fatalf("dial: %v", err)
	}
	if resp.Body != nil {
		_ = resp.Body.Close()
	}
	c.SetReadLimit(1 << 20)
	f.t.Cleanup(func() { _ = c.CloseNow() })
	cn := &conn{t: f.t, c: c}
	cn.send(`{"t":"sync.hello","d":{}}`)
	env := cn.next()
	var snap protocol.Snapshot
	if env.T != protocol.TypeSnapshot || json.Unmarshal(env.D, &snap) != nil {
		f.t.Fatalf("got %+v, want sync.snapshot", env)
	}
	return cn, snap
}

func (c *conn) send(msg string) {
	c.t.Helper()
	ctx, cancel := context.WithTimeout(context.Background(), 2*time.Second)
	defer cancel()
	if err := c.c.Write(ctx, websocket.MessageText, []byte(msg)); err != nil {
		c.t.Fatal(err)
	}
}

func (c *conn) command(typ, id, data string) {
	c.t.Helper()
	c.send(fmt.Sprintf(`{"t":%q,"id":%q,"d":%s}`, typ, id, data))
}

// next returns the next message other than presence and sync.noop.
func (c *conn) next() protocol.Envelope {
	c.t.Helper()
	for {
		ctx, cancel := context.WithTimeout(context.Background(), 2*time.Second)
		_, data, err := c.c.Read(ctx)
		cancel()
		if err != nil {
			c.t.Fatalf("read: %v", err)
		}
		var env protocol.Envelope
		if err := json.Unmarshal(data, &env); err != nil {
			c.t.Fatalf("bad envelope %q: %v", data, err)
		}
		if env.T != protocol.TypePresence && env.T != protocol.TypeNoop {
			return env
		}
	}
}

// expect reads the next message, checks its type and decodes its data.
func (c *conn) expect(t string, into any) protocol.Envelope {
	c.t.Helper()
	env := c.next()
	if env.T != t {
		c.t.Fatalf("got %s %s, want %s", env.T, env.D, t)
	}
	if into != nil {
		if err := json.Unmarshal(env.D, into); err != nil {
			c.t.Fatalf("decode %s: %v", env.D, err)
		}
	}
	return env
}

func (c *conn) wantError(re, code string) {
	c.t.Helper()
	var d protocol.ErrorData
	env := c.expect(protocol.TypeError, &d)
	if env.Re != re || d.Code != code {
		c.t.Fatalf("got error %s for %s, want %s for %s", d.Code, env.Re, code, re)
	}
}

func TestPlayerCharacterThroughTheGMRules(t *testing.T) {
	f := newFixture(t)
	gm, _ := f.join(f.gm)
	anna, snap := f.join(f.anna)
	boris, _ := f.join(f.boris)
	if snap.Game == nil || len(snap.Game.Characters) != 0 || snap.Game.Sheet != nil {
		t.Fatalf("anna's first snapshot = %+v", snap.Game)
	}

	// Without the GM's rules a player cannot act yet, but can make a character.
	anna.command(protocol.TypeCharacterCreate, "c1", `{"name":"Ия","values":{"body":3}}`)
	var created protocol.Character
	anna.expect(protocol.TypeCharacterChanged, &created)
	anna.expect(protocol.TypeAck, nil)
	if created.OwnerPlayerID == nil || *created.OwnerPlayerID != f.anna.playerID || created.SystemID != "example" {
		t.Fatalf("created = %+v", created)
	}
	var seen protocol.Character
	gm.expect(protocol.TypeCharacterChanged, &seen)
	if seen.ID != created.ID {
		t.Fatalf("the GM saw %+v", seen)
	}
	anna.command(protocol.TypeCharacterAction, "a0", `{"id":"`+created.ID+`","actionId":"attack"}`)
	anna.wantError("a0", protocol.CodeUnavailable)

	// Boris cannot see or touch Anna's character.
	boris.command(protocol.TypeCharacterUpdate, "b1", `{"id":"`+created.ID+`","name":"x","values":{}}`)
	boris.wantError("b1", protocol.CodeNotFound)
	boris.command(protocol.TypeRulesHost, "b2", `{"systemId":"example","sheet":{}}`)
	boris.wantError("b2", protocol.CodeForbidden)

	// The GM's client comes up as the rules host: everyone gets the sheet.
	gm.command(protocol.TypeRulesHost, "h1", `{"systemId":"example","sheet":{"id":"example","field":[]}}`)
	for _, c := range []*conn{gm, anna, boris} {
		var sheet protocol.RulesSheet
		c.expect(protocol.TypeRulesSheet, &sheet)
		if sheet.SystemID != "example" {
			t.Fatalf("sheet = %+v", sheet)
		}
	}
	gm.expect(protocol.TypeAck, nil)

	// Anna edits; the GM computes the derived fields; Anna sees them.
	anna.command(protocol.TypeCharacterUpdate, "u1", `{"id":"`+created.ID+`","name":"Ия","values":{"body":5}}`)
	var edited protocol.Character
	anna.expect(protocol.TypeCharacterChanged, &edited)
	anna.expect(protocol.TypeAck, nil)
	gm.expect(protocol.TypeCharacterChanged, &edited)
	gm.command(protocol.TypeCharacterComputed, "k0", fmt.Sprintf(`{"id":%q,"updatedAt":%d,"computed":{"hp":1}}`, created.ID, edited.UpdatedAt-1))
	gm.expect(protocol.TypeAck, nil) // stale: nothing stored, nothing sent
	gm.command(protocol.TypeCharacterComputed, "k1", fmt.Sprintf(`{"id":%q,"updatedAt":%d,"computed":{"hp":10}}`, created.ID, edited.UpdatedAt))
	var computed protocol.Character
	gm.expect(protocol.TypeCharacterChanged, &computed)
	gm.expect(protocol.TypeAck, nil)
	anna.expect(protocol.TypeCharacterChanged, &computed)
	if string(computed.Computed) != `{"hp":10}` || string(computed.Values) != `{"body":5}` {
		t.Fatalf("computed = %s %s", computed.Values, computed.Computed)
	}

	// Anna acts: the GM's client runs it and the chat shows it as Anna's.
	anna.command(protocol.TypeCharacterAction, "a1", `{"id":"`+created.ID+`","actionId":"attack"}`)
	var ack protocol.CharacterActionAck
	anna.expect(protocol.TypeAck, &ack)
	var run protocol.RulesRun
	gm.expect(protocol.TypeRulesRun, &run)
	if run.RequestID != ack.RequestID || run.PlayerID != f.anna.playerID || run.ActionID != "attack" || string(run.Character.Values) != `{"body":5}` {
		t.Fatalf("run = %+v", run)
	}
	// Anna changes a field while the GM's client runs the action: it stays.
	anna.command(protocol.TypeCharacterUpdate, "u2", `{"id":"`+created.ID+`","name":"Ия","values":{"body":5,"mind":3}}`)
	anna.expect(protocol.TypeCharacterChanged, nil)
	anna.expect(protocol.TypeAck, nil)
	gm.expect(protocol.TypeCharacterChanged, nil)
	gm.command(protocol.TypeRulesResult, "r1", `{"requestId":"`+run.RequestID+`","label":"Удар","lines":["Ия бьёт"],
		"rolls":[{"expr":"1d20","total":14,"dice":[{"sides":20,"value":14,"kept":true}]}],"values":{"body":4}}`)
	for _, c := range []*conn{gm, anna} {
		var ch protocol.Character
		c.expect(protocol.TypeCharacterChanged, &ch)
		if string(ch.Values) != `{"body":4,"mind":3}` {
			t.Fatalf("after the action: %s", ch.Values)
		}
	}
	for _, c := range []*conn{gm, anna, boris} {
		var m protocol.ChatMessage
		c.expect(protocol.TypeChatMessage, &m)
		if m.Action == nil || m.Action.Character != "Ия" || m.AuthorPlayerID == nil || *m.AuthorPlayerID != f.anna.playerID {
			t.Fatalf("chat = %+v", m)
		}
	}
	gm.expect(protocol.TypeAck, nil)

	// A second answer to the same run is ignored; a failed run tells Anna.
	gm.command(protocol.TypeRulesResult, "r2", `{"requestId":"`+run.RequestID+`","label":"x","lines":[],"rolls":[]}`)
	gm.expect(protocol.TypeAck, nil)
	anna.command(protocol.TypeCharacterAction, "a2", `{"id":"`+created.ID+`","actionId":"nope"}`)
	anna.expect(protocol.TypeAck, &ack)
	gm.expect(protocol.TypeRulesRun, &run)
	gm.command(protocol.TypeRulesResult, "r3", `{"requestId":"`+run.RequestID+`","label":"","lines":[],"rolls":[],"error":"no action nope"}`)
	var failed protocol.RulesFailed
	anna.expect(protocol.TypeRulesFailed, &failed)
	if failed.RequestID != ack.RequestID || failed.Message != "no action nope" {
		t.Fatalf("failed = %+v", failed)
	}
	gm.expect(protocol.TypeAck, nil)

	// An initiative roll goes to the GM's client with the combatant and comes
	// back to no chat and no sheet: the GM's client sets it on the tracker.
	anna.command(protocol.TypeCharacterAction, "i0", `{"id":"`+created.ID+`","combatantId":"cb-1"}`)
	anna.wantError("i0", protocol.CodeNotFound) // no such combatant yet
	db := f.chars.db
	for _, q := range []string{
		`INSERT INTO scene (id, campaign_id, name, sort, width, height, grid, created_at, updated_at)
		 VALUES ('sc-1', '` + f.camp.ID + `', 'Подвал', 0, 700, 700, '{}', 1, 1)`,
		`INSERT INTO token (id, scene_id, layer, x, y, w, h, rotation, z, name, name_visibility, hidden, locked, owners, bars, conditions, character_id, created_at, updated_at)
		 VALUES ('tk-1', 'sc-1', 'tokens', 35, 35, 1, 1, 0, 0, 'Ия', 'all', 0, 0, '[]', '[]', '[]', '` + created.ID + `', 1, 1),
		        ('tk-2', 'sc-1', 'tokens', 105, 35, 1, 1, 0, 1, 'Гоблин', 'all', 0, 0, '[]', '[]', '[]', NULL, 1, 1)`,
		`INSERT INTO combat (scene_id, round, created_at) VALUES ('sc-1', 1, 1)`,
		`INSERT INTO combatant (id, scene_id, token_id, added_seq, hidden) VALUES ('cb-1', 'sc-1', 'tk-1', 1, 0), ('cb-2', 'sc-1', 'tk-2', 2, 0)`,
	} {
		if _, err := db.Exec(q); err != nil {
			t.Fatal(err)
		}
	}
	time.Sleep(time.Second) // character.action allows 5 a second
	anna.command(protocol.TypeCharacterAction, "i3", `{"id":"`+created.ID+`","combatantId":"cb-2"}`)
	anna.wantError("i3", protocol.CodeNotFound) // the goblin is not her character
	anna.command(protocol.TypeCharacterAction, "i1", `{"id":"`+created.ID+`","actionId":"attack","combatantId":"cb-1"}`)
	anna.expect(protocol.TypeAck, &ack)
	gm.expect(protocol.TypeRulesRun, &run)
	if run.CombatantID != "cb-1" || run.ActionID != "" || run.RequestID != ack.RequestID {
		t.Fatalf("initiative run = %+v", run)
	}
	gm.command(protocol.TypeRulesResult, "r4", `{"requestId":"`+run.RequestID+`","label":"","lines":["x"],"rolls":[],"values":{"body":1}}`)
	gm.expect(protocol.TypeAck, nil)
	anna.command(protocol.TypeCharacterAction, "i2", `{"id":"`+created.ID+`","combatantId":"`+strings.Repeat("x", 65)+`"}`)
	anna.wantError("i2", protocol.CodeBadRequest)

	// A reconnecting player gets their characters and the sheet back.
	_, snap = f.join(f.anna)
	if len(snap.Game.Characters) != 1 || snap.Game.Sheet == nil || string(snap.Game.Characters[0].Computed) != `{"hp":10}` {
		t.Fatalf("anna's snapshot = %+v", snap.Game)
	}
	_, snap = f.join(f.boris)
	if len(snap.Game.Characters) != 0 {
		t.Fatalf("boris sees %+v", snap.Game.Characters)
	}

	// Anna deletes her character.
	anna.command(protocol.TypeCharacterDelete, "d1", `{"id":"`+created.ID+`"}`)
	anna.expect(protocol.TypeCharacterRemoved, nil)
	anna.expect(protocol.TypeAck, nil)
	gm.expect(protocol.TypeCharacterRemoved, nil)
}

func TestOwnerChangeMovesTheCharacter(t *testing.T) {
	f := newFixture(t)
	ctx := context.Background()
	c, err := f.chars.Create(ctx, f.camp.ID, "example", f.anna.playerID, "Ия", nil)
	if err != nil {
		t.Fatal(err)
	}
	if _, err := f.chars.SetOwner(ctx, c.ID, "not-a-player"); err == nil {
		t.Error("a stranger became the owner")
	}
	moved, err := f.chars.SetOwner(ctx, c.ID, f.boris.playerID)
	if err != nil || moved.OwnerPlayerID != f.boris.playerID {
		t.Fatalf("set owner: %+v %v", moved, err)
	}
	r := Changed(moved, f.anna.playerID)
	if typ, _, ok := r(ws.Viewer{PlayerID: f.anna.playerID}); !ok || typ != protocol.TypeCharacterRemoved {
		t.Errorf("the previous owner gets %q %v", typ, ok)
	}
	if typ, _, ok := r(ws.Viewer{PlayerID: f.boris.playerID}); !ok || typ != protocol.TypeCharacterChanged {
		t.Errorf("the new owner gets %q %v", typ, ok)
	}
	if _, _, ok := r(ws.Viewer{PlayerID: "someone"}); ok {
		t.Error("another player sees the character")
	}
	if list, err := f.chars.ListOwned(ctx, f.camp.ID, f.boris.playerID); err != nil || len(list) != 1 {
		t.Errorf("boris owns %d, %v", len(list), err)
	}
}
