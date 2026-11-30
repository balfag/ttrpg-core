// Package character stores the characters of a campaign. A character belongs
// to a game system package (ADR-0016); the package lives with the GM's client,
// so the server keeps field values as an opaque object of scalars.
package character

import (
	"bytes"
	"context"
	"database/sql"
	"encoding/json"
	"errors"
	"fmt"
	"regexp"
	"strings"
	"time"
	"unicode/utf8"

	"github.com/balfag/ttrpg-core/internal/id"
)

var (
	ErrNotFound = errors.New("character: not found")
	ErrInvalid  = errors.New("character: invalid")
)

// Limits of a character.
const (
	maxNameRunes  = 100
	maxValuesSize = 64 * 1024
	maxFields     = 500
	maxKeyLen     = 64
	maxTextRunes  = 4000
	maxPerCamp    = 500
)

// SystemIDPattern is the id of a game system package.
var SystemIDPattern = regexp.MustCompile(`^[a-z][a-z0-9_-]{0,63}$`)

type Character struct {
	ID         string
	CampaignID string
	SystemID   string
	Name       string
	Values     json.RawMessage // a JSON object of numbers, strings and booleans
	// Computed holds the computed fields the GM's client last reported for
	// Values; a player's client cannot run the formulas itself.
	Computed json.RawMessage
	// OwnerPlayerID is the participant the character belongs to, "" for the GM's.
	OwnerPlayerID string
	CreatedAt     time.Time
	UpdatedAt     time.Time
}

type Options struct{ Now func() time.Time }

type Service struct {
	db  *sql.DB
	now func() time.Time
}

func NewService(db *sql.DB, opts Options) *Service {
	now := opts.Now
	if now == nil {
		now = time.Now
	}
	return &Service{db: db, now: now}
}

func invalid(format string, args ...any) error {
	return fmt.Errorf("%w: %s", ErrInvalid, fmt.Sprintf(format, args...))
}

func validName(name string) (string, error) {
	name = strings.TrimSpace(name)
	if n := utf8.RuneCountInString(name); n < 1 || n > maxNameRunes {
		return "", invalid("name must be 1..%d characters", maxNameRunes)
	}
	return name, nil
}

// normalizeValues checks that raw is an object of at most maxFields scalar
// values and returns it compacted; empty input is an empty object.
func normalizeValues(raw json.RawMessage) (json.RawMessage, error) {
	if len(bytes.TrimSpace(raw)) == 0 {
		return json.RawMessage(`{}`), nil
	}
	if len(raw) > maxValuesSize {
		return nil, invalid("values must be at most %d bytes", maxValuesSize)
	}
	var values map[string]any
	if err := json.Unmarshal(raw, &values); err != nil || values == nil {
		return nil, invalid("values must be a JSON object")
	}
	if len(values) > maxFields {
		return nil, invalid("at most %d values", maxFields)
	}
	for k, v := range values {
		if k == "" || len(k) > maxKeyLen {
			return nil, invalid("value names must be 1..%d bytes", maxKeyLen)
		}
		switch v := v.(type) {
		case float64, bool:
		case string:
			if utf8.RuneCountInString(v) > maxTextRunes {
				return nil, invalid("a text value must be at most %d characters", maxTextRunes)
			}
		default:
			return nil, invalid("value %q must be a number, text or boolean", k)
		}
	}
	out, err := json.Marshal(values)
	if err != nil {
		return nil, err
	}
	return out, nil
}

const columns = `id, campaign_id, system_id, name, field_values, computed_values,
	COALESCE(owner_player_id, ''), created_at, updated_at`

// List returns the campaign's characters, oldest first, never nil.
func (s *Service) List(ctx context.Context, campaignID string) ([]Character, error) {
	return s.list(ctx, `SELECT `+columns+` FROM character WHERE campaign_id = ? ORDER BY created_at, id`, campaignID)
}

// ListOwned returns the characters of one participant, oldest first, never nil.
func (s *Service) ListOwned(ctx context.Context, campaignID, playerID string) ([]Character, error) {
	return s.list(ctx, `SELECT `+columns+` FROM character WHERE campaign_id = ? AND owner_player_id = ?
		ORDER BY created_at, id`, campaignID, playerID)
}

func (s *Service) list(ctx context.Context, query string, args ...any) ([]Character, error) {
	rows, err := s.db.QueryContext(ctx, query, args...)
	if err != nil {
		return nil, fmt.Errorf("list characters: %w", err)
	}
	defer func() { _ = rows.Close() }()
	out := []Character{}
	for rows.Next() {
		c, err := scan(rows)
		if err != nil {
			return nil, err
		}
		out = append(out, c)
	}
	if err := rows.Err(); err != nil {
		return nil, fmt.Errorf("list characters: %w", err)
	}
	return out, nil
}

func (s *Service) Get(ctx context.Context, characterID string) (Character, error) {
	c, err := scan(s.db.QueryRowContext(ctx, `SELECT `+columns+` FROM character WHERE id = ?`, characterID))
	if errors.Is(err, sql.ErrNoRows) {
		return Character{}, ErrNotFound
	}
	return c, err
}

type scanner interface{ Scan(dest ...any) error }

func scan(r scanner) (Character, error) {
	var (
		c                  Character
		values, computed   string
		created, updatedMs int64
	)
	if err := r.Scan(&c.ID, &c.CampaignID, &c.SystemID, &c.Name, &values, &computed, &c.OwnerPlayerID, &created, &updatedMs); err != nil {
		if errors.Is(err, sql.ErrNoRows) {
			return Character{}, err
		}
		return Character{}, fmt.Errorf("scan character: %w", err)
	}
	c.Values = json.RawMessage(values)
	c.Computed = json.RawMessage(computed)
	c.CreatedAt = time.UnixMilli(created)
	c.UpdatedAt = time.UnixMilli(updatedMs)
	return c, nil
}

// Create adds a character of systemID to the campaign; ownerPlayerID is the
// participant it belongs to, "" for the GM.
// Errors: ErrNotFound for a missing campaign, ErrInvalid.
func (s *Service) Create(ctx context.Context, campaignID, systemID, ownerPlayerID, name string, values json.RawMessage) (Character, error) {
	if !SystemIDPattern.MatchString(systemID) {
		return Character{}, invalid("systemId is not a package id")
	}
	name, err := validName(name)
	if err != nil {
		return Character{}, err
	}
	values, err = normalizeValues(values)
	if err != nil {
		return Character{}, err
	}
	var exists, count int
	err = s.db.QueryRowContext(ctx,
		`SELECT (SELECT COUNT(*) FROM campaign WHERE id = ?), (SELECT COUNT(*) FROM character WHERE campaign_id = ?)`,
		campaignID, campaignID).Scan(&exists, &count)
	if err != nil {
		return Character{}, fmt.Errorf("create character: %w", err)
	}
	if exists == 0 {
		return Character{}, ErrNotFound
	}
	if count >= maxPerCamp {
		return Character{}, invalid("a campaign has at most %d characters", maxPerCamp)
	}
	now := s.now()
	c := Character{
		ID: id.New(), CampaignID: campaignID, SystemID: systemID, Name: name, Values: values,
		Computed: json.RawMessage(`{}`), OwnerPlayerID: ownerPlayerID, CreatedAt: now, UpdatedAt: now,
	}
	if _, err := s.db.ExecContext(ctx,
		`INSERT INTO character (id, campaign_id, system_id, name, field_values, owner_player_id, created_at, updated_at)
		 VALUES (?, ?, ?, ?, ?, ?, ?, ?)`,
		c.ID, c.CampaignID, c.SystemID, c.Name, string(c.Values), nullable(ownerPlayerID), now.UnixMilli(), now.UnixMilli()); err != nil {
		return Character{}, fmt.Errorf("create character: %w", err)
	}
	return c, nil
}

// Update replaces the name and the values of a character.
func (s *Service) Update(ctx context.Context, characterID, name string, values json.RawMessage) (Character, error) {
	name, err := validName(name)
	if err != nil {
		return Character{}, err
	}
	values, err = normalizeValues(values)
	if err != nil {
		return Character{}, err
	}
	res, err := s.db.ExecContext(ctx,
		`UPDATE character SET name = ?, field_values = ?, updated_at = ? WHERE id = ?`,
		name, string(values), s.now().UnixMilli(), characterID)
	if err != nil {
		return Character{}, fmt.Errorf("update character: %w", err)
	}
	if n, err := res.RowsAffected(); err != nil {
		return Character{}, fmt.Errorf("update character: %w", err)
	} else if n == 0 {
		return Character{}, ErrNotFound
	}
	return s.Get(ctx, characterID)
}

func (s *Service) Delete(ctx context.Context, characterID string) error {
	res, err := s.db.ExecContext(ctx, `DELETE FROM character WHERE id = ?`, characterID)
	if err != nil {
		return fmt.Errorf("delete character: %w", err)
	}
	if n, err := res.RowsAffected(); err != nil {
		return fmt.Errorf("delete character: %w", err)
	} else if n == 0 {
		return ErrNotFound
	}
	return nil
}

// SetCampaignSystem chooses the game system of a campaign; "" clears it.
func (s *Service) SetCampaignSystem(ctx context.Context, campaignID, systemID string) error {
	if systemID != "" && !SystemIDPattern.MatchString(systemID) {
		return invalid("systemId is not a package id")
	}
	var v any
	if systemID != "" {
		v = systemID
	}
	res, err := s.db.ExecContext(ctx, `UPDATE campaign SET system_id = ? WHERE id = ?`, v, campaignID)
	if err != nil {
		return fmt.Errorf("set campaign system: %w", err)
	}
	if n, err := res.RowsAffected(); err != nil {
		return fmt.Errorf("set campaign system: %w", err)
	} else if n == 0 {
		return ErrNotFound
	}
	return nil
}

func nullable(s string) any {
	if s == "" {
		return nil
	}
	return s
}

// SetOwner gives the character to a participant of its campaign; "" gives it
// back to the GM. Errors: ErrNotFound, ErrInvalid for a player who is not an
// active participant of the campaign.
func (s *Service) SetOwner(ctx context.Context, characterID, playerID string) (Character, error) {
	c, err := s.Get(ctx, characterID)
	if err != nil {
		return Character{}, err
	}
	if playerID != "" {
		var n int
		if err := s.db.QueryRowContext(ctx,
			`SELECT COUNT(*) FROM player WHERE id = ? AND campaign_id = ? AND removed = 0`,
			playerID, c.CampaignID).Scan(&n); err != nil {
			return Character{}, fmt.Errorf("set owner: %w", err)
		}
		if n == 0 {
			return Character{}, invalid("the player is not in the campaign")
		}
	}
	if _, err := s.db.ExecContext(ctx, `UPDATE character SET owner_player_id = ? WHERE id = ?`,
		nullable(playerID), characterID); err != nil {
		return Character{}, fmt.Errorf("set owner: %w", err)
	}
	c.OwnerPlayerID = playerID
	return c, nil
}

// SetComputed stores the computed fields of the character's values as they
// were at updatedAt (Unix ms). It reports false, and stores nothing, when the
// values have changed since: a newer report is on its way.
func (s *Service) SetComputed(ctx context.Context, characterID string, updatedAt int64, computed json.RawMessage) (Character, bool, error) {
	computed, err := normalizeValues(computed)
	if err != nil {
		return Character{}, false, err
	}
	res, err := s.db.ExecContext(ctx,
		`UPDATE character SET computed_values = ? WHERE id = ? AND updated_at = ?`,
		string(computed), characterID, updatedAt)
	if err != nil {
		return Character{}, false, fmt.Errorf("set computed: %w", err)
	}
	n, err := res.RowsAffected()
	if err != nil {
		return Character{}, false, fmt.Errorf("set computed: %w", err)
	}
	c, err := s.Get(ctx, characterID)
	return c, n > 0, err
}

// CampaignSystem returns the game system of the campaign, "" when none is chosen.
func (s *Service) CampaignSystem(ctx context.Context, campaignID string) (string, error) {
	var system sql.NullString
	err := s.db.QueryRowContext(ctx, `SELECT system_id FROM campaign WHERE id = ?`, campaignID).Scan(&system)
	if errors.Is(err, sql.ErrNoRows) {
		return "", ErrNotFound
	}
	if err != nil {
		return "", fmt.Errorf("campaign system: %w", err)
	}
	return system.String, nil
}

// StandsFor says whether a combatant's token stands for the character
// (token.character_id), so its initiative is rolled with the character's fields.
func (s *Service) StandsFor(ctx context.Context, combatantID, characterID string) (bool, error) {
	var one int
	err := s.db.QueryRowContext(ctx,
		`SELECT 1 FROM combatant cb JOIN token t ON t.id = cb.token_id WHERE cb.id = ? AND t.character_id = ?`,
		combatantID, characterID).Scan(&one)
	if errors.Is(err, sql.ErrNoRows) {
		return false, nil
	}
	if err != nil {
		return false, fmt.Errorf("check combatant: %w", err)
	}
	return true, nil
}
