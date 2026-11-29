package chat

import (
	"context"

	"github.com/balfag/ttrpg-core/internal/ws"
	"github.com/balfag/ttrpg-core/internal/ws/protocol"
)

// Recent returns the last limit (1..100) messages of the campaign visible to v, ascending.
func (s *Service) Recent(ctx context.Context, v ws.Viewer, campaignID string, limit int) ([]protocol.ChatMessage, error) {
	if limit < 1 || limit > maxHistory {
		limit = snapshotLimit
	}
	return s.visible(ctx, v, campaignID, "", limit)
}

// FillSnapshot implements ws.SnapshotSource: the last 50 messages visible to v.
func (s *Service) FillSnapshot(ctx context.Context, v ws.Viewer, campaignID string, t *protocol.SnapshotTable) error {
	msgs, err := s.visible(ctx, v, campaignID, "", snapshotLimit)
	if err != nil {
		return err
	}
	t.Chat = msgs
	return nil
}
