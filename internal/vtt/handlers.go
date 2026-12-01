package vtt

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"

	"github.com/balfag/ttrpg-core/internal/dice"
	"github.com/balfag/ttrpg-core/internal/ws"
	"github.com/balfag/ttrpg-core/internal/ws/protocol"
)

// Register adds the scene.*, token.*, fog.*, drawing.*, wall.*, combat.*, ping and ruler handlers to hub; roller
// rolls the initiative.
func Register(hub *ws.Hub, s *Service, roller dice.Roller) {
	h := &handlers{s: s, roller: roller}
	for t, fn := range map[string]ws.Handler{
		protocol.TypeSceneCreate:   h.create,
		protocol.TypeSceneUpdate:   h.update,
		protocol.TypeSceneDelete:   h.delete,
		protocol.TypeSceneReorder:  h.reorder,
		protocol.TypeSceneActivate: h.activate,
		protocol.TypeSceneView:     h.view,
	} {
		hub.Handle(t, fn, ws.HandlerOptions{})
	}
	for t, fn := range map[string]ws.Handler{
		protocol.TypeTokenCreate: h.tokenCreate,
		protocol.TypeTokenUpdate: h.tokenUpdate,
		protocol.TypeTokenMove:   h.tokenMove,
		protocol.TypeTokenDelete: h.tokenDelete,
	} {
		hub.Handle(t, fn, ws.HandlerOptions{})
	}
	for t, fn := range map[string]ws.Handler{
		protocol.TypeFogSet:      h.fogSet,
		protocol.TypeFogReveal:   h.fogReveal,
		protocol.TypeFogHide:     h.fogHide,
		protocol.TypeFogReset:    h.fogReset,
		protocol.TypeFogForget:   h.fogForget,
		protocol.TypeLightCreate: h.lightCreate,
		protocol.TypeLightUpdate: h.lightUpdate,
		protocol.TypeLightDelete: h.lightDelete,
	} {
		hub.Handle(t, fn, ws.HandlerOptions{})
	}
	for t, fn := range map[string]ws.Handler{
		protocol.TypeCombatStart:          h.combatStart,
		protocol.TypeCombatEnd:            h.combatEnd,
		protocol.TypeCombatAdd:            h.combatAdd,
		protocol.TypeCombatRemove:         h.combatRemove,
		protocol.TypeCombatSetInitiative:  h.combatSetInitiative,
		protocol.TypeCombatRollInitiative: h.combatRollInitiative,
		protocol.TypeCombatSetHidden:      h.combatSetHidden,
		protocol.TypeCombatNext:           h.combatNext,
		protocol.TypeCombatPrev:           h.combatPrev,
	} {
		hub.Handle(t, fn, ws.HandlerOptions{})
	}
	for t, fn := range map[string]ws.Handler{
		protocol.TypeDrawingCreate: h.drawingCreate,
		protocol.TypeDrawingUpdate: h.drawingUpdate,
		protocol.TypeDrawingDelete: h.drawingDelete,
		protocol.TypeWallCreate:    h.wallCreate,
		protocol.TypeWallUpdate:    h.wallUpdate,
		protocol.TypeWallDelete:    h.wallDelete,
	} {
		hub.Handle(t, fn, ws.HandlerOptions{})
	}
	// Dragging is frequent and has no reply: over the limit it is just dropped.
	hub.Handle(protocol.TypeTokenDrag, h.tokenDrag, ws.HandlerOptions{RatePerSec: 30, Silent: true})
	// Pings and rulers are transient: over the limit they are dropped, errors are not sent.
	hub.Handle(protocol.TypePingPlace, h.pingPlace, ws.HandlerOptions{RatePerSec: 5, Silent: true})
	hub.Handle(protocol.TypeRulerUpdate, h.rulerUpdate, ws.HandlerOptions{RatePerSec: 30, Silent: true})
	hub.Handle(protocol.TypeRulerClear, h.rulerClear, ws.HandlerOptions{})
}

type handlers struct {
	s      *Service
	roller dice.Roller
}

// decode reads the data of a command strictly: unknown fields are an error.
func decode(cmd ws.Command, dst any) error {
	if len(cmd.D) == 0 {
		return ws.Errorf(protocol.CodeBadRequest, "%s needs data", cmd.T)
	}
	dec := json.NewDecoder(bytes.NewReader(cmd.D))
	dec.DisallowUnknownFields()
	if err := dec.Decode(dst); err != nil {
		return ws.Errorf(protocol.CodeBadRequest, "invalid data of %s", cmd.T)
	}
	return nil
}

// gmOnly checks the right to run a scene command; players get forbidden.
func gmOnly(cmd ws.Command) error {
	if !cmd.Viewer.IsGM {
		return ws.Errorf(protocol.CodeForbidden, "only the gm can do this")
	}
	return nil
}

// commandError turns a service error into the reply of the command.
func commandError(err error) error {
	switch {
	case err == nil:
		return nil
	case errors.Is(err, ErrNotFound):
		return ws.Errorf(protocol.CodeNotFound, "not found")
	case errors.Is(err, ErrInvalid):
		return ws.Errorf(protocol.CodeBadRequest, "%s", err.Error())
	case errors.Is(err, ErrConflict):
		return ws.Errorf(protocol.CodeConflict, "%s", err.Error())
	}
	return err // an unexpected failure: the dispatcher answers internal
}

// toGM is the renderer of an event only the GM sees; players get sync.noop.
func toGM(t string, d any) ws.Renderer {
	return func(v ws.Viewer) (string, any, bool) { return t, d, v.IsGM }
}

func scenesChanged(scenes []protocol.SceneListItem) ws.Renderer {
	return toGM(protocol.TypeScenesChanged, protocol.ScenesChanged{Scenes: scenes})
}

// sceneChanged shows the GM every change and a player only that of the scene
// that was active when it changed.
func sceneChanged(scene protocol.SceneView, wasActive bool) ws.Renderer {
	d := protocol.SceneChanged{Scene: scene.Info()}
	return func(v ws.Viewer) (string, any, bool) {
		return protocol.TypeSceneChanged, d, v.IsGM || wasActive
	}
}

// sceneActivated gives everyone the new active scene with the tokens they may
// see; scene holds all of them and is not changed.
func sceneActivated(scene protocol.SceneView) ws.Renderer {
	return func(v ws.Viewer) (string, any, bool) {
		return protocol.TypeSceneActivated, protocol.SceneActivated{Scene: sceneFor(scene, v, stateOf(scene, true))}, true
	}
}

func (h *handlers) create(ctx context.Context, cmd ws.Command, em ws.Emitter) (any, error) {
	if err := gmOnly(cmd); err != nil {
		return nil, err
	}
	var in protocol.SceneCreate
	if err := decode(cmd, &in); err != nil {
		return nil, err
	}
	res, err := h.s.CreateScene(ctx, cmd.CampaignID, in)
	if err != nil {
		return nil, commandError(err)
	}
	em.Emit(scenesChanged(res.Scenes))
	if res.Activated != nil {
		em.Emit(sceneActivated(*res.Activated))
		if err := h.emitSceneCombat(ctx, cmd.CampaignID, res.Activated.ID, em); err != nil {
			return nil, err
		}
	}
	return protocol.SceneCreateAck{SceneID: res.SceneID}, nil
}

func (h *handlers) update(ctx context.Context, cmd ws.Command, em ws.Emitter) (any, error) {
	if err := gmOnly(cmd); err != nil {
		return nil, err
	}
	var in protocol.SceneUpdate
	if err := decode(cmd, &in); err != nil {
		return nil, err
	}
	res, err := h.s.UpdateScene(ctx, cmd.CampaignID, in)
	if err != nil {
		return nil, commandError(err)
	}
	em.Emit(sceneChanged(res.Scene, res.WasActive))
	return nil, nil
}

func (h *handlers) delete(ctx context.Context, cmd ws.Command, em ws.Emitter) (any, error) {
	if err := gmOnly(cmd); err != nil {
		return nil, err
	}
	var in protocol.SceneRef
	if err := decode(cmd, &in); err != nil {
		return nil, err
	}
	scenes, err := h.s.DeleteScene(ctx, cmd.CampaignID, in.SceneID)
	if err != nil {
		return nil, commandError(err)
	}
	em.Emit(scenesChanged(scenes))
	return nil, nil
}

func (h *handlers) reorder(ctx context.Context, cmd ws.Command, em ws.Emitter) (any, error) {
	if err := gmOnly(cmd); err != nil {
		return nil, err
	}
	var in protocol.SceneReorder
	if err := decode(cmd, &in); err != nil {
		return nil, err
	}
	scenes, err := h.s.ReorderScenes(ctx, cmd.CampaignID, in.SceneIDs)
	if err != nil {
		return nil, commandError(err)
	}
	em.Emit(scenesChanged(scenes))
	return nil, nil
}

func (h *handlers) activate(ctx context.Context, cmd ws.Command, em ws.Emitter) (any, error) {
	if err := gmOnly(cmd); err != nil {
		return nil, err
	}
	var in protocol.SceneRef
	if err := decode(cmd, &in); err != nil {
		return nil, err
	}
	scene, err := h.s.ActivateScene(ctx, cmd.CampaignID, in.SceneID)
	if err != nil {
		return nil, commandError(err)
	}
	em.Emit(sceneActivated(scene))
	if err := h.emitSceneCombat(ctx, cmd.CampaignID, scene.ID, em); err != nil {
		return nil, err
	}
	return nil, nil
}

// emitSceneCombat sends the fight of a freshly activated scene, if it has one.
func (h *handlers) emitSceneCombat(ctx context.Context, campaignID, sceneID string, em ws.Emitter) error {
	res, err := h.s.SceneCombat(ctx, campaignID, sceneID)
	if err != nil {
		return err
	}
	if res != nil {
		em.Emit(combatChanged(*res))
	}
	return nil
}

func (h *handlers) view(ctx context.Context, cmd ws.Command, _ ws.Emitter) (any, error) {
	if err := gmOnly(cmd); err != nil {
		return nil, err
	}
	var in protocol.SceneRef
	if err := decode(cmd, &in); err != nil {
		return nil, err
	}
	scene, err := h.s.ViewScene(ctx, cmd.CampaignID, in.SceneID)
	if err != nil {
		return nil, commandError(err)
	}
	return protocol.SceneViewAck{Scene: scene}, nil
}

// tokenChanged shows the GM every change. A player gets it only for the active
// scene: the token as the player may see it, or token.removed when the change
// hid it. The token and the scene state are those of the moment of the change.
func tokenChanged(t protocol.Token, st sceneState) ws.Renderer {
	return func(v ws.Viewer) (string, any, bool) {
		switch {
		case v.IsGM:
			return protocol.TypeTokenChanged, protocol.TokenChanged{Token: t}, true
		case !st.Active:
			return "", nil, false
		case TokenVisible(t, v, st):
			return protocol.TypeTokenChanged, protocol.TokenChanged{Token: RenderToken(t, v), Tokens: seenList(v, st)}, true
		}
		return protocol.TypeTokenRemoved, protocol.TokenRemoved{TokenID: t.ID, Tokens: seenList(v, st)}, true
	}
}

// tokenRemoved tells the GM always and a player when the scene is active, even
// if the player never saw the token: the client ignores an unknown id.
func tokenRemoved(tokenID string, st sceneState) ws.Renderer {
	return func(v ws.Viewer) (string, any, bool) {
		return protocol.TypeTokenRemoved, protocol.TokenRemoved{TokenID: tokenID, Tokens: seenList(v, st)}, v.IsGM || st.Active
	}
}

// mayMove is the right to move a token: the GM any; a player a token they own,
// which is not locked, on the active scene. A token the player cannot see is
// reported as not found.
func mayMove(v ws.Viewer) func(protocol.Token, sceneState) error {
	return func(t protocol.Token, st sceneState) error {
		switch {
		case v.IsGM:
			return nil
		case !TokenVisible(t, v, st):
			return ErrNotFound
		case !owns(t, v) || t.Locked || !st.Active:
			return ws.Errorf(protocol.CodeForbidden, "you cannot move this token")
		}
		return nil
	}
}

func (h *handlers) tokenCreate(ctx context.Context, cmd ws.Command, em ws.Emitter) (any, error) {
	if err := gmOnly(cmd); err != nil {
		return nil, err
	}
	var in protocol.TokenCreate
	if err := decode(cmd, &in); err != nil {
		return nil, err
	}
	res, err := h.s.CreateToken(ctx, cmd.CampaignID, in)
	if err != nil {
		return nil, commandError(err)
	}
	em.Emit(tokenChanged(res.Token, res.State))
	return protocol.TokenCreateAck{TokenID: res.Token.ID}, nil
}

func (h *handlers) tokenUpdate(ctx context.Context, cmd ws.Command, em ws.Emitter) (any, error) {
	if err := gmOnly(cmd); err != nil {
		return nil, err
	}
	var in protocol.TokenUpdate
	if err := decode(cmd, &in); err != nil {
		return nil, err
	}
	res, err := h.s.UpdateToken(ctx, cmd.CampaignID, in)
	if err != nil {
		return nil, commandError(err)
	}
	em.Emit(tokenChanged(res.Token, res.State))
	return nil, nil
}

func (h *handlers) tokenMove(ctx context.Context, cmd ws.Command, em ws.Emitter) (any, error) {
	var in protocol.TokenMove
	if err := decode(cmd, &in); err != nil {
		return nil, err
	}
	res, err := h.s.MoveToken(ctx, cmd.CampaignID, in, mayMove(cmd.Viewer))
	if err != nil {
		return nil, commandError(err)
	}
	em.Emit(tokenChanged(res.Token, res.State))
	return nil, nil
}

// tokenDrag shows a drag in progress to those who see the token. Nothing is
// stored and no reply is sent, whatever is wrong with the command.
func (h *handlers) tokenDrag(ctx context.Context, cmd ws.Command, em ws.Emitter) (any, error) {
	var in protocol.TokenMove
	if err := decode(cmd, &in); err != nil {
		return nil, nil
	}
	res, ok, err := h.s.CheckDrag(ctx, cmd.CampaignID, in, mayMove(cmd.Viewer))
	if err != nil || !ok {
		return nil, nil
	}
	// Seen where it is dragged to, as it will be seen when dropped there.
	at := res.Token
	at.X, at.Y = in.X, in.Y
	em.Transient(protocol.TypeTokenDragging, in, func(v ws.Viewer) bool {
		return TokenVisible(at, v, res.State)
	})
	return nil, nil
}

func (h *handlers) tokenDelete(ctx context.Context, cmd ws.Command, em ws.Emitter) (any, error) {
	if err := gmOnly(cmd); err != nil {
		return nil, err
	}
	var in protocol.TokenRef
	if err := decode(cmd, &in); err != nil {
		return nil, err
	}
	res, err := h.s.DeleteToken(ctx, cmd.CampaignID, in.TokenID)
	if err != nil {
		return nil, commandError(err)
	}
	em.Emit(tokenRemoved(res.Token.ID, res.State))
	if res.Combat != nil {
		em.Emit(combatChanged(*res.Combat)) // the fight lost a participant, maybe the turn
	}
	return nil, nil
}

// fogChanged shows the GM the fog. A player gets it for the active scene only,
// with all the tokens of the scene they see now (a possibly empty list), which
// replaces their own; there are no token.changed or token.removed for it.
func fogChanged(res FogResult) ws.Renderer {
	st := sceneState{Active: res.Active, Fog: res.Fog, Walls: res.Walls, Lights: res.Lights, Tokens: res.Tokens, Cell: res.Cell}
	return func(v ws.Viewer) (string, any, bool) {
		d := protocol.FogChanged{SceneID: res.SceneID, Fog: res.Fog}
		switch {
		case v.IsGM:
		case !st.Active:
			return "", nil, false
		default:
			d.Tokens = visibleTokens(res.Tokens, v, st)
		}
		return protocol.TypeFogChanged, d, true
	}
}

func (h *handlers) fogSet(ctx context.Context, cmd ws.Command, em ws.Emitter) (any, error) {
	if err := gmOnly(cmd); err != nil {
		return nil, err
	}
	var in protocol.FogSet
	if err := decode(cmd, &in); err != nil {
		return nil, err
	}
	res, err := h.s.SetFog(ctx, cmd.CampaignID, in)
	if err != nil {
		return nil, commandError(err)
	}
	em.Emit(fogChanged(res))
	return nil, nil
}

func (h *handlers) fogReveal(ctx context.Context, cmd ws.Command, em ws.Emitter) (any, error) {
	return h.fogShape(ctx, cmd, em, "reveal")
}

func (h *handlers) fogHide(ctx context.Context, cmd ws.Command, em ws.Emitter) (any, error) {
	return h.fogShape(ctx, cmd, em, "hide")
}

func (h *handlers) fogShape(ctx context.Context, cmd ws.Command, em ws.Emitter, op string) (any, error) {
	if err := gmOnly(cmd); err != nil {
		return nil, err
	}
	var in protocol.FogShape
	if err := decode(cmd, &in); err != nil {
		return nil, err
	}
	res, err := h.s.AddFogOp(ctx, cmd.CampaignID, op, in)
	if err != nil {
		return nil, commandError(err)
	}
	em.Emit(fogChanged(res))
	return nil, nil
}

func (h *handlers) fogReset(ctx context.Context, cmd ws.Command, em ws.Emitter) (any, error) {
	if err := gmOnly(cmd); err != nil {
		return nil, err
	}
	var in protocol.SceneRef
	if err := decode(cmd, &in); err != nil {
		return nil, err
	}
	res, err := h.s.ResetFog(ctx, cmd.CampaignID, in.SceneID)
	if err != nil {
		return nil, commandError(err)
	}
	em.Emit(fogChanged(res))
	return nil, nil
}

// lightsChanged shows lights to the GM always and to players on the active
// scene, with what they see after it when the scene has vision.
func lightsChanged(res LightsResult) ws.Renderer {
	return func(v ws.Viewer) (string, any, bool) {
		d := protocol.LightsChanged{SceneID: res.SceneID, Lights: res.Lights}
		if res.Active {
			d.Tokens = seenList(v, res.State)
		}
		return protocol.TypeLightsChanged, d, v.IsGM || res.Active
	}
}

func lightsRemoved(res LightsResult) ws.Renderer {
	return func(v ws.Viewer) (string, any, bool) {
		d := protocol.LightsRemoved{SceneID: res.SceneID, LightIDs: []string{}}
		for _, l := range res.Lights {
			d.LightIDs = append(d.LightIDs, l.ID)
		}
		if res.Active {
			d.Tokens = seenList(v, res.State)
		}
		return protocol.TypeLightsRemoved, d, v.IsGM || res.Active
	}
}

func (h *handlers) lightCreate(ctx context.Context, cmd ws.Command, em ws.Emitter) (any, error) {
	if err := gmOnly(cmd); err != nil {
		return nil, err
	}
	var in protocol.LightCreate
	if err := decode(cmd, &in); err != nil {
		return nil, err
	}
	res, err := h.s.CreateLight(ctx, cmd.CampaignID, in)
	if err != nil {
		return nil, commandError(err)
	}
	em.Emit(lightsChanged(res))
	return protocol.LightCreateAck{LightID: res.Lights[0].ID}, nil
}

func (h *handlers) lightUpdate(ctx context.Context, cmd ws.Command, em ws.Emitter) (any, error) {
	if err := gmOnly(cmd); err != nil {
		return nil, err
	}
	var in protocol.LightUpdate
	if err := decode(cmd, &in); err != nil {
		return nil, err
	}
	res, err := h.s.UpdateLight(ctx, cmd.CampaignID, in)
	if err != nil {
		return nil, commandError(err)
	}
	em.Emit(lightsChanged(res))
	return nil, nil
}

func (h *handlers) lightDelete(ctx context.Context, cmd ws.Command, em ws.Emitter) (any, error) {
	if err := gmOnly(cmd); err != nil {
		return nil, err
	}
	var in protocol.LightRef
	if err := decode(cmd, &in); err != nil {
		return nil, err
	}
	res, err := h.s.DeleteLight(ctx, cmd.CampaignID, in.LightID)
	if err != nil {
		return nil, commandError(err)
	}
	em.Emit(lightsRemoved(res))
	return nil, nil
}

func (h *handlers) fogForget(ctx context.Context, cmd ws.Command, em ws.Emitter) (any, error) {
	if err := gmOnly(cmd); err != nil {
		return nil, err
	}
	var in protocol.SceneRef
	if err := decode(cmd, &in); err != nil {
		return nil, err
	}
	res, err := h.s.ForgetFog(ctx, cmd.CampaignID, in.SceneID)
	if err != nil {
		return nil, commandError(err)
	}
	em.Emit(fogChanged(res))
	return nil, nil
}

// drawingChanged shows the GM every drawing change and a player only that of
// the scene that was active when it changed.
func drawingChanged(res DrawingResult) ws.Renderer {
	d := protocol.DrawingChanged{Drawing: res.Drawing}
	note := res.Drawing.Layer == "gm"
	return func(v ws.Viewer) (string, any, bool) {
		return protocol.TypeDrawingChanged, d, v.IsGM || (res.Active && !note)
	}
}

func drawingRemoved(res DrawingResult) ws.Renderer {
	d := protocol.DrawingRef{DrawingID: res.Drawing.ID}
	note := res.Drawing.Layer == "gm"
	return func(v ws.Viewer) (string, any, bool) {
		return protocol.TypeDrawingRemoved, d, v.IsGM || (res.Active && !note)
	}
}

// needPlayer refuses a caller without a player (a GM outside a game).
func needPlayer(cmd ws.Command) error {
	if cmd.Viewer.PlayerID == "" {
		return ws.Errorf(protocol.CodeForbidden, "only a participant can do this")
	}
	return nil
}

func (h *handlers) drawingCreate(ctx context.Context, cmd ws.Command, em ws.Emitter) (any, error) {
	if err := needPlayer(cmd); err != nil {
		return nil, err
	}
	var in protocol.DrawingCreate
	if err := decode(cmd, &in); err != nil {
		return nil, err
	}
	res, err := h.s.CreateDrawing(ctx, cmd.CampaignID, cmd.Viewer, in)
	if err != nil {
		return nil, commandError(err)
	}
	em.Emit(drawingChanged(res))
	return protocol.DrawingCreateAck{DrawingID: res.Drawing.ID}, nil
}

func (h *handlers) drawingUpdate(ctx context.Context, cmd ws.Command, em ws.Emitter) (any, error) {
	if err := needPlayer(cmd); err != nil {
		return nil, err
	}
	var in protocol.DrawingUpdate
	if err := decode(cmd, &in); err != nil {
		return nil, err
	}
	res, err := h.s.UpdateDrawing(ctx, cmd.CampaignID, cmd.Viewer, in)
	if err != nil {
		return nil, commandError(err)
	}
	em.Emit(drawingChanged(res))
	return nil, nil
}

func (h *handlers) drawingDelete(ctx context.Context, cmd ws.Command, em ws.Emitter) (any, error) {
	if err := needPlayer(cmd); err != nil {
		return nil, err
	}
	var in protocol.DrawingRef
	if err := decode(cmd, &in); err != nil {
		return nil, err
	}
	res, err := h.s.DeleteDrawing(ctx, cmd.CampaignID, cmd.Viewer, in.DrawingID)
	if err != nil {
		return nil, commandError(err)
	}
	em.Emit(drawingRemoved(res))
	return nil, nil
}

// transientScene checks that the caller may point or measure on the scene and
// returns who gets the result: the GM always, a player when the scene is active.
func (h *handlers) transientScene(ctx context.Context, cmd ws.Command, sceneID string) (func(ws.Viewer) bool, error) {
	if err := needPlayer(cmd); err != nil {
		return nil, err
	}
	active, err := h.s.SceneActive(ctx, cmd.CampaignID, sceneID)
	if err != nil {
		return nil, commandError(err)
	}
	if !cmd.Viewer.IsGM && !active {
		return nil, errPlayerScene()
	}
	return func(v ws.Viewer) bool { return v.IsGM || active }, nil
}

// pingPlace shows a ping on the scene. Nothing is stored.
func (h *handlers) pingPlace(ctx context.Context, cmd ws.Command, em ws.Emitter) (any, error) {
	var in protocol.PingPlace
	if err := decode(cmd, &in); err != nil {
		return nil, err
	}
	if in.Focus && !cmd.Viewer.IsGM {
		return nil, ws.Errorf(protocol.CodeForbidden, "only the gm can move the cameras")
	}
	if !validCoord(in.X, in.Y) {
		return nil, ws.Errorf(protocol.CodeBadRequest, "x and y must be within ±%d", maxCoord)
	}
	to, err := h.transientScene(ctx, cmd, in.SceneID)
	if err != nil {
		return nil, err
	}
	em.Transient(protocol.TypePingShown, protocol.PingShown{
		PlayerID: cmd.Viewer.PlayerID, SceneID: in.SceneID, X: in.X, Y: in.Y, Focus: in.Focus,
	}, to)
	return nil, nil
}

// rulerUpdate shows the ruler of the caller. Nothing is stored.
func (h *handlers) rulerUpdate(ctx context.Context, cmd ws.Command, em ws.Emitter) (any, error) {
	var in protocol.RulerUpdate
	if err := decode(cmd, &in); err != nil {
		return nil, err
	}
	if !validRulerPoints(in.Points) {
		return nil, ws.Errorf(protocol.CodeBadRequest, "a ruler has 1..%d points within ±%d", maxRulerPoints, maxCoord)
	}
	return nil, h.showRuler(ctx, cmd, em, in)
}

// rulerClear removes the ruler of the caller.
func (h *handlers) rulerClear(ctx context.Context, cmd ws.Command, em ws.Emitter) (any, error) {
	var in protocol.SceneRef
	if err := decode(cmd, &in); err != nil {
		return nil, err
	}
	return nil, h.showRuler(ctx, cmd, em, protocol.RulerUpdate{SceneID: in.SceneID, Points: [][2]float64{}})
}

func (h *handlers) showRuler(ctx context.Context, cmd ws.Command, em ws.Emitter, in protocol.RulerUpdate) error {
	to, err := h.transientScene(ctx, cmd, in.SceneID)
	if err != nil {
		return err
	}
	em.Transient(protocol.TypeRulerShown, protocol.RulerShown{PlayerID: cmd.Viewer.PlayerID, SceneID: in.SceneID, Points: in.Points}, to)
	return nil
}

// wallsChanged shows the GM every wall change and a player those of the
// scene that was active when they changed.
func wallsChanged(res WallsResult) ws.Renderer {
	return func(v ws.Viewer) (string, any, bool) {
		d := protocol.WallsChanged{SceneID: res.SceneID, Walls: res.Walls}
		if res.Active {
			d.Tokens = seenList(v, res.State)
		}
		return protocol.TypeWallsChanged, d, v.IsGM || res.Active
	}
}

func wallsRemoved(res WallsResult) ws.Renderer {
	d := protocol.WallsRemoved{SceneID: res.SceneID, WallIDs: make([]string, 0, len(res.Walls))}
	for _, w := range res.Walls {
		d.WallIDs = append(d.WallIDs, w.ID)
	}
	return func(v ws.Viewer) (string, any, bool) {
		d := d
		if res.Active {
			d.Tokens = seenList(v, res.State)
		}
		return protocol.TypeWallsRemoved, d, v.IsGM || res.Active
	}
}

func (h *handlers) wallCreate(ctx context.Context, cmd ws.Command, em ws.Emitter) (any, error) {
	if err := gmOnly(cmd); err != nil {
		return nil, err
	}
	var in protocol.WallCreate
	if err := decode(cmd, &in); err != nil {
		return nil, err
	}
	res, err := h.s.CreateWalls(ctx, cmd.CampaignID, in)
	if err != nil {
		return nil, commandError(err)
	}
	em.Emit(wallsChanged(res))
	ack := protocol.WallCreateAck{WallIDs: make([]string, 0, len(res.Walls))}
	for _, w := range res.Walls {
		ack.WallIDs = append(ack.WallIDs, w.ID)
	}
	return ack, nil
}

func (h *handlers) wallUpdate(ctx context.Context, cmd ws.Command, em ws.Emitter) (any, error) {
	if err := needPlayer(cmd); err != nil {
		return nil, err
	}
	var in protocol.WallUpdate
	if err := decode(cmd, &in); err != nil {
		return nil, err
	}
	res, err := h.s.UpdateWall(ctx, cmd.CampaignID, cmd.Viewer, in)
	if err != nil {
		return nil, commandError(err)
	}
	em.Emit(wallsChanged(res))
	return nil, nil
}

func (h *handlers) wallDelete(ctx context.Context, cmd ws.Command, em ws.Emitter) (any, error) {
	if err := gmOnly(cmd); err != nil {
		return nil, err
	}
	var in protocol.WallDelete
	if err := decode(cmd, &in); err != nil {
		return nil, err
	}
	res, err := h.s.DeleteWalls(ctx, cmd.CampaignID, in)
	if err != nil {
		return nil, commandError(err)
	}
	em.Emit(wallsRemoved(res))
	return nil, nil
}
