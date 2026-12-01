// Package protocol defines the WebSocket messages of docs/architecture/protocol.md.
package protocol

import (
	"encoding/json"

	"github.com/balfag/ttrpg-core/internal/dice"
)

// Envelope is one WebSocket text frame.
type Envelope struct {
	T   string          `json:"t"`
	ID  string          `json:"id,omitempty"`
	Re  string          `json:"re,omitempty"`
	Seq int64           `json:"seq,omitempty"`
	D   json.RawMessage `json:"d,omitempty"`
}

// Message types of M0.
const (
	TypeHello    = "sync.hello"
	TypeSnapshot = "sync.snapshot"
	TypePresence = "presence.update"
	TypeNoop     = "sync.noop" // the number is taken, there is nothing for this recipient
	TypePing     = "ping"
	TypePong     = "pong"
	TypeAck      = "ack"
	TypeError    = "error"
)

// Error codes carried in ErrorData.Code.
const (
	CodeBadRequest  = "bad_request"
	CodeForbidden   = "forbidden"
	CodeNotFound    = "not_found"
	CodeConflict    = "conflict"
	CodeUnavailable = "unavailable" // the GM's client, which runs the rules, is not connected
	CodeRateLimited = "rate_limited"
	CodeInternal    = "internal"
)

// Close codes of the application (RFC 6455 4000-4999 range).
const (
	CloseSessionRevoked = 4001
	ClosePlayerRemoved  = 4003
	CloseGameEnded      = 4004
	CloseIdle           = 4008
	CloseRateLimited    = 4029
)

// Hello is the data of sync.hello. Both fields are optional.
type Hello struct {
	GameSessionID string `json:"gameSessionId,omitempty"`
	LastSeq       int64  `json:"lastSeq,omitempty"`
}

// HelloAck is the data of the ack to sync.hello.
type HelloAck struct {
	Resumed bool `json:"resumed"`
}

// ErrorData is the data of an error reply.
type ErrorData struct {
	Code    string `json:"code"`
	Message string `json:"message"`
}

// Snapshot is the data of sync.snapshot.
type Snapshot struct {
	Seq  int64         `json:"seq"`
	Me   SnapshotMe    `json:"me"`
	Game *SnapshotGame `json:"game"` // null: no game session (GM only)
}

// SnapshotMe describes the account the snapshot is for.
type SnapshotMe struct {
	AccountID string  `json:"accountId"`
	IsGM      bool    `json:"isGm"`
	PlayerID  *string `json:"playerId"` // null: GM outside a game
}

// SnapshotGame describes the active game session.
type SnapshotGame struct {
	GameSessionID string       `json:"gameSessionId"`
	StartedAt     int64        `json:"startedAt"` // unix milliseconds
	Campaign      CampaignRef  `json:"campaign"`
	Players       []PlayerInfo `json:"players"` // never null; removed participants are not listed
	SnapshotTable
}

// CampaignRef is the campaign of a game session.
type CampaignRef struct {
	ID   string `json:"id"`
	Name string `json:"name"`
}

// PlayerInfo is a campaign participant as other clients see it.
type PlayerInfo struct {
	ID          string `json:"id"`
	DisplayName string `json:"displayName"`
	Color       string `json:"color"`
	Role        string `json:"role"`
	Online      bool   `json:"online"`
}

// Presence is the data of presence.update. Player is set only when a new
// participant joins during the game.
type Presence struct {
	PlayerID string      `json:"playerId"`
	Online   bool        `json:"online"`
	Player   *PlayerInfo `json:"player,omitempty"`
}

// New returns an envelope of type t whose D is d encoded as JSON.
// A nil d leaves D empty.
func New(t string, d any) (Envelope, error) {
	env := Envelope{T: t}
	if d == nil {
		return env, nil
	}
	raw, err := json.Marshal(d)
	if err != nil {
		return Envelope{}, err
	}
	env.D = raw
	return env, nil
}

// ErrorReply returns an error envelope answering command re.
func ErrorReply(re, code, message string) (Envelope, error) {
	env, err := New(TypeError, ErrorData{Code: code, Message: message})
	if err != nil {
		return Envelope{}, err
	}
	env.Re = re
	return env, nil
}

// Message types of the scenes of M1.
const (
	TypeSceneCreate    = "scene.create"
	TypeSceneUpdate    = "scene.update"
	TypeSceneDelete    = "scene.delete"
	TypeSceneReorder   = "scene.reorder"
	TypeSceneActivate  = "scene.activate"
	TypeSceneView      = "scene.view"
	TypeScenesChanged  = "scenes.changed"
	TypeSceneChanged   = "scene.changed"
	TypeSceneActivated = "scene.activated"
)

// Grid is the grid of a scene.
type Grid struct {
	Type    string  `json:"type"` // square | hexPointy | hexFlat
	SizePx  int     `json:"sizePx"`
	UnitFt  int     `json:"unitFt"`
	OffsetX float64 `json:"offsetX"`
	OffsetY float64 `json:"offsetY"`
	Color   string  `json:"color"`
	Visible bool    `json:"visible"`
}

// AssetRef points at an uploaded file.
type AssetRef struct {
	AssetID string `json:"assetId"`
	URL     string `json:"url"` // "/assets/<id>"
}

// Fog is the fog of a scene. Ops are in the order of application.
type Fog struct {
	Enabled bool    `json:"enabled"`
	Ops     []FogOp `json:"ops"` // never null: "[]" for a new scene
	// Vision (with Enabled): players see what their tokens see past the
	// walls instead of what Ops reveal.
	Vision bool `json:"vision"`
	// Explored (with Vision): players keep, greyed, the places they saw.
	Explored bool `json:"explored"`
	// Epoch grows when the GM makes the players forget what they explored.
	Epoch int `json:"epoch"`
	// Dark (with Vision): night; players see only what is lit or within
	// the darkvision of their tokens.
	Dark bool `json:"dark"`
}

// MarshalJSON encodes a nil Ops as [].
func (f Fog) MarshalJSON() ([]byte, error) {
	if f.Ops == nil {
		f.Ops = []FogOp{}
	}
	type plain Fog
	return json.Marshal(plain(f))
}

// FogOp reveals or hides the area of a shape.
type FogOp struct {
	Op    string `json:"op"` // reveal | hide
	Shape Shape  `json:"shape"`
}

// SceneView is a scene as a client sees it.
type SceneView struct {
	ID         string    `json:"id"`
	Name       string    `json:"name"`
	Width      int       `json:"width"`
	Height     int       `json:"height"`
	Grid       Grid      `json:"grid"`
	Background *AssetRef `json:"background"` // null: no background
	Fog        Fog       `json:"fog"`
	Tokens     []Token   `json:"tokens"`   // visible to the viewer, by z then id; never null
	Drawings   []Drawing `json:"drawings"` // those the viewer sees, by id; never null
	Walls      []Wall    `json:"walls"`    // all of the scene, by id; never null
	Lights     []Light   `json:"lights"`   // all of the scene, by id; never null
}

// SceneInfo is a scene without its tokens and drawings: the data of scene.changed.
type SceneInfo struct {
	ID         string    `json:"id"`
	Name       string    `json:"name"`
	Width      int       `json:"width"`
	Height     int       `json:"height"`
	Grid       Grid      `json:"grid"`
	Background *AssetRef `json:"background"` // null: no background
	Fog        Fog       `json:"fog"`
}

// Info returns the scene without its tokens.
func (s SceneView) Info() SceneInfo {
	return SceneInfo{ID: s.ID, Name: s.Name, Width: s.Width, Height: s.Height, Grid: s.Grid, Background: s.Background, Fog: s.Fog}
}

// SceneListItem is a scene in the list of the GM.
type SceneListItem struct {
	ID   string `json:"id"`
	Name string `json:"name"`
	Sort int    `json:"sort"`
}

// SnapshotTable is the M1 part of SnapshotGame.
type SnapshotTable struct {
	ActiveSceneID *string         `json:"activeSceneId"` // null: no active scene
	Scenes        []SceneListItem `json:"scenes"`        // GM only; [] for players, never null
	Scene         *SceneView      `json:"scene"`         // the active scene rendered for the viewer; null: none
	Chat          []ChatMessage   `json:"chat"`          // last 50 visible to the viewer, ascending; never null
	Combat        *Combat         `json:"combat"`        // the tracker of the active scene for the viewer; null: none
	Characters    []Character     `json:"characters"`    // all for the GM, a player's own for a player; never null
	Sheet         *RulesSheet     `json:"sheet"`         // the sheet of the GM's game system; null: the GM's rules are not up
}

// SceneCreate is the data of scene.create.
type SceneCreate struct {
	Name   string `json:"name"`
	Width  *int   `json:"width,omitempty"`
	Height *int   `json:"height,omitempty"`
	Grid   *Grid  `json:"grid,omitempty"`
}

// SceneCreateAck is the data of the ack to scene.create.
type SceneCreateAck struct {
	SceneID string `json:"sceneId"`
}

// SceneUpdate is the data of scene.update: absent fields stay, and
// "backgroundAssetId": null removes the background. BackgroundAssetID is a
// json.RawMessage to tell an absent field from null.
type SceneUpdate struct {
	SceneID           string          `json:"sceneId"`
	Name              *string         `json:"name,omitempty"`
	Width             *int            `json:"width,omitempty"`
	Height            *int            `json:"height,omitempty"`
	Grid              *Grid           `json:"grid,omitempty"` // replaces the whole grid
	BackgroundAssetID json.RawMessage `json:"backgroundAssetId,omitempty"`
}

// SceneRef is the data of scene.delete, scene.activate and scene.view.
type SceneRef struct {
	SceneID string `json:"sceneId"`
}

// SceneReorder is the data of scene.reorder.
type SceneReorder struct {
	SceneIDs []string `json:"sceneIds"`
}

// ScenesChanged is the data of scenes.changed.
type ScenesChanged struct {
	Scenes []SceneListItem `json:"scenes"`
}

// SceneChanged is the data of scene.changed.
type SceneChanged struct {
	Scene SceneInfo `json:"scene"`
}

// SceneActivated is the data of scene.activated.
type SceneActivated struct {
	Scene SceneView `json:"scene"`
}

// SceneViewAck is the data of the ack to scene.view.
type SceneViewAck struct {
	Scene SceneView `json:"scene"`
}

// Message types of the tokens of M1.
const (
	TypeTokenCreate   = "token.create"
	TypeTokenUpdate   = "token.update"
	TypeTokenMove     = "token.move"
	TypeTokenDrag     = "token.drag"
	TypeTokenDelete   = "token.delete"
	TypeTokenChanged  = "token.changed"
	TypeTokenRemoved  = "token.removed"
	TypeTokenDragging = "token.dragging"
)

// TokenBar is a resource bar of a token (hit points and the like).
type TokenBar struct {
	Key        string `json:"key"`
	Value      int    `json:"value"`
	Max        int    `json:"max"`
	Visibility string `json:"visibility"` // all | owners | gm
}

// Token is a token as a client sees it.
type Token struct {
	ID             string     `json:"id"`
	SceneID        string     `json:"sceneId"`
	Layer          string     `json:"layer"` // map | tokens | gm
	X              float64    `json:"x"`
	Y              float64    `json:"y"`
	W              float64    `json:"w"`
	H              float64    `json:"h"`
	Rotation       float64    `json:"rotation"`
	Z              int        `json:"z"`
	Name           string     `json:"name"`
	NameVisibility string     `json:"nameVisibility"` // all | hover | gm
	Image          *AssetRef  `json:"image"`          // null: none
	Hidden         bool       `json:"hidden"`
	Locked         bool       `json:"locked"`
	Owners         []string   `json:"owners"`      // never null
	Bars           []TokenBar `json:"bars"`        // never null
	Conditions     []string   `json:"conditions"`  // never null
	CharacterID    *string    `json:"characterId"` // the character the token stands for; null: none
	Light          Glow       `json:"light"`       // the light it carries, in cells
	Darkvision     float64    `json:"darkvision"`  // how far it sees with no light, in cells
}

// Glow is how far a light reaches, in cells: bright, then dim up to Dim.
type Glow struct {
	Bright float64 `json:"bright"`
	Dim    float64 `json:"dim"`
}

// TokenFields are the settable fields; nil means "not given". ImageAssetID and
// CharacterID are raw to tell absent from null (null removes the link). Decoding tells an
// absent Owners, Bars or Conditions (nil) from an empty list (non-nil, clears).
type TokenFields struct {
	Layer          *string         `json:"layer,omitempty"`
	X              *float64        `json:"x,omitempty"`
	Y              *float64        `json:"y,omitempty"`
	W              *float64        `json:"w,omitempty"`
	H              *float64        `json:"h,omitempty"`
	Rotation       *float64        `json:"rotation,omitempty"`
	Z              *int            `json:"z,omitempty"`
	Name           *string         `json:"name,omitempty"`
	NameVisibility *string         `json:"nameVisibility,omitempty"`
	ImageAssetID   json.RawMessage `json:"imageAssetId,omitempty"`
	Hidden         *bool           `json:"hidden,omitempty"`
	Locked         *bool           `json:"locked,omitempty"`
	Owners         []string        `json:"owners,omitempty"`
	Bars           []TokenBar      `json:"bars,omitempty"`
	Conditions     []string        `json:"conditions,omitempty"`
	CharacterID    json.RawMessage `json:"characterId,omitempty"`
	Light          *Glow           `json:"light,omitempty"`
	Darkvision     *float64        `json:"darkvision,omitempty"`
}

// tokenFieldsWire is TokenFields for encoding: the lists are pointers so an
// empty list is written and only a nil one is left out.
type tokenFieldsWire struct {
	Layer          *string         `json:"layer,omitempty"`
	X              *float64        `json:"x,omitempty"`
	Y              *float64        `json:"y,omitempty"`
	W              *float64        `json:"w,omitempty"`
	H              *float64        `json:"h,omitempty"`
	Rotation       *float64        `json:"rotation,omitempty"`
	Z              *int            `json:"z,omitempty"`
	Name           *string         `json:"name,omitempty"`
	NameVisibility *string         `json:"nameVisibility,omitempty"`
	ImageAssetID   json.RawMessage `json:"imageAssetId,omitempty"`
	Hidden         *bool           `json:"hidden,omitempty"`
	Locked         *bool           `json:"locked,omitempty"`
	Owners         *[]string       `json:"owners,omitempty"`
	Bars           *[]TokenBar     `json:"bars,omitempty"`
	Conditions     *[]string       `json:"conditions,omitempty"`
	CharacterID    json.RawMessage `json:"characterId,omitempty"`
	Light          *Glow           `json:"light,omitempty"`
	Darkvision     *float64        `json:"darkvision,omitempty"`
}

func (f TokenFields) wire() tokenFieldsWire {
	w := tokenFieldsWire{
		Layer: f.Layer, X: f.X, Y: f.Y, W: f.W, H: f.H, Rotation: f.Rotation, Z: f.Z,
		Name: f.Name, NameVisibility: f.NameVisibility, ImageAssetID: f.ImageAssetID,
		Hidden: f.Hidden, Locked: f.Locked, CharacterID: f.CharacterID,
		Light: f.Light, Darkvision: f.Darkvision,
	}
	if f.Owners != nil {
		w.Owners = &f.Owners
	}
	if f.Bars != nil {
		w.Bars = &f.Bars
	}
	if f.Conditions != nil {
		w.Conditions = &f.Conditions
	}
	return w
}

// TokenCreate is the data of token.create.
type TokenCreate struct {
	SceneID string `json:"sceneId"`
	TokenFields
}

// MarshalJSON writes empty lists of the fields (TokenFields has no method of
// its own: it would be promoted and break decoding).
func (c TokenCreate) MarshalJSON() ([]byte, error) {
	return json.Marshal(struct {
		SceneID string `json:"sceneId"`
		tokenFieldsWire
	}{c.SceneID, c.wire()})
}

// TokenCreateAck is the data of the ack to token.create.
type TokenCreateAck struct {
	TokenID string `json:"tokenId"`
}

// TokenUpdate is the data of token.update.
type TokenUpdate struct {
	TokenID string `json:"tokenId"`
	TokenFields
}

// MarshalJSON is TokenCreate.MarshalJSON for token.update.
func (u TokenUpdate) MarshalJSON() ([]byte, error) {
	return json.Marshal(struct {
		TokenID string `json:"tokenId"`
		tokenFieldsWire
	}{u.TokenID, u.wire()})
}

// TokenMove is the data of token.move, token.drag and token.dragging.
type TokenMove struct {
	TokenID string  `json:"tokenId"`
	X       float64 `json:"x"`
	Y       float64 `json:"y"`
}

// TokenRef is the data of token.delete and token.removed.
type TokenRef struct {
	TokenID string `json:"tokenId"`
}

// TokenChanged is the data of token.changed.
type TokenChanged struct {
	Token Token `json:"token"`
	// Tokens, to a player on a scene with vision: every token they see now,
	// which replaces their list.
	Tokens *[]Token `json:"tokens,omitempty"`
}

// TokenRemoved is the data of token.removed.
type TokenRemoved struct {
	TokenID string `json:"tokenId"`
	// Tokens is as in TokenChanged.
	Tokens *[]Token `json:"tokens,omitempty"`
}

// Message types of the fog of war of M1.
const (
	TypeFogSet     = "fog.set"
	TypeFogReveal  = "fog.reveal"
	TypeFogHide    = "fog.hide"
	TypeFogReset   = "fog.reset"
	TypeFogForget  = "fog.forget"
	TypeFogChanged = "fog.changed"
)

// FogSet is the data of fog.set.
type FogSet struct {
	SceneID string `json:"sceneId"`
	Enabled bool   `json:"enabled"`
	// Vision and Explored, when given, switch the vision mode and the memory of
	// the explored places.
	Vision   *bool `json:"vision,omitempty"`
	Explored *bool `json:"explored,omitempty"`
	Dark     *bool `json:"dark,omitempty"`
}

// FogShape is the data of fog.reveal and fog.hide. fog.reset uses SceneRef.
type FogShape struct {
	SceneID string `json:"sceneId"`
	Shape   Shape  `json:"shape"`
}

// FogChanged is the data of fog.changed. Tokens is for players only: all the
// tokens of the scene they see now. nil is absent (the GM); a non-nil empty
// slice is encoded as [].
type FogChanged struct {
	SceneID string  `json:"sceneId"`
	Fog     Fog     `json:"fog"`
	Tokens  []Token `json:"tokens,omitempty"`
}

// MarshalJSON encodes Tokens when it is not nil, even if it is empty.
func (c FogChanged) MarshalJSON() ([]byte, error) {
	if c.Tokens == nil {
		return json.Marshal(struct {
			SceneID string `json:"sceneId"`
			Fog     Fog    `json:"fog"`
		}{c.SceneID, c.Fog})
	}
	return json.Marshal(struct {
		SceneID string  `json:"sceneId"`
		Fog     Fog     `json:"fog"`
		Tokens  []Token `json:"tokens"`
	}{c.SceneID, c.Fog, c.Tokens})
}

// Message types of the drawings, pings and rulers of M1.
const (
	TypeDrawingCreate  = "drawing.create"
	TypeDrawingUpdate  = "drawing.update"
	TypeDrawingDelete  = "drawing.delete"
	TypeDrawingChanged = "drawing.changed"
	TypeDrawingRemoved = "drawing.removed"
	TypePingPlace      = "ping.place"
	TypePingShown      = "ping.shown"
	TypeRulerUpdate    = "ruler.update"
	TypeRulerClear     = "ruler.clear"
	TypeRulerShown     = "ruler.shown"
)

// Drawing is a drawing or an area template of a scene.
type Drawing struct {
	ID             string          `json:"id"`
	SceneID        string          `json:"sceneId"`
	Kind           string          `json:"kind"` // freehand | rect | circle | text | template
	Data           json.RawMessage `json:"data"` // validated, stored and sent as given
	Color          string          `json:"color"`
	AuthorPlayerID string          `json:"authorPlayerId"`
	Layer          string          `json:"layer"` // play | gm: a note only the GM sees
}

// DrawingCreate is the data of drawing.create. Layer is play when absent;
// only the GM may draw on gm.
type DrawingCreate struct {
	SceneID string          `json:"sceneId"`
	Kind    string          `json:"kind"`
	Data    json.RawMessage `json:"data"`
	Color   string          `json:"color"`
	Layer   string          `json:"layer,omitempty"`
}

// DrawingCreateAck is the data of the ack to drawing.create.
type DrawingCreateAck struct {
	DrawingID string `json:"drawingId"`
}

// DrawingUpdate is the data of drawing.update; absent fields stay.
type DrawingUpdate struct {
	DrawingID string          `json:"drawingId"`
	Data      json.RawMessage `json:"data,omitempty"`
	Color     *string         `json:"color,omitempty"`
}

// DrawingRef is the data of drawing.delete and drawing.removed.
type DrawingRef struct {
	DrawingID string `json:"drawingId"`
}

// DrawingChanged is the data of drawing.changed.
type DrawingChanged struct {
	Drawing Drawing `json:"drawing"`
}

// Message types of the walls and doors of a scene.
const (
	TypeWallCreate   = "wall.create"
	TypeWallUpdate   = "wall.update"
	TypeWallDelete   = "wall.delete"
	TypeWallsChanged = "walls.changed"
	TypeWallsRemoved = "walls.removed"
)

// Wall is a straight piece of wall of a scene; a door when Door is not none.
type Wall struct {
	ID      string     `json:"id"`
	SceneID string     `json:"sceneId"`
	C       [4]float64 `json:"c"`    // x1, y1, x2, y2 in scene pixels
	Door    string     `json:"door"` // none | closed | open | locked
}

// WallNew is one wall of wall.create.
type WallNew struct {
	C    [4]float64 `json:"c"`
	Door string     `json:"door,omitempty"` // none when absent
}

// WallCreate is the data of wall.create.
type WallCreate struct {
	SceneID string    `json:"sceneId"`
	Walls   []WallNew `json:"walls"`
}

// WallCreateAck is the data of the ack to wall.create, in the order given.
type WallCreateAck struct {
	WallIDs []string `json:"wallIds"`
}

// WallUpdate is the data of wall.update; absent fields stay. A player may
// only open or close an unlocked door next to a token of theirs.
type WallUpdate struct {
	WallID string      `json:"wallId"`
	C      *[4]float64 `json:"c,omitempty"`
	Door   *string     `json:"door,omitempty"`
}

// WallDelete is the data of wall.delete.
type WallDelete struct {
	SceneID string   `json:"sceneId"`
	WallIDs []string `json:"wallIds"`
}

// WallsChanged is the data of walls.changed: walls added or changed.
type WallsChanged struct {
	SceneID string `json:"sceneId"`
	Walls   []Wall `json:"walls"`
	// Tokens is as in TokenChanged: a door may open the view.
	Tokens *[]Token `json:"tokens,omitempty"`
}

// Message types of the lights.
const (
	TypeLightCreate   = "light.create"
	TypeLightUpdate   = "light.update"
	TypeLightDelete   = "light.delete"
	TypeLightsChanged = "lights.changed"
	TypeLightsRemoved = "lights.removed"
)

// Light is a light of a scene at (X, Y), in scene pixels; radii in cells.
type Light struct {
	ID      string  `json:"id"`
	SceneID string  `json:"sceneId"`
	X       float64 `json:"x"`
	Y       float64 `json:"y"`
	Bright  float64 `json:"bright"`
	Dim     float64 `json:"dim"`
}

// LightCreate is the data of light.create.
type LightCreate struct {
	SceneID string  `json:"sceneId"`
	X       float64 `json:"x"`
	Y       float64 `json:"y"`
	Bright  float64 `json:"bright"`
	Dim     float64 `json:"dim"`
}

// LightCreateAck is the data of the ack to light.create.
type LightCreateAck struct {
	LightID string `json:"lightId"`
}

// LightUpdate is the data of light.update; nil fields stay.
type LightUpdate struct {
	LightID string   `json:"lightId"`
	X       *float64 `json:"x,omitempty"`
	Y       *float64 `json:"y,omitempty"`
	Bright  *float64 `json:"bright,omitempty"`
	Dim     *float64 `json:"dim,omitempty"`
}

// LightRef is the data of light.delete.
type LightRef struct {
	LightID string `json:"lightId"`
}

// LightsChanged is the data of lights.changed.
type LightsChanged struct {
	SceneID string  `json:"sceneId"`
	Lights  []Light `json:"lights"`
	// Tokens is as in TokenChanged: a light may show or hide tokens.
	Tokens *[]Token `json:"tokens,omitempty"`
}

// LightsRemoved is the data of lights.removed.
type LightsRemoved struct {
	SceneID  string   `json:"sceneId"`
	LightIDs []string `json:"lightIds"`
	// Tokens is as in TokenChanged.
	Tokens *[]Token `json:"tokens,omitempty"`
}

// WallsRemoved is the data of walls.removed.
type WallsRemoved struct {
	SceneID string   `json:"sceneId"`
	WallIDs []string `json:"wallIds"`
	// Tokens is as in TokenChanged.
	Tokens *[]Token `json:"tokens,omitempty"`
}

// PingPlace is the data of ping.place; Focus (GM only) moves the cameras.
type PingPlace struct {
	SceneID string  `json:"sceneId"`
	X       float64 `json:"x"`
	Y       float64 `json:"y"`
	Focus   bool    `json:"focus,omitempty"`
}

// PingShown is the data of ping.shown (no seq).
type PingShown struct {
	PlayerID string  `json:"playerId"`
	SceneID  string  `json:"sceneId"`
	X        float64 `json:"x"`
	Y        float64 `json:"y"`
	Focus    bool    `json:"focus"`
}

// RulerUpdate is the data of ruler.update. ruler.clear uses SceneRef.
type RulerUpdate struct {
	SceneID string       `json:"sceneId"`
	Points  [][2]float64 `json:"points"`
}

// RulerShown is the data of ruler.shown (no seq).
type RulerShown struct {
	PlayerID string       `json:"playerId"`
	SceneID  string       `json:"sceneId"`
	Points   [][2]float64 `json:"points"` // [] when cleared, never null
}

// Message types of the chat of M1.
const (
	TypeChatSend    = "chat.send"
	TypeRollRequest = "roll.request"
	TypeChatHistory = "chat.history"
	TypeChatMessage = "chat.message"
)

// ChatSend is the data of chat.send; To makes the message private.
type ChatSend struct {
	Text string   `json:"text"`
	To   []string `json:"to,omitempty"`
}

// RollRequest is the data of roll.request.
type RollRequest struct {
	Formula    string `json:"formula"`
	Visibility string `json:"visibility"` // public | gm | self | blind
	Label      string `json:"label,omitempty"`
}

// ChatHistory is the data of chat.history.
type ChatHistory struct {
	Before string `json:"before"`
	Limit  int    `json:"limit,omitempty"` // 0 means 50
}

// ChatHistoryAck is the data of the ack to chat.history.
type ChatHistoryAck struct {
	Messages []ChatMessage `json:"messages"` // ascending, never null
}

// ChatRoll is the payload of a roll message.
type ChatRoll struct {
	Formula string       `json:"formula"` // canonical
	Label   string       `json:"label"`
	Result  *dice.Result `json:"result,omitempty"` // nil for the author of a blind roll
}

// ChatMessage is the data of chat.message and an item of the snapshot and history.
type ChatMessage struct {
	ID             string    `json:"id"`
	CreatedAt      int64     `json:"createdAt"`
	AuthorPlayerID *string   `json:"authorPlayerId"` // null for system messages
	Kind           string    `json:"kind"`
	Visibility     string    `json:"visibility"`
	To             []string  `json:"to,omitempty"`   // private only
	Text           string    `json:"text,omitempty"` // text and system
	Roll           *ChatRoll `json:"roll,omitempty"` // roll only

	Handout *ChatHandout `json:"handout,omitempty"` // handout only
	Action  *ChatAction  `json:"action,omitempty"`  // action only
}

// ChatAction is the outcome of an action on a character sheet. The GM's
// client runs the game system's script and the server stores what it
// reported (ADR-0016).
type ChatAction struct {
	SystemID  string           `json:"systemId"`
	ActionID  string           `json:"actionId"`
	Label     string           `json:"label"`     // the action's label
	Character string           `json:"character"` // character name, may be empty
	Lines     []string         `json:"lines"`     // what the script said, never null
	Rolls     []ChatActionRoll `json:"rolls"`     // never null
}

// ChatActionRoll is one dice expression rolled by an action script.
type ChatActionRoll struct {
	Expr  string          `json:"expr"`
	Total int64           `json:"total"`
	Dice  []ChatActionDie `json:"dice"`
}

// ChatActionDie is one die of a ChatActionRoll; Kept is false when kh/kl dropped it.
type ChatActionDie struct {
	Sides int  `json:"sides"`
	Value int  `json:"value"`
	Kept  bool `json:"kept"`
}

// TypeHandoutShow shows a fragment of a wiki page to the players (GM only).
const TypeHandoutShow = "handout.show"

// HandoutShow is the data of handout.show; To makes the handout private.
type HandoutShow struct {
	Title   string          `json:"title"`
	Content json.RawMessage `json:"content"`
	To      []string        `json:"to,omitempty"`
}

// ChatHandout is the payload of a handout message.
type ChatHandout struct {
	Title   string          `json:"title"`
	Content json.RawMessage `json:"content"` // normalized wiki document fragment
}

// Message types of the initiative tracker of M1.
const (
	TypeCombatStart          = "combat.start"
	TypeCombatEnd            = "combat.end"
	TypeCombatAdd            = "combat.add"
	TypeCombatRemove         = "combat.remove"
	TypeCombatSetInitiative  = "combat.setInitiative"
	TypeCombatRollInitiative = "combat.rollInitiative"
	TypeCombatSetHidden      = "combat.setHidden"
	TypeCombatNext           = "combat.next"
	TypeCombatPrev           = "combat.prev"
	TypeCombatChanged        = "combat.changed"
)

// Combatant is a participant of the tracker, as a viewer sees it.
type Combatant struct {
	ID         string `json:"id"`
	TokenID    string `json:"tokenId"`
	Name       string `json:"name"`
	Initiative *int   `json:"initiative"` // null: not set
	Hidden     bool   `json:"hidden"`
}

// Combat is the tracker of a scene.
type Combat struct {
	SceneID         string      `json:"sceneId"`
	Round           int         `json:"round"`
	TurnCombatantID *string     `json:"turnCombatantId"` // null: before the first combat.next, or hidden from the viewer
	Combatants      []Combatant `json:"combatants"`      // turn order, never null
}

// CombatChanged is the data of combat.changed.
type CombatChanged struct {
	SceneID string  `json:"sceneId"`
	Combat  *Combat `json:"combat"` // null: the fight is over
}

// CombatAdd is the data of combat.add. combat.start, end, next and prev use SceneRef.
type CombatAdd struct {
	SceneID  string   `json:"sceneId"`
	TokenIDs []string `json:"tokenIds"`
}

// CombatantRef is the data of combat.remove.
type CombatantRef struct {
	CombatantID string `json:"combatantId"`
}

// CombatSetInitiative is the data of combat.setInitiative. Value is required:
// a null clears the initiative, an absent field is bad_request, so handlers
// check it in the raw data.
type CombatSetInitiative struct {
	CombatantID string `json:"combatantId"`
	Value       *int   `json:"value"` // null clears; the field is required
}

// CombatRollInitiative is the data of combat.rollInitiative.
type CombatRollInitiative struct {
	CombatantIDs []string `json:"combatantIds"`
}

// CombatSetHidden is the data of combat.setHidden.
type CombatSetHidden struct {
	CombatantID string `json:"combatantId"`
	Hidden      bool   `json:"hidden"`
}

// Characters of a game system and the GM's client as the rules host
// (ADR-0016): scripts run only there, the server relays.
const (
	TypeCharacterCreate   = "character.create"
	TypeCharacterUpdate   = "character.update"
	TypeCharacterDelete   = "character.delete"
	TypeCharacterAction   = "character.action"
	TypeCharacterComputed = "character.computed"
	TypeCharacterChanged  = "character.changed"
	TypeCharacterRemoved  = "character.removed"
	TypeRulesHost         = "rules.host"
	TypeRulesSheet        = "rules.sheet"
	TypeRulesRun          = "rules.run"
	TypeRulesResult       = "rules.result"
	TypeRulesFailed       = "rules.failed"
)

// Character is the data of character.changed and an item of the snapshot.
type Character struct {
	ID            string          `json:"id"`
	CampaignID    string          `json:"campaignId"`
	SystemID      string          `json:"systemId"`
	Name          string          `json:"name"`
	Values        json.RawMessage `json:"values"`        // the editable fields
	Computed      json.RawMessage `json:"computed"`      // the computed fields as the GM's client last reported them
	OwnerPlayerID *string         `json:"ownerPlayerId"` // null: the GM's character
	CreatedAt     int64           `json:"createdAt"`
	UpdatedAt     int64           `json:"updatedAt"`
}

// CharacterCreate is the data of character.create; the ack is the Character.
type CharacterCreate struct {
	Name   string          `json:"name"`
	Values json.RawMessage `json:"values"`
}

// CharacterUpdate is the data of character.update.
type CharacterUpdate struct {
	ID     string          `json:"id"`
	Name   string          `json:"name"`
	Values json.RawMessage `json:"values"`
}

// CharacterRef is the data of character.delete and character.removed.
type CharacterRef struct {
	ID string `json:"id"`
}

// CharacterAction is the data of character.action: run an action of the
// sheet. With CombatantID it rolls the initiative of that combatant by the
// game system instead; ActionID is then not needed.
type CharacterAction struct {
	ID          string `json:"id"`
	ActionID    string `json:"actionId"`
	CombatantID string `json:"combatantId,omitempty"`
}

// CharacterActionAck says the request went to the GM's client.
type CharacterActionAck struct {
	RequestID string `json:"requestId"`
}

// CharacterComputed is the data of character.computed (the GM's client only).
type CharacterComputed struct {
	ID        string          `json:"id"`
	UpdatedAt int64           `json:"updatedAt"` // of the values the fields were computed from
	Computed  json.RawMessage `json:"computed"`
}

// RulesHost is the data of rules.host: the GM's client runs the rules of
// SystemID; Sheet is its manifest without the scripts, for drawing sheets.
type RulesHost struct {
	SystemID string          `json:"systemId"`
	Sheet    json.RawMessage `json:"sheet"`
}

// RulesSheet is the data of rules.sheet and the sheet of the snapshot.
type RulesSheet struct {
	SystemID string          `json:"systemId"`
	Sheet    json.RawMessage `json:"sheet"`
}

// RulesRun asks the GM's client to run an action for a player. With
// CombatantID it asks for the initiative of that combatant instead: the GM's
// client checks the combatant's token stands for Character, sets the
// initiative with combat.setInitiative and answers with rules.result, which
// then goes to no chat.
type RulesRun struct {
	RequestID   string    `json:"requestId"`
	PlayerID    string    `json:"playerId"`
	ActionID    string    `json:"actionId"`
	CombatantID string    `json:"combatantId,omitempty"`
	Character   Character `json:"character"`
}

// RulesResult is the data of rules.result: the outcome of a RulesRun.
// Values, when present, are the editable fields the action changed; they are
// merged into the character's current values.
type RulesResult struct {
	RequestID string           `json:"requestId"`
	Label     string           `json:"label"`
	Lines     []string         `json:"lines"`
	Rolls     []ChatActionRoll `json:"rolls"`
	Values    json.RawMessage  `json:"values,omitempty"`
	Error     string           `json:"error,omitempty"`
}

// RulesFailed tells the player that their action did not run.
type RulesFailed struct {
	RequestID string `json:"requestId"`
	Message   string `json:"message"`
}
