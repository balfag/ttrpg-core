package character

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"sync"
	"time"

	"github.com/balfag/ttrpg-core/internal/chat"
	"github.com/balfag/ttrpg-core/internal/id"
	"github.com/balfag/ttrpg-core/internal/ws"
	"github.com/balfag/ttrpg-core/internal/ws/protocol"
)

// Limits of the rules relay.
const (
	maxSheetBytes = 48 * 1024
	// pendingTTL is how long a run waits for the GM's client.
	pendingTTL       = 30 * time.Second
	maxPendingPlayer = 10
	maxActionIDLen   = 64
)

// Rules relays the work of the game system between players and the GM's
// client, the only place its scripts run (ADR-0016). It also fills the
// characters and the sheet of sync.snapshot.
type Rules struct {
	chars *Service
	chat  *chat.Service
	hub   *ws.Hub
	now   func() time.Time

	mu      sync.Mutex
	sheet   *protocol.RulesSheet // of sheetOf; nil until the GM's client says
	sheetOf string               // campaign id
	pending map[string]pending   // by request id
}

// pending is a run sent to the GM's client and not answered yet.
type pending struct {
	campaignID string
	playerID   string
	character  Character
	actionID   string
	// combatantID is set for an initiative roll: no chat, no sheet changes.
	combatantID string
	at          time.Time
}

// Register adds the character and rules commands to hub and returns the
// relay, which is also the snapshot source of characters.
func Register(hub *ws.Hub, chars *Service, chatSvc *chat.Service) *Rules {
	r := &Rules{chars: chars, chat: chatSvc, hub: hub, now: time.Now, pending: make(map[string]pending)}
	hub.Handle(protocol.TypeCharacterCreate, r.create, ws.HandlerOptions{RatePerSec: 2})
	hub.Handle(protocol.TypeCharacterUpdate, r.update, ws.HandlerOptions{RatePerSec: 10})
	hub.Handle(protocol.TypeCharacterDelete, r.remove, ws.HandlerOptions{RatePerSec: 2})
	hub.Handle(protocol.TypeCharacterAction, r.action, ws.HandlerOptions{RatePerSec: 5})
	hub.Handle(protocol.TypeCharacterComputed, r.computed, ws.HandlerOptions{})
	hub.Handle(protocol.TypeRulesHost, r.host, ws.HandlerOptions{RatePerSec: 2})
	hub.Handle(protocol.TypeRulesResult, r.result, ws.HandlerOptions{})
	hub.AddSnapshotSource(r)
	return r
}

// Info is the protocol form of c.
func Info(c Character) protocol.Character {
	out := protocol.Character{
		ID: c.ID, CampaignID: c.CampaignID, SystemID: c.SystemID, Name: c.Name,
		Values: c.Values, Computed: c.Computed,
		CreatedAt: c.CreatedAt.UnixMilli(), UpdatedAt: c.UpdatedAt.UnixMilli(),
	}
	if len(out.Computed) == 0 {
		out.Computed = json.RawMessage(`{}`)
	}
	if c.OwnerPlayerID != "" {
		owner := c.OwnerPlayerID
		out.OwnerPlayerID = &owner
	}
	return out
}

// sees reports whether v may see a character owned by owner.
func sees(v ws.Viewer, owner string) bool {
	return v.IsGM || (owner != "" && v.PlayerID == owner)
}

// Changed is the event of a created or changed character: the GM and the
// owner get it; previousOwner, when the owner changed, gets it as removed.
func Changed(c Character, previousOwner string) ws.Renderer {
	info := Info(c)
	return func(v ws.Viewer) (string, any, bool) {
		switch {
		case sees(v, c.OwnerPlayerID):
			return protocol.TypeCharacterChanged, info, true
		case previousOwner != "" && v.PlayerID == previousOwner:
			return protocol.TypeCharacterRemoved, protocol.CharacterRef{ID: c.ID}, true
		}
		return "", nil, false
	}
}

// Removed is the event of a deleted character of owner.
func Removed(characterID, owner string) ws.Renderer {
	return func(v ws.Viewer) (string, any, bool) {
		if !sees(v, owner) {
			return "", nil, false
		}
		return protocol.TypeCharacterRemoved, protocol.CharacterRef{ID: characterID}, true
	}
}

// FillSnapshot implements ws.SnapshotSource.
func (r *Rules) FillSnapshot(ctx context.Context, v ws.Viewer, campaignID string, t *protocol.SnapshotTable) error {
	var (
		list []Character
		err  error
	)
	switch {
	case v.IsGM:
		list, err = r.chars.List(ctx, campaignID)
	case v.PlayerID != "":
		list, err = r.chars.ListOwned(ctx, campaignID, v.PlayerID)
	}
	if err != nil {
		return err
	}
	t.Characters = make([]protocol.Character, 0, len(list))
	for _, c := range list {
		t.Characters = append(t.Characters, Info(c))
	}
	r.mu.Lock()
	if r.sheetOf == campaignID && r.sheet != nil {
		sheet := *r.sheet
		t.Sheet = &sheet
	}
	r.mu.Unlock()
	return nil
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

func commandError(err error) error {
	switch {
	case errors.Is(err, ErrNotFound):
		return ws.Errorf(protocol.CodeNotFound, "not found")
	case errors.Is(err, ErrInvalid):
		return ws.Errorf(protocol.CodeBadRequest, "%s", err.Error())
	}
	return err
}

func onlyGM(cmd ws.Command) error {
	if !cmd.Viewer.IsGM {
		return ws.Errorf(protocol.CodeForbidden, "only the GM's client can do this")
	}
	return nil
}

// own returns the character of the command's campaign that the author may
// change: the GM any, a player their own.
func (r *Rules) own(ctx context.Context, cmd ws.Command, characterID string) (Character, error) {
	c, err := r.chars.Get(ctx, characterID)
	if err != nil {
		return Character{}, commandError(err)
	}
	if c.CampaignID != cmd.CampaignID || !sees(cmd.Viewer, c.OwnerPlayerID) {
		return Character{}, ws.Errorf(protocol.CodeNotFound, "not found")
	}
	return c, nil
}

func (r *Rules) create(ctx context.Context, cmd ws.Command, em ws.Emitter) (any, error) {
	if cmd.Viewer.PlayerID == "" && !cmd.Viewer.IsGM {
		return nil, ws.Errorf(protocol.CodeForbidden, "only a participant of the campaign can do this")
	}
	var in protocol.CharacterCreate
	if err := decode(cmd, &in); err != nil {
		return nil, err
	}
	system, err := r.chars.CampaignSystem(ctx, cmd.CampaignID)
	if err != nil {
		return nil, commandError(err)
	}
	if system == "" {
		return nil, ws.Errorf(protocol.CodeConflict, "the campaign has no game system")
	}
	owner := cmd.Viewer.PlayerID
	if cmd.Viewer.IsGM {
		owner = ""
	}
	c, err := r.chars.Create(ctx, cmd.CampaignID, system, owner, in.Name, in.Values)
	if err != nil {
		return nil, commandError(err)
	}
	em.Emit(Changed(c, ""))
	return Info(c), nil
}

func (r *Rules) update(ctx context.Context, cmd ws.Command, em ws.Emitter) (any, error) {
	var in protocol.CharacterUpdate
	if err := decode(cmd, &in); err != nil {
		return nil, err
	}
	if _, err := r.own(ctx, cmd, in.ID); err != nil {
		return nil, err
	}
	c, err := r.chars.Update(ctx, in.ID, in.Name, in.Values)
	if err != nil {
		return nil, commandError(err)
	}
	em.Emit(Changed(c, ""))
	return nil, nil
}

func (r *Rules) remove(ctx context.Context, cmd ws.Command, em ws.Emitter) (any, error) {
	var in protocol.CharacterRef
	if err := decode(cmd, &in); err != nil {
		return nil, err
	}
	c, err := r.own(ctx, cmd, in.ID)
	if err != nil {
		return nil, err
	}
	if err := r.chars.Delete(ctx, c.ID); err != nil {
		return nil, commandError(err)
	}
	em.Emit(Removed(c.ID, c.OwnerPlayerID))
	return nil, nil
}

func (r *Rules) computed(ctx context.Context, cmd ws.Command, em ws.Emitter) (any, error) {
	if err := onlyGM(cmd); err != nil {
		return nil, err
	}
	var in protocol.CharacterComputed
	if err := decode(cmd, &in); err != nil {
		return nil, err
	}
	if _, err := r.own(ctx, cmd, in.ID); err != nil {
		return nil, err
	}
	c, stored, err := r.chars.SetComputed(ctx, in.ID, in.UpdatedAt, in.Computed)
	if err != nil {
		return nil, commandError(err)
	}
	if stored {
		em.Emit(Changed(c, ""))
	}
	return nil, nil
}

// host takes the sheet of the GM's game system and shows it to everyone.
func (r *Rules) host(ctx context.Context, cmd ws.Command, em ws.Emitter) (any, error) {
	if err := onlyGM(cmd); err != nil {
		return nil, err
	}
	var in protocol.RulesHost
	if err := decode(cmd, &in); err != nil {
		return nil, err
	}
	if !SystemIDPattern.MatchString(in.SystemID) {
		return nil, ws.Errorf(protocol.CodeBadRequest, "systemId is not a package id")
	}
	var probe map[string]json.RawMessage
	if len(in.Sheet) > maxSheetBytes || json.Unmarshal(in.Sheet, &probe) != nil || probe == nil {
		return nil, ws.Errorf(protocol.CodeBadRequest, "sheet must be a JSON object of at most %d bytes", maxSheetBytes)
	}
	sheet := protocol.RulesSheet(in)
	r.mu.Lock()
	r.sheet, r.sheetOf = &sheet, cmd.CampaignID
	r.mu.Unlock()
	em.EmitAll(protocol.TypeRulesSheet, sheet)
	return nil, nil
}

// action sends a run of a character's action to the GM's client.
func (r *Rules) action(ctx context.Context, cmd ws.Command, em ws.Emitter) (any, error) {
	var in protocol.CharacterAction
	if err := decode(cmd, &in); err != nil {
		return nil, err
	}
	if len(in.CombatantID) > maxActionIDLen {
		return nil, ws.Errorf(protocol.CodeBadRequest, "combatantId must be at most %d characters", maxActionIDLen)
	}
	if in.CombatantID != "" {
		in.ActionID = ""
	} else if in.ActionID == "" || len(in.ActionID) > maxActionIDLen {
		return nil, ws.Errorf(protocol.CodeBadRequest, "actionId must be 1..%d characters", maxActionIDLen)
	}
	c, err := r.own(ctx, cmd, in.ID)
	if err != nil {
		return nil, err
	}
	if in.CombatantID != "" {
		ok, err := r.chars.StandsFor(ctx, in.CombatantID, c.ID)
		if err != nil {
			return nil, err
		}
		if !ok {
			return nil, ws.Errorf(protocol.CodeNotFound, "no combatant of this character")
		}
	}
	r.mu.Lock()
	up := r.sheetOf == cmd.CampaignID && r.sheet != nil && r.sheet.SystemID == c.SystemID
	r.mu.Unlock()
	if !up || !r.hub.GMOnline() {
		return nil, ws.Errorf(protocol.CodeUnavailable, "the GM's rules are not available")
	}

	now := r.now()
	requestID := id.New()
	r.mu.Lock()
	n := 0
	for k, p := range r.pending {
		switch {
		case now.Sub(p.at) > pendingTTL:
			delete(r.pending, k)
		case p.playerID == cmd.Viewer.PlayerID:
			n++
		}
	}
	if n >= maxPendingPlayer {
		r.mu.Unlock()
		return nil, ws.Errorf(protocol.CodeRateLimited, "too many actions are waiting for the GM")
	}
	r.pending[requestID] = pending{
		campaignID: cmd.CampaignID, playerID: cmd.Viewer.PlayerID,
		character: c, actionID: in.ActionID, combatantID: in.CombatantID, at: now,
	}
	r.mu.Unlock()

	em.Transient(protocol.TypeRulesRun, protocol.RulesRun{
		RequestID: requestID, PlayerID: cmd.Viewer.PlayerID, ActionID: in.ActionID,
		CombatantID: in.CombatantID, Character: Info(c),
	}, func(v ws.Viewer) bool { return v.IsGM })
	return protocol.CharacterActionAck{RequestID: requestID}, nil
}

// result posts the outcome of a run to the chat as the player's, or tells
// the player it failed.
func (r *Rules) result(ctx context.Context, cmd ws.Command, em ws.Emitter) (any, error) {
	if err := onlyGM(cmd); err != nil {
		return nil, err
	}
	var in protocol.RulesResult
	if err := decode(cmd, &in); err != nil {
		return nil, err
	}
	r.mu.Lock()
	p, ok := r.pending[in.RequestID]
	delete(r.pending, in.RequestID)
	r.mu.Unlock()
	// Another GM connection has answered already, or the run is too old.
	if !ok || p.campaignID != cmd.CampaignID {
		return nil, nil
	}
	toPlayer := func(v ws.Viewer) bool { return p.playerID != "" && v.PlayerID == p.playerID }
	if in.Error != "" {
		em.Transient(protocol.TypeRulesFailed, protocol.RulesFailed{RequestID: in.RequestID, Message: in.Error}, toPlayer)
		return nil, nil
	}
	fail := func(message string) {
		em.Transient(protocol.TypeRulesFailed, protocol.RulesFailed{RequestID: in.RequestID, Message: message}, toPlayer)
	}
	// An initiative roll: the GM's client sets it on the tracker itself.
	if p.combatantID != "" {
		return nil, nil
	}
	if len(bytes.TrimSpace(in.Values)) > 0 {
		c, err := r.applyChanges(ctx, p.character.ID, in.Values)
		switch {
		case err == nil:
			em.Emit(Changed(c, ""))
		case errors.Is(err, ErrNotFound):
			// Deleted while the action ran: the outcome still goes to the chat.
		case errors.Is(err, ErrInvalid):
			fail(err.Error())
			return nil, commandError(err)
		default:
			fail("internal error")
			return nil, err
		}
	}
	m, err := r.chat.SendAction(ctx, cmd.CampaignID, cmd.GameSessionID, p.playerID, protocol.ChatAction{
		SystemID: p.character.SystemID, ActionID: p.actionID, Label: in.Label,
		Character: p.character.Name, Lines: in.Lines, Rolls: in.Rolls,
	})
	if err != nil {
		fail(err.Error())
		if errors.Is(err, chat.ErrInvalid) {
			return nil, ws.Errorf(protocol.CodeBadRequest, "%s", err.Error())
		}
		return nil, err
	}
	em.Emit(chat.Message(m))
	return nil, nil
}

// applyChanges merges the fields an action changed into the character's
// current values, so edits made while the action ran are kept.
func (r *Rules) applyChanges(ctx context.Context, characterID string, changes json.RawMessage) (Character, error) {
	var delta map[string]json.RawMessage
	if err := json.Unmarshal(changes, &delta); err != nil || delta == nil {
		return Character{}, invalid("values must be a JSON object")
	}
	c, err := r.chars.Get(ctx, characterID)
	if err != nil {
		return Character{}, err
	}
	current := map[string]json.RawMessage{}
	if err := json.Unmarshal(c.Values, &current); err != nil {
		return Character{}, fmt.Errorf("read values: %w", err)
	}
	for k, v := range delta {
		current[k] = v
	}
	merged, err := json.Marshal(current)
	if err != nil {
		return Character{}, err
	}
	return r.chars.Update(ctx, c.ID, c.Name, merged)
}
