package httpapi

import (
	"encoding/json"
	"errors"
	"net/http"
	"strconv"

	"github.com/balfag/ttrpg-core/internal/character"
	"github.com/balfag/ttrpg-core/internal/chat"
	"github.com/balfag/ttrpg-core/internal/game"
	"github.com/balfag/ttrpg-core/internal/ws"
	"github.com/balfag/ttrpg-core/internal/ws/protocol"
)

// maxCharacterBody bounds a character request: values are up to 64 KiB.
const maxCharacterBody = 80 * 1024

// characterJSON is a character as the protocol has it.
type characterJSON = protocol.Character

func newCharacterJSON(c character.Character) characterJSON { return character.Info(c) }

func (a *api) characterError(w http.ResponseWriter, action string, err error) {
	switch {
	case errors.Is(err, character.ErrInvalid):
		writeError(w, http.StatusBadRequest, "bad_request", err.Error())
	case errors.Is(err, character.ErrNotFound):
		writeError(w, http.StatusNotFound, "not_found", "not found")
	default:
		a.internalError(w, action, err)
	}
}

func (a *api) setCampaignSystem(w http.ResponseWriter, r *http.Request) {
	if _, _, ok := a.requireGM(w, r); !ok {
		return
	}
	var req struct {
		SystemID string `json:"systemId"`
	}
	if err := decodeJSON(w, r, &req); err != nil {
		writeError(w, http.StatusBadRequest, "bad_request", "invalid request body")
		return
	}
	id := r.PathValue("id")
	if err := a.d.Chars.SetCampaignSystem(r.Context(), id, req.SystemID); err != nil {
		a.characterError(w, "set campaign system", err)
		return
	}
	c, err := a.d.Game.GetCampaign(r.Context(), id)
	if err != nil {
		a.gameError(w, "get campaign", err)
		return
	}
	writeJSON(w, http.StatusOK, newCampaignJSON(c))
}

func (a *api) listCharacters(w http.ResponseWriter, r *http.Request) {
	if _, _, ok := a.requireGM(w, r); !ok {
		return
	}
	list, err := a.d.Chars.List(r.Context(), r.PathValue("id"))
	if err != nil {
		a.characterError(w, "list characters", err)
		return
	}
	out := make([]characterJSON, 0, len(list))
	for _, c := range list {
		out = append(out, newCharacterJSON(c))
	}
	writeJSON(w, http.StatusOK, out)
}

type characterRequest struct {
	SystemID string          `json:"systemId"`
	Name     string          `json:"name"`
	Values   json.RawMessage `json:"values"`
}

func (a *api) createCharacter(w http.ResponseWriter, r *http.Request) {
	if _, _, ok := a.requireGM(w, r); !ok {
		return
	}
	var req characterRequest
	if err := decodeJSONMax(w, r, &req, maxCharacterBody); err != nil {
		writeError(w, http.StatusBadRequest, "bad_request", "invalid request body")
		return
	}
	c, err := a.d.Chars.Create(r.Context(), r.PathValue("id"), req.SystemID, "", req.Name, req.Values)
	if err != nil {
		a.characterError(w, "create character", err)
		return
	}
	a.d.Hub.EmitToCampaign(c.CampaignID, character.Changed(c, ""))
	writeJSON(w, http.StatusCreated, newCharacterJSON(c))
}

func (a *api) updateCharacter(w http.ResponseWriter, r *http.Request) {
	if _, _, ok := a.requireGM(w, r); !ok {
		return
	}
	var req characterRequest
	if err := decodeJSONMax(w, r, &req, maxCharacterBody); err != nil {
		writeError(w, http.StatusBadRequest, "bad_request", "invalid request body")
		return
	}
	c, err := a.d.Chars.Update(r.Context(), r.PathValue("id"), req.Name, req.Values)
	if err != nil {
		a.characterError(w, "update character", err)
		return
	}
	a.d.Hub.EmitToCampaign(c.CampaignID, character.Changed(c, ""))
	writeJSON(w, http.StatusOK, newCharacterJSON(c))
}

func (a *api) deleteCharacter(w http.ResponseWriter, r *http.Request) {
	if _, _, ok := a.requireGM(w, r); !ok {
		return
	}
	c, err := a.d.Chars.Get(r.Context(), r.PathValue("id"))
	if err == nil {
		err = a.d.Chars.Delete(r.Context(), c.ID)
	}
	if err != nil {
		a.characterError(w, "delete character", err)
		return
	}
	a.d.Hub.EmitToCampaign(c.CampaignID, character.Removed(c.ID, c.OwnerPlayerID))
	w.WriteHeader(http.StatusNoContent)
}

// setCharacterOwner gives a character to a participant, or back to the GM
// with an empty playerId.
func (a *api) setCharacterOwner(w http.ResponseWriter, r *http.Request) {
	if _, _, ok := a.requireGM(w, r); !ok {
		return
	}
	var req struct {
		PlayerID string `json:"playerId"`
	}
	if err := decodeJSON(w, r, &req); err != nil {
		writeError(w, http.StatusBadRequest, "bad_request", "invalid request body")
		return
	}
	before, err := a.d.Chars.Get(r.Context(), r.PathValue("id"))
	if err != nil {
		a.characterError(w, "get character", err)
		return
	}
	c, err := a.d.Chars.SetOwner(r.Context(), before.ID, req.PlayerID)
	if err != nil {
		a.characterError(w, "set character owner", err)
		return
	}
	previous := ""
	if before.OwnerPlayerID != c.OwnerPlayerID {
		previous = before.OwnerPlayerID
	}
	a.d.Hub.EmitToCampaign(c.CampaignID, character.Changed(c, previous))
	writeJSON(w, http.StatusOK, newCharacterJSON(c))
}

// postAction stores the outcome of a sheet action in the campaign chat and
// sends it to the players of the campaign's game, if one is running.
func (a *api) postAction(w http.ResponseWriter, r *http.Request) {
	acc, _, ok := a.requireGM(w, r)
	if !ok {
		return
	}
	var req protocol.ChatAction
	if err := decodeJSONMax(w, r, &req, maxCharacterBody); err != nil {
		writeError(w, http.StatusBadRequest, "bad_request", "invalid request body")
		return
	}
	campaignID := r.PathValue("id")
	c, err := a.d.Game.GetCampaign(r.Context(), campaignID)
	if err != nil {
		a.gameError(w, "get campaign", err)
		return
	}
	var gameSessionID, authorID string
	if c.ActiveGameSession != nil {
		gameSessionID = c.ActiveGameSession.ID
	}
	switch p, err := a.d.Game.PlayerForAccount(r.Context(), campaignID, acc.ID); {
	case err == nil:
		authorID = p.ID
	case errors.Is(err, game.ErrNotFound):
		// The GM has not joined a game of this campaign yet: no author row.
	default:
		a.internalError(w, "find gm player", err)
		return
	}
	m, err := a.d.Chat.SendAction(r.Context(), campaignID, gameSessionID, authorID, req)
	if errors.Is(err, chat.ErrInvalid) {
		writeError(w, http.StatusBadRequest, "bad_request", err.Error())
		return
	}
	if err != nil {
		a.internalError(w, "send action", err)
		return
	}
	a.d.Hub.EmitToCampaign(campaignID, chat.Message(m))
	writeJSON(w, http.StatusCreated, m)
}

// getChat returns the last messages of the campaign chat as the GM sees them.
func (a *api) getChat(w http.ResponseWriter, r *http.Request) {
	if _, _, ok := a.requireGM(w, r); !ok {
		return
	}
	limit, _ := strconv.Atoi(r.URL.Query().Get("limit"))
	msgs, err := a.d.Chat.Recent(r.Context(), ws.Viewer{IsGM: true}, r.PathValue("id"), limit)
	if err != nil {
		a.internalError(w, "read chat", err)
		return
	}
	if msgs == nil {
		msgs = []protocol.ChatMessage{}
	}
	writeJSON(w, http.StatusOK, msgs)
}
