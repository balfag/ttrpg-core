package protocol

import (
	"bytes"
	"encoding/json"
	"flag"
	"os"
	"testing"

	"github.com/balfag/ttrpg-core/internal/dice"
)

var update = flag.Bool("update", false, "rewrite golden files in testdata")

func mustNew(t *testing.T, typ string, d any) Envelope {
	t.Helper()
	env, err := New(typ, d)
	if err != nil {
		t.Fatal(err)
	}
	return env
}

func with(env Envelope, f func(*Envelope)) Envelope {
	f(&env)
	return env
}

func strPtr(s string) *string { return &s }

func intPtr(n int) *int { return &n }

func fp(f float64) *float64 { return &f }

func boolPtr(b bool) *bool { return &b }

func floatPtr(f float64) *float64 { return &f }

// examples are the reference messages of the protocol, one per file in
// testdata. The TypeScript side reads the same files.
func examples(t *testing.T) map[string]Envelope {
	t.Helper()
	newPlayer := PlayerInfo{ID: "01J00000000000000000000PL3", DisplayName: "Борис", Color: "#43a047", Role: "player", Online: true}
	errReply, err := ErrorReply("c-9", CodeBadRequest, "unknown message type")
	if err != nil {
		t.Fatal(err)
	}
	grid := Grid{Type: "square", SizePx: 70, UnitFt: 5, OffsetX: 0, OffsetY: 0, Color: "#9aa8b3", Visible: true}
	hexGrid := Grid{Type: "hexPointy", SizePx: 80, UnitFt: 5, OffsetX: 12.5, OffsetY: 0, Color: "#c9a34e", Visible: false}
	tavern := SceneView{
		ID: "01J00000000000000000000SC1", Name: "Таверна", Width: 3000, Height: 2000, Grid: grid,
		Background: &AssetRef{AssetID: "01J00000000000000000000AS1", URL: "/assets/01J00000000000000000000AS1"},
		Fog:        Fog{Enabled: false, Ops: []FogOp{}},
		Tokens:     []Token{},
		Drawings:   []Drawing{},
		Walls:      []Wall{},
		Lights:     []Light{},
	}
	goblinImage := &AssetRef{AssetID: "01J00000000000000000000AS2", URL: "/assets/01J00000000000000000000AS2"}
	goblin := Token{
		ID: "01J00000000000000000000TK1", SceneID: "01J00000000000000000000SC2", Layer: "tokens",
		X: 350, Y: 210.5, W: 1, H: 1, Rotation: 90, Z: 3,
		Name: "Гоблин", NameVisibility: "gm", Image: goblinImage,
		Hidden: false, Locked: false,
		Owners: []string{"01J00000000000000000000PL2"},
		Bars: []TokenBar{
			{Key: "hp", Value: 7, Max: 7, Visibility: "owners"},
			{Key: "ac", Value: 15, Max: 15, Visibility: "all"},
			{Key: "secret", Value: 1, Max: 3, Visibility: "gm"},
		},
		Conditions: []string{"prone"},
		Light:      Glow{Bright: 4, Dim: 8},
		Darkvision: 12,
	}
	goblinForPlayer := goblin
	goblinForPlayer.Name = ""
	goblinForPlayer.Bars = []TokenBar{{Key: "ac", Value: 15, Max: 15, Visibility: "all"}}
	cryptOps := []FogOp{
		{Op: "reveal", Shape: Shape{Type: ShapeRect, X: 0, Y: 0, W: 1400, H: 1050}},
		{Op: "hide", Shape: Shape{Type: ShapePolygon, Points: [][2]float64{{300, 200}, {700, 200}, {500, 600.5}}}},
	}
	ring := Drawing{
		ID: "01J00000000000000000000DR1", SceneID: "01J00000000000000000000SC2", Kind: "template",
		Data:  json.RawMessage(`{"shape":"cone","x":350,"y":210.5,"size":15,"direction":45}`),
		Color: "#e53935", AuthorPlayerID: "01J00000000000000000000PL2", Layer: "play",
	}
	label := Drawing{
		ID: "01J00000000000000000000DR2", SceneID: "01J00000000000000000000SC2", Kind: "text",
		Data:  json.RawMessage(`{"x":120,"y":80,"text":"Ловушка","size":24}`),
		Color: "#c9a34e", AuthorPlayerID: "01J00000000000000000000PL1", Layer: "gm",
	}
	brazier := Light{ID: "01J00000000000000000000LT1", SceneID: "01J00000000000000000000SC2", X: 700, Y: 350.5, Bright: 2, Dim: 4}
	door := Wall{ID: "01J00000000000000000000WL1", SceneID: "01J00000000000000000000SC2", C: [4]float64{140, 70, 210, 70}, Door: "closed"}
	crypt := SceneView{
		ID: "01J00000000000000000000SC2", Name: "Склеп", Width: 2800, Height: 2100, Grid: hexGrid,
		Background: nil,
		Fog:        Fog{Enabled: true, Ops: cryptOps},
		Tokens:     []Token{goblin},
		Drawings:   []Drawing{ring, label},
		Walls:      []Wall{door},
		Lights:     []Light{brazier},
	}
	tavernForPlayer := tavern
	tavernForPlayer.Tokens = []Token{goblinForPlayer}
	cryptForPlayer := crypt
	cryptForPlayer.Tokens = []Token{goblinForPlayer}

	anna, boris := "01J00000000000000000000PL2", "01J00000000000000000000PL3"
	chatText := ChatMessage{
		ID: "01J00000000000000000000CM1", CreatedAt: 1760530100000, AuthorPlayerID: &anna,
		Kind: "text", Visibility: "public", Text: "Иду к двери",
	}
	chatPrivate := ChatMessage{
		ID: "01J00000000000000000000CM2", CreatedAt: 1760530200000, AuthorPlayerID: &anna,
		Kind: "text", Visibility: "private", To: []string{boris}, Text: "Давай обойдём сзади",
	}
	rollResult := dice.Result{
		Formula: "2d20kh1+5", Total: 19,
		Terms: []dice.TermResult{
			{Sign: 1, Value: 14, Dice: &dice.DiceGroup{Count: 2, Sides: 20, Dice: []dice.Die{{Value: 14}, {Value: 6, Dropped: true}}}},
			{Sign: 1, Value: 5},
		},
	}
	chatRoll := ChatMessage{
		ID: "01J00000000000000000000CM3", CreatedAt: 1760530300000, AuthorPlayerID: &anna,
		Kind: "roll", Visibility: "public", Roll: &ChatRoll{Formula: "2d20kh1+5", Label: "Восприятие", Result: &rollResult},
	}
	chatBlindAuthor := ChatMessage{
		ID: "01J00000000000000000000CM4", CreatedAt: 1760530400000, AuthorPlayerID: &anna,
		Kind: "roll", Visibility: "blind", Roll: &ChatRoll{Formula: "2d20kh1+5", Label: "Скрытность"},
	}

	handoutContent := json.RawMessage(`{"type":"doc","content":[{"type":"paragraph","content":[{"type":"text","text":"Карта подземелья"}]},{"type":"image","attrs":{"assetId":"01J00000000000000000000AS1","alt":""}}]}`)
	chatHandout := ChatMessage{
		ID: "01J00000000000000000000CM5", CreatedAt: 1760530500000, AuthorPlayerID: &anna,
		Kind: "handout", Visibility: "private", To: []string{boris},
		Handout: &ChatHandout{Title: "Старая карта", Content: handoutContent},
	}

	gobCombatant := "01J00000000000000000000CB1"
	secretCombatant := "01J00000000000000000000CB2"
	combatGM := Combat{
		SceneID: crypt.ID, Round: 2, TurnCombatantID: &secretCombatant,
		Combatants: []Combatant{
			{ID: gobCombatant, TokenID: goblin.ID, Name: "Гоблин", Initiative: intPtr(17), Hidden: false},
			{ID: secretCombatant, TokenID: "01J00000000000000000000TK2", Name: "Тень", Initiative: intPtr(12), Hidden: true},
			{ID: "01J00000000000000000000CB3", TokenID: "01J00000000000000000000TK3", Name: "", Initiative: nil, Hidden: false},
		},
	}
	combatPlayer := Combat{
		SceneID: crypt.ID, Round: 2, TurnCombatantID: nil,
		Combatants: []Combatant{combatGM.Combatants[0], combatGM.Combatants[2]},
	}

	return map[string]Envelope{
		"hello_command": with(mustNew(t, TypeHello, Hello{GameSessionID: "01J00000000000000000000GS1", LastSeq: 17}),
			func(e *Envelope) { e.ID = "c-1" }),
		"hello_empty_command": with(mustNew(t, TypeHello, Hello{}),
			func(e *Envelope) { e.ID = "c-1" }),
		"hello_ack_resumed": with(mustNew(t, TypeAck, HelloAck{Resumed: true}),
			func(e *Envelope) { e.Re = "c-1" }),
		"hello_ack_fresh": with(mustNew(t, TypeAck, HelloAck{Resumed: false}),
			func(e *Envelope) { e.Re = "c-1" }),
		"snapshot_player": mustNew(t, TypeSnapshot, Snapshot{
			Seq: 17,
			Me:  SnapshotMe{AccountID: "01J00000000000000000000AC1", IsGM: false, PlayerID: strPtr("01J00000000000000000000PL2")},
			Game: &SnapshotGame{
				GameSessionID: "01J00000000000000000000GS1",
				StartedAt:     1760530000000,
				Campaign:      CampaignRef{ID: "01J00000000000000000000CA1", Name: "Проклятие Страда"},
				Players: []PlayerInfo{
					{ID: "01J00000000000000000000PL1", DisplayName: "master", Color: "#e53935", Role: "gm", Online: true},
					{ID: "01J00000000000000000000PL2", DisplayName: "Анна", Color: "#1e88e5", Role: "player", Online: true},
				},
				SnapshotTable: SnapshotTable{ActiveSceneID: strPtr(tavern.ID), Scenes: []SceneListItem{}, Scene: &tavernForPlayer, Chat: []ChatMessage{chatText, chatRoll}, Combat: &combatPlayer},
			},
		}),
		"snapshot_gm_scenes": mustNew(t, TypeSnapshot, Snapshot{
			Seq: 23,
			Me:  SnapshotMe{AccountID: "01J00000000000000000000AC0", IsGM: true, PlayerID: strPtr("01J00000000000000000000PL1")},
			Game: &SnapshotGame{
				GameSessionID: "01J00000000000000000000GS1",
				StartedAt:     1760530000000,
				Campaign:      CampaignRef{ID: "01J00000000000000000000CA1", Name: "Проклятие Страда"},
				Players: []PlayerInfo{
					{ID: "01J00000000000000000000PL1", DisplayName: "master", Color: "#e53935", Role: "gm", Online: true},
				},
				SnapshotTable: SnapshotTable{
					ActiveSceneID: strPtr(crypt.ID),
					Scenes:        []SceneListItem{{ID: tavern.ID, Name: tavern.Name, Sort: 0}, {ID: crypt.ID, Name: crypt.Name, Sort: 1}},
					Scene:         &crypt,
					Chat:          []ChatMessage{},
					Combat:        nil,
				},
			},
		}),
		"scene_create_command": with(mustNew(t, TypeSceneCreate, SceneCreate{Name: "Таверна", Width: intPtr(3000), Height: intPtr(2000), Grid: &grid}),
			func(e *Envelope) { e.ID = "c-3" }),
		"scene_update_command": with(mustNew(t, TypeSceneUpdate, SceneUpdate{
			SceneID: tavern.ID, Name: strPtr("Таверна «Дракон»"), BackgroundAssetID: json.RawMessage("null"),
		}), func(e *Envelope) { e.ID = "c-4" }),
		"scenes_changed": with(mustNew(t, TypeScenesChanged, ScenesChanged{
			Scenes: []SceneListItem{{ID: tavern.ID, Name: tavern.Name, Sort: 0}, {ID: crypt.ID, Name: crypt.Name, Sort: 1}},
		}), func(e *Envelope) { e.Seq = 20 }),
		"scene_changed":   with(mustNew(t, TypeSceneChanged, SceneChanged{Scene: tavern.Info()}), func(e *Envelope) { e.Seq = 21 }),
		"scene_activated": with(mustNew(t, TypeSceneActivated, SceneActivated{Scene: cryptForPlayer}), func(e *Envelope) { e.Seq = 22 }),
		"scene_view_ack":  with(mustNew(t, TypeAck, SceneViewAck{Scene: tavern}), func(e *Envelope) { e.Re = "c-5" }),
		"snapshot_gm_no_game": mustNew(t, TypeSnapshot, Snapshot{
			Seq:  0,
			Me:   SnapshotMe{AccountID: "01J00000000000000000000AC0", IsGM: true, PlayerID: nil},
			Game: nil,
		}),
		"presence_offline": with(mustNew(t, TypePresence, Presence{PlayerID: "01J00000000000000000000PL2", Online: false}),
			func(e *Envelope) { e.Seq = 18 }),
		"presence_new_player": with(mustNew(t, TypePresence, Presence{PlayerID: "01J00000000000000000000PL3", Online: true, Player: &newPlayer}),
			func(e *Envelope) { e.Seq = 19 }),
		"token_create_command": with(mustNew(t, TypeTokenCreate, TokenCreate{
			SceneID: crypt.ID,
			TokenFields: TokenFields{
				X: fp(350), Y: fp(210.5), Name: strPtr("Гоблин"), NameVisibility: strPtr("gm"),
				ImageAssetID: json.RawMessage(`"01J00000000000000000000AS2"`),
				Owners:       []string{"01J00000000000000000000PL2"},
				Bars:         []TokenBar{{Key: "hp", Value: 7, Max: 7, Visibility: "owners"}},
			},
		}), func(e *Envelope) { e.ID = "c-6" }),
		"token_update_command": with(mustNew(t, TypeTokenUpdate, TokenUpdate{
			TokenID: goblin.ID,
			TokenFields: TokenFields{
				Hidden: boolPtr(true), ImageAssetID: json.RawMessage("null"), Owners: []string{},
			},
		}), func(e *Envelope) { e.ID = "c-7" }),
		"token_move_command": with(mustNew(t, TypeTokenMove, TokenMove{TokenID: goblin.ID, X: 420, Y: 260}),
			func(e *Envelope) { e.ID = "c-8" }),
		"token_drag_command": mustNew(t, TypeTokenDrag, TokenMove{TokenID: goblin.ID, X: 400.5, Y: 250}),
		"token_changed":      with(mustNew(t, TypeTokenChanged, TokenChanged{Token: goblin}), func(e *Envelope) { e.Seq = 24 }),
		"token_changed_player": with(mustNew(t, TypeTokenChanged, TokenChanged{Token: goblinForPlayer}),
			func(e *Envelope) { e.Seq = 24 }),
		"token_removed": with(mustNew(t, TypeTokenRemoved, TokenRef{TokenID: goblin.ID}), func(e *Envelope) { e.Seq = 25 }),
		"token_changed_sight": with(mustNew(t, TypeTokenChanged, TokenChanged{Token: goblinForPlayer, Tokens: &[]Token{goblinForPlayer}}),
			func(e *Envelope) { e.Seq = 24 }),
		"token_removed_sight": with(mustNew(t, TypeTokenRemoved, TokenRemoved{TokenID: goblin.ID, Tokens: &[]Token{}}),
			func(e *Envelope) { e.Seq = 25 }),
		"fog_set_vision_command": with(mustNew(t, TypeFogSet, FogSet{SceneID: crypt.ID, Enabled: true, Vision: boolPtr(true), Explored: boolPtr(true)}),
			func(e *Envelope) { e.ID = "c-34" }),
		"fog_forget_command": with(mustNew(t, TypeFogForget, SceneRef{SceneID: crypt.ID}), func(e *Envelope) { e.ID = "c-35" }),
		"fog_changed_vision": with(mustNew(t, TypeFogChanged, FogChanged{
			SceneID: crypt.ID, Fog: Fog{Enabled: true, Vision: true, Explored: true, Epoch: 2}, Tokens: []Token{goblinForPlayer},
		}), func(e *Envelope) { e.Seq = 26 }),
		"token_dragging": mustNew(t, TypeTokenDragging, TokenMove{TokenID: goblin.ID, X: 400.5, Y: 250}),
		"fog_set_command": with(mustNew(t, TypeFogSet, FogSet{SceneID: crypt.ID, Enabled: true}),
			func(e *Envelope) { e.ID = "c-9" }),
		"fog_reveal_rect_command": with(mustNew(t, TypeFogReveal, FogShape{SceneID: crypt.ID, Shape: cryptOps[0].Shape}),
			func(e *Envelope) { e.ID = "c-10" }),
		"fog_hide_polygon_command": with(mustNew(t, TypeFogHide, FogShape{SceneID: crypt.ID, Shape: cryptOps[1].Shape}),
			func(e *Envelope) { e.ID = "c-11" }),
		"fog_reveal_circle_command": with(mustNew(t, TypeFogReveal, FogShape{
			SceneID: crypt.ID, Shape: Shape{Type: ShapeCircle, X: 500, Y: 400.5, R: 120},
		}), func(e *Envelope) { e.ID = "c-12" }),
		"fog_changed_gm": with(mustNew(t, TypeFogChanged, FogChanged{SceneID: crypt.ID, Fog: crypt.Fog}),
			func(e *Envelope) { e.Seq = 26 }),
		"fog_changed_player": with(mustNew(t, TypeFogChanged, FogChanged{SceneID: crypt.ID, Fog: crypt.Fog, Tokens: []Token{goblinForPlayer}}),
			func(e *Envelope) { e.Seq = 26 }),
		"fog_changed_player_empty": with(mustNew(t, TypeFogChanged, FogChanged{SceneID: crypt.ID, Fog: crypt.Fog, Tokens: []Token{}}),
			func(e *Envelope) { e.Seq = 26 }),
		"chat_send_command": with(mustNew(t, TypeChatSend, ChatSend{Text: "Давай обойдём сзади", To: []string{boris}}),
			func(e *Envelope) { e.ID = "c-13" }),
		"roll_request_command": with(mustNew(t, TypeRollRequest, RollRequest{Formula: "2d20kh1+5", Visibility: "blind", Label: "Скрытность"}),
			func(e *Envelope) { e.ID = "c-14" }),
		"chat_history_command": with(mustNew(t, TypeChatHistory, ChatHistory{Before: chatRoll.ID, Limit: 20}),
			func(e *Envelope) { e.ID = "c-15" }),
		"chat_message_text":              with(mustNew(t, TypeChatMessage, chatText), func(e *Envelope) { e.Seq = 27 }),
		"chat_message_private":           with(mustNew(t, TypeChatMessage, chatPrivate), func(e *Envelope) { e.Seq = 28 }),
		"chat_message_roll":              with(mustNew(t, TypeChatMessage, chatRoll), func(e *Envelope) { e.Seq = 29 }),
		"chat_message_roll_blind_author": with(mustNew(t, TypeChatMessage, chatBlindAuthor), func(e *Envelope) { e.Seq = 30 }),
		"handout_show_command": with(mustNew(t, TypeHandoutShow, HandoutShow{Title: "Старая карта", Content: handoutContent, To: []string{boris}}),
			func(e *Envelope) { e.ID = "c-60" }),
		"chat_message_handout": with(mustNew(t, TypeChatMessage, chatHandout), func(e *Envelope) { e.Seq = 31 }),
		"chat_history_ack": with(mustNew(t, TypeAck, ChatHistoryAck{Messages: []ChatMessage{chatText, chatPrivate, chatRoll}}),
			func(e *Envelope) { e.Re = "c-15" }),
		"combat_start_command": with(mustNew(t, TypeCombatStart, SceneRef{SceneID: crypt.ID}),
			func(e *Envelope) { e.ID = "c-16" }),
		"combat_end_command": with(mustNew(t, TypeCombatEnd, SceneRef{SceneID: crypt.ID}),
			func(e *Envelope) { e.ID = "c-17" }),
		"combat_add_command": with(mustNew(t, TypeCombatAdd, CombatAdd{SceneID: crypt.ID, TokenIDs: []string{goblin.ID, "01J00000000000000000000TK2"}}),
			func(e *Envelope) { e.ID = "c-18" }),
		"combat_remove_command": with(mustNew(t, TypeCombatRemove, CombatantRef{CombatantID: gobCombatant}),
			func(e *Envelope) { e.ID = "c-19" }),
		"combat_set_initiative_command": with(mustNew(t, TypeCombatSetInitiative, CombatSetInitiative{CombatantID: gobCombatant, Value: intPtr(17)}),
			func(e *Envelope) { e.ID = "c-20" }),
		"combat_roll_initiative_command": with(mustNew(t, TypeCombatRollInitiative, CombatRollInitiative{CombatantIDs: []string{gobCombatant, secretCombatant}}),
			func(e *Envelope) { e.ID = "c-21" }),
		"combat_set_hidden_command": with(mustNew(t, TypeCombatSetHidden, CombatSetHidden{CombatantID: secretCombatant, Hidden: true}),
			func(e *Envelope) { e.ID = "c-22" }),
		"combat_next_command": with(mustNew(t, TypeCombatNext, SceneRef{SceneID: crypt.ID}),
			func(e *Envelope) { e.ID = "c-23" }),
		"combat_prev_command": with(mustNew(t, TypeCombatPrev, SceneRef{SceneID: crypt.ID}),
			func(e *Envelope) { e.ID = "c-24" }),
		"combat_changed_gm": with(mustNew(t, TypeCombatChanged, CombatChanged{SceneID: crypt.ID, Combat: &combatGM}),
			func(e *Envelope) { e.Seq = 31 }),
		"combat_changed_player": with(mustNew(t, TypeCombatChanged, CombatChanged{SceneID: crypt.ID, Combat: &combatPlayer}),
			func(e *Envelope) { e.Seq = 31 }),
		"combat_changed_ended": with(mustNew(t, TypeCombatChanged, CombatChanged{SceneID: crypt.ID, Combat: nil}),
			func(e *Envelope) { e.Seq = 32 }),
		"drawing_create_command_freehand": with(mustNew(t, TypeDrawingCreate, DrawingCreate{
			SceneID: crypt.ID, Kind: "freehand", Data: json.RawMessage(`{"points":[[10,20],[30.5,40],[55,42.5]]}`), Color: "#1e88e5",
		}), func(e *Envelope) { e.ID = "c-25" }),
		"drawing_create_command_rect": with(mustNew(t, TypeDrawingCreate, DrawingCreate{
			SceneID: crypt.ID, Kind: "rect", Data: json.RawMessage(`{"x":100,"y":150,"w":200,"h":120.5}`), Color: "#43a047",
		}), func(e *Envelope) { e.ID = "c-26" }),
		"drawing_create_command_circle": with(mustNew(t, TypeDrawingCreate, DrawingCreate{
			SceneID: crypt.ID, Kind: "circle", Data: json.RawMessage(`{"x":400,"y":300,"r":60}`), Color: "#e53935",
		}), func(e *Envelope) { e.ID = "c-27" }),
		"drawing_create_command_text": with(mustNew(t, TypeDrawingCreate, DrawingCreate{
			SceneID: crypt.ID, Kind: "text", Data: json.RawMessage(`{"x":120,"y":80,"text":"Ловушка","size":24}`), Color: "#c9a34e",
		}), func(e *Envelope) { e.ID = "c-28" }),
		"drawing_create_command_template": with(mustNew(t, TypeDrawingCreate, DrawingCreate{
			SceneID: crypt.ID, Kind: "template", Data: json.RawMessage(`{"shape":"cone","x":350,"y":210.5,"size":15,"direction":45}`), Color: "#e53935",
		}), func(e *Envelope) { e.ID = "c-29" }),
		"drawing_changed": with(mustNew(t, TypeDrawingChanged, DrawingChanged{Drawing: ring}), func(e *Envelope) { e.Seq = 33 }),
		"drawing_create_command_note": with(mustNew(t, TypeDrawingCreate, DrawingCreate{
			SceneID: crypt.ID, Kind: "text", Data: json.RawMessage(`{"x":120,"y":80,"text":"Ловушка","size":24}`), Color: "#c9a34e", Layer: "gm",
		}), func(e *Envelope) { e.ID = "c-30" }),
		"wall_create_command": with(mustNew(t, TypeWallCreate, WallCreate{
			SceneID: crypt.ID, Walls: []WallNew{{C: [4]float64{0, 0, 140, 70}}, {C: [4]float64{140, 70, 210, 70}, Door: "closed"}},
		}), func(e *Envelope) { e.ID = "c-31" }),
		"wall_create_ack":     with(mustNew(t, TypeAck, WallCreateAck{WallIDs: []string{"01J00000000000000000000WL0", door.ID}}), func(e *Envelope) { e.Re = "c-31" }),
		"wall_update_command": with(mustNew(t, TypeWallUpdate, WallUpdate{WallID: door.ID, Door: strPtr("open")}), func(e *Envelope) { e.ID = "c-32" }),
		"wall_delete_command": with(mustNew(t, TypeWallDelete, WallDelete{SceneID: crypt.ID, WallIDs: []string{door.ID}}), func(e *Envelope) { e.ID = "c-33" }),
		"light_create_command": with(mustNew(t, TypeLightCreate, LightCreate{SceneID: crypt.ID, X: 700, Y: 350.5, Bright: 2, Dim: 4}),
			func(e *Envelope) { e.ID = "c-36" }),
		"light_create_ack": with(mustNew(t, TypeAck, LightCreateAck{LightID: brazier.ID}), func(e *Envelope) { e.Re = "c-36" }),
		"light_update_command": with(mustNew(t, TypeLightUpdate, LightUpdate{LightID: brazier.ID, Bright: floatPtr(3), Dim: floatPtr(6)}),
			func(e *Envelope) { e.ID = "c-37" }),
		"light_delete_command": with(mustNew(t, TypeLightDelete, LightRef{LightID: brazier.ID}), func(e *Envelope) { e.ID = "c-38" }),
		"lights_changed": with(mustNew(t, TypeLightsChanged, LightsChanged{SceneID: crypt.ID, Lights: []Light{brazier}, Tokens: &[]Token{goblinForPlayer}}),
			func(e *Envelope) { e.Seq = 37 }),
		"lights_removed": with(mustNew(t, TypeLightsRemoved, LightsRemoved{SceneID: crypt.ID, LightIDs: []string{brazier.ID}}),
			func(e *Envelope) { e.Seq = 38 }),
		"fog_set_night_command": with(mustNew(t, TypeFogSet, FogSet{SceneID: crypt.ID, Enabled: true, Dark: boolPtr(true)}),
			func(e *Envelope) { e.ID = "c-39" }),
		"token_update_light_command": with(mustNew(t, TypeTokenUpdate, TokenUpdate{TokenID: goblin.ID, TokenFields: TokenFields{Light: &Glow{Bright: 4, Dim: 8}, Darkvision: floatPtr(12)}}),
			func(e *Envelope) { e.ID = "c-40" }),
		"walls_changed": with(mustNew(t, TypeWallsChanged, WallsChanged{SceneID: crypt.ID, Walls: []Wall{door}}), func(e *Envelope) { e.Seq = 35 }),
		"walls_changed_sight": with(mustNew(t, TypeWallsChanged, WallsChanged{SceneID: crypt.ID, Walls: []Wall{door}, Tokens: &[]Token{goblinForPlayer}}),
			func(e *Envelope) { e.Seq = 35 }),
		"walls_removed":        with(mustNew(t, TypeWallsRemoved, WallsRemoved{SceneID: crypt.ID, WallIDs: []string{door.ID}}), func(e *Envelope) { e.Seq = 36 }),
		"drawing_removed":      with(mustNew(t, TypeDrawingRemoved, DrawingRef{DrawingID: ring.ID}), func(e *Envelope) { e.Seq = 34 }),
		"ping_place_command":   mustNew(t, TypePingPlace, PingPlace{SceneID: crypt.ID, X: 640, Y: 480.5, Focus: true}),
		"ping_shown":           mustNew(t, TypePingShown, PingShown{PlayerID: "01J00000000000000000000PL1", SceneID: crypt.ID, X: 640, Y: 480.5, Focus: true}),
		"ruler_update_command": mustNew(t, TypeRulerUpdate, RulerUpdate{SceneID: crypt.ID, Points: [][2]float64{{100, 100}, {250.5, 180}}}),
		"ruler_shown": mustNew(t, TypeRulerShown, RulerShown{
			PlayerID: "01J00000000000000000000PL2", SceneID: crypt.ID, Points: [][2]float64{{100, 100}, {250.5, 180}},
		}),
		"ruler_shown_cleared": mustNew(t, TypeRulerShown, RulerShown{PlayerID: "01J00000000000000000000PL2", SceneID: crypt.ID, Points: [][2]float64{}}), "noop": with(mustNew(t, TypeNoop, nil), func(e *Envelope) { e.Seq = 42 }),
		"ping":              with(mustNew(t, TypePing, nil), func(e *Envelope) { e.ID = "p-5" }),
		"pong":              with(mustNew(t, TypePong, nil), func(e *Envelope) { e.Re = "p-5" }),
		"error_bad_request": errReply,
	}
}

// strictDecode unmarshals data into dst and fails on unknown fields.
func strictDecode(data []byte, dst any) error {
	dec := json.NewDecoder(bytes.NewReader(data))
	dec.DisallowUnknownFields()
	return dec.Decode(dst)
}

// TestGolden checks every example against testdata/<name>.json. Run
// `go test ./internal/ws/protocol/ -update` after changing a message on purpose.
func TestGolden(t *testing.T) {
	// os.Root keeps every read and write inside testdata.
	root, err := os.OpenRoot("testdata")
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = root.Close() })

	for name, env := range examples(t) {
		t.Run(name, func(t *testing.T) {
			got, err := json.MarshalIndent(env, "", "  ")
			if err != nil {
				t.Fatal(err)
			}
			got = append(got, '\n')

			file := name + ".json"
			if *update {
				if err := root.WriteFile(file, got, 0o644); err != nil {
					t.Fatal(err)
				}
			}
			want, err := root.ReadFile(file)
			if err != nil {
				t.Fatal(err)
			}
			if !bytes.Equal(got, want) {
				t.Errorf("testdata/%s differs from the example.\n got: %s\nwant: %s\nRun `go test ./internal/ws/protocol/ -update` if the change is intended.", file, got, want)
			}

			// The file must decode back into the matching types, without
			// fields the Go structs do not know.
			var decoded Envelope
			if err := strictDecode(want, &decoded); err != nil {
				t.Fatalf("decode envelope: %v", err)
			}
			if len(decoded.D) == 0 {
				return
			}
			var data any
			switch decoded.T {
			case TypeHello:
				data = &Hello{}
			case TypeAck:
				switch name {
				case "scene_view_ack":
					data = &SceneViewAck{}
				case "chat_history_ack":
					data = &ChatHistoryAck{}
				case "wall_create_ack":
					data = &WallCreateAck{}
				case "light_create_ack":
					data = &LightCreateAck{}
				default:
					data = &HelloAck{}
				}
			case TypeSceneCreate:
				data = &SceneCreate{}
			case TypeSceneUpdate:
				data = &SceneUpdate{}
			case TypeScenesChanged:
				data = &ScenesChanged{}
			case TypeSceneChanged:
				data = &SceneChanged{}
			case TypeSceneActivated:
				data = &SceneActivated{}
			case TypeTokenCreate:
				data = &TokenCreate{}
			case TypeTokenUpdate:
				data = &TokenUpdate{}
			case TypeTokenMove, TypeTokenDrag, TypeTokenDragging:
				data = &TokenMove{}
			case TypeTokenChanged:
				data = &TokenChanged{}
			case TypeTokenRemoved:
				data = &TokenRemoved{}
			case TypeFogSet:
				data = &FogSet{}
			case TypeFogReveal, TypeFogHide:
				data = &FogShape{}
			case TypeFogChanged:
				data = &FogChanged{}
			case TypeCombatStart, TypeCombatEnd, TypeCombatNext, TypeCombatPrev, TypeFogForget:
				data = &SceneRef{}
			case TypeCombatAdd:
				data = &CombatAdd{}
			case TypeCombatRemove:
				data = &CombatantRef{}
			case TypeCombatSetInitiative:
				data = &CombatSetInitiative{}
			case TypeCombatRollInitiative:
				data = &CombatRollInitiative{}
			case TypeCombatSetHidden:
				data = &CombatSetHidden{}
			case TypeCombatChanged:
				data = &CombatChanged{}
			case TypeDrawingCreate:
				data = &DrawingCreate{}
			case TypeDrawingChanged:
				data = &DrawingChanged{}
			case TypeDrawingRemoved, TypeDrawingDelete:
				data = &DrawingRef{}
			case TypeWallCreate:
				data = &WallCreate{}
			case TypeWallUpdate:
				data = &WallUpdate{}
			case TypeWallDelete:
				data = &WallDelete{}
			case TypeWallsChanged:
				data = &WallsChanged{}
			case TypeWallsRemoved:
				data = &WallsRemoved{}
			case TypeLightCreate:
				data = &LightCreate{}
			case TypeLightUpdate:
				data = &LightUpdate{}
			case TypeLightDelete:
				data = &LightRef{}
			case TypeLightsChanged:
				data = &LightsChanged{}
			case TypeLightsRemoved:
				data = &LightsRemoved{}
			case TypePingPlace:
				data = &PingPlace{}
			case TypePingShown:
				data = &PingShown{}
			case TypeRulerUpdate:
				data = &RulerUpdate{}
			case TypeRulerShown:
				data = &RulerShown{}
			case TypeChatSend:
				data = &ChatSend{}
			case TypeRollRequest:
				data = &RollRequest{}
			case TypeChatHistory:
				data = &ChatHistory{}
			case TypeChatMessage:
				data = &ChatMessage{}
			case TypeHandoutShow:
				data = &HandoutShow{}
			case TypeSnapshot:
				data = &Snapshot{}
			case TypePresence:
				data = &Presence{}
			case TypeError:
				data = &ErrorData{}
			default:
				t.Fatalf("type %q has data but no Go type in this test", decoded.T)
			}
			if err := strictDecode(decoded.D, data); err != nil {
				t.Errorf("decode data of %s: %v", decoded.T, err)
			}
		})
	}
}

func TestTokenFieldsTellAbsentFromEmpty(t *testing.T) {
	var absent, empty TokenUpdate
	if err := strictDecode([]byte(`{"tokenId":"t","hidden":true}`), &absent); err != nil {
		t.Fatal(err)
	}
	if err := strictDecode([]byte(`{"tokenId":"t","owners":[],"bars":[],"conditions":[]}`), &empty); err != nil {
		t.Fatal(err)
	}
	if absent.Owners != nil || absent.Bars != nil || absent.Conditions != nil {
		t.Errorf("absent lists decoded as %+v, want nil", absent.TokenFields)
	}
	if empty.Owners == nil || empty.Bars == nil || empty.Conditions == nil {
		t.Errorf("empty lists decoded as %+v, want non-nil", empty.TokenFields)
	}
}
