// Package app wires the server components together and runs them.
package app

import (
	"context"
	"crypto/sha256"
	"database/sql"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"log/slog"
	"net"
	"net/http"
	"os"
	"strconv"
	"time"

	"github.com/coder/websocket"

	"github.com/balfag/ttrpg-core/internal/asset"
	"github.com/balfag/ttrpg-core/internal/auth"
	"github.com/balfag/ttrpg-core/internal/character"
	"github.com/balfag/ttrpg-core/internal/chat"
	"github.com/balfag/ttrpg-core/internal/config"
	"github.com/balfag/ttrpg-core/internal/dice"
	"github.com/balfag/ttrpg-core/internal/game"
	"github.com/balfag/ttrpg-core/internal/httpapi"
	"github.com/balfag/ttrpg-core/internal/lan"
	"github.com/balfag/ttrpg-core/internal/vtt"
	"github.com/balfag/ttrpg-core/internal/wiki"
	"github.com/balfag/ttrpg-core/internal/ws"
	"github.com/balfag/ttrpg-core/web"
)

const (
	shutdownTimeout = 10 * time.Second
	trashPurgeEvery = time.Hour
)

// App is the server application.
type App struct {
	cfg     config.Config
	logger  *slog.Logger
	version string
	auth    *auth.Service
	game    *game.Service
	hub     *ws.Hub
	assets  *asset.Service
	vtt     *vtt.Service
	wiki    *wiki.Service
	chat    *chat.Service
	chars   *character.Service

	out         io.Writer              // where the sign-in link is printed; os.Stdout in New
	openBrowser func(url string) error // openURL in New
	certSHA256  string                 // hex SHA-256 of the TLS certificate; empty without TLS
}

// SetCertificate records the TLS certificate the server presents to the LAN,
// so host mode can hand its fingerprint to the client for invites.
func (a *App) SetCertificate(der []byte) {
	sum := sha256.Sum256(der)
	a.certSHA256 = hex.EncodeToString(sum[:])
}

// New assembles the application on an opened and migrated database.
// It neither listens nor starts anything.
func New(cfg config.Config, logger *slog.Logger, version string, db *sql.DB) (*App, error) {
	authSvc, err := auth.NewService(db, auth.Options{})
	if err != nil {
		return nil, fmt.Errorf("create auth service: %w", err)
	}
	gameSvc := game.NewService(db, game.Options{})
	if cfg.Dev {
		created, err := gameSvc.EnsureDevCampaign(context.Background())
		if err != nil {
			return nil, fmt.Errorf("ensure dev campaign: %w", err)
		}
		if created {
			logger.Info("dev campaign created")
		}
	}
	hub := ws.NewHub(gameSvc, logger, ws.Options{})
	vttSvc := vtt.NewService(db, vtt.Options{})
	vtt.Register(hub, vttSvc, dice.CryptoRoller())
	hub.AddSnapshotSource(vttSvc)
	chatSvc := chat.NewService(db, chat.Options{})
	charSvc := character.NewService(db, character.Options{})
	chat.Register(hub, chatSvc, dice.CryptoRoller())
	hub.AddSnapshotSource(chatSvc)
	character.Register(hub, charSvc, chatSvc)
	return &App{
		cfg:         cfg,
		logger:      logger,
		version:     version,
		auth:        authSvc,
		game:        gameSvc,
		hub:         hub,
		assets:      asset.NewService(db, cfg.DataDir, asset.Options{}),
		vtt:         vttSvc,
		wiki:        wiki.NewService(db, wiki.Options{}),
		chat:        chatSvc,
		chars:       charSvc,
		out:         os.Stdout,
		openBrowser: openURL,
	}, nil
}

// Run serves HTTP on ln until ctx is cancelled, then shuts down gracefully
// with a 10 second timeout. A clean stop returns nil.
func (a *App) Run(ctx context.Context, ln net.Listener) error {
	// No Read/WriteTimeout: long-lived WebSocket connections will live here.
	srv := &http.Server{
		Handler: httpapi.NewRouter(httpapi.Deps{
			Logger:   a.logger,
			Version:  a.version,
			SPA:      web.Dist(),
			Auth:     a.auth,
			Game:     a.game,
			Hub:      a.hub,
			Assets:   a.assets,
			VTT:      a.vtt,
			Wiki:     a.wiki,
			Chat:     a.chat,
			Chars:    a.chars,
			TLS:      a.cfg.TLS == "auto",
			LANHosts: lan.Hosts,
		}),
		ReadHeaderTimeout: 10 * time.Second,
	}

	// The purge goroutine stops with Run, whichever way it returns.
	purgeCtx, stopPurge := context.WithCancel(ctx)
	purgeDone := make(chan struct{})
	go func() {
		defer close(purgeDone)
		a.purgeTrashLoop(purgeCtx, trashPurgeEvery)
	}()
	defer func() {
		stopPurge()
		<-purgeDone
	}()

	serveErr := make(chan error, 1)
	go func() { serveErr <- srv.Serve(ln) }()
	a.logger.Info("http server started", "addr", ln.Addr().String())
	// After Serve is running, so the browser never opens before the server is ready.
	a.announce(ctx, ln)

	select {
	case err := <-serveErr:
		if errors.Is(err, http.ErrServerClosed) {
			return nil
		}
		return fmt.Errorf("serve http: %w", err)
	case <-ctx.Done():
	}

	// Shutdown does not touch hijacked WebSocket connections.
	a.hub.CloseAll(websocket.StatusGoingAway, "server shutting down")

	shutdownCtx, cancel := context.WithTimeout(context.Background(), shutdownTimeout)
	defer cancel()
	if err := srv.Shutdown(shutdownCtx); err != nil {
		return fmt.Errorf("shutdown http server: %w", err)
	}
	// Wait for Serve to return so no goroutine outlives Run.
	if err := <-serveErr; err != nil && !errors.Is(err, http.ErrServerClosed) {
		return fmt.Errorf("serve http: %w", err)
	}
	a.logger.Info("http server stopped")
	return nil
}

// purgeTrashLoop deletes expired wiki trash at once and then every interval
// until ctx is done. A failure is logged and the loop goes on.
func (a *App) purgeTrashLoop(ctx context.Context, interval time.Duration) {
	ticker := time.NewTicker(interval)
	defer ticker.Stop()
	for {
		n, err := a.wiki.PurgeExpired(ctx)
		switch {
		case err != nil:
			if ctx.Err() == nil {
				a.logger.Error("purge wiki trash", "err", err)
			}
		case n > 0:
			a.logger.Info("wiki trash purged", "roots", n)
		}
		select {
		case <-ctx.Done():
			return
		case <-ticker.C:
		}
	}
}

// announce issues a setup token (no GM account yet) or a one-time GM token.
// In host mode it writes one JSON line for the client that started the
// process; otherwise it prints a sign-in link and may open the browser.
// The token is a secret, so it goes to stdout only, never to the logger.
func (a *App) announce(ctx context.Context, ln net.Listener) {
	tcp, ok := ln.Addr().(*net.TCPAddr)
	if !ok {
		a.logger.Error("issue sign-in link", "err", fmt.Errorf("unexpected listener address %T", ln.Addr()))
		return
	}

	exists, err := a.auth.GMExists(ctx)
	if err != nil {
		a.logger.Error("issue sign-in link", "err", err)
		return
	}
	var token string
	if exists {
		token, err = a.auth.IssueGMToken()
	} else {
		token, err = a.auth.IssueSetupToken()
	}
	if err != nil {
		a.logger.Error("issue sign-in link", "err", err)
		return
	}

	if a.cfg.Host {
		a.announceHost(tcp, exists, token)
		return
	}

	base := fmt.Sprintf("http://localhost:%d", tcp.Port)
	var url string
	if exists {
		url = base + "/?gm=" + token
		_, _ = fmt.Fprintln(a.out, "Sign in as GM on this computer (link valid 10 minutes): "+url)
	} else {
		url = base + "/setup?t=" + token
		_, _ = fmt.Fprintln(a.out, "First run: create the GM account at "+url)
	}
	if a.cfg.OpenBrowser {
		if err := a.openBrowser(url); err != nil {
			// The URL holds a token, so it is not logged.
			a.logger.Warn("open browser", "err", err)
		}
	}
}

// HostReady is the line a host-mode server writes to stdout once it serves.
// Exactly one of SetupToken (no GM account yet) and GMToken is set.
type HostReady struct {
	Event      string `json:"event"` // always "ready"
	BaseURL    string `json:"baseUrl"`
	SetupToken string `json:"setupToken,omitempty"`
	GMToken    string `json:"gmToken,omitempty"`
	// CertSHA256 is the hex SHA-256 of the DER certificate players see over
	// TLS; empty when TLS is off. Invites carry it so the client can pin it.
	CertSHA256 string `json:"certSha256,omitempty"`
}

func (a *App) announceHost(tcp *net.TCPAddr, gmExists bool, token string) {
	host := "127.0.0.1"
	if !tcp.IP.IsUnspecified() {
		host = tcp.IP.String()
	}
	ready := HostReady{
		Event:      "ready",
		BaseURL:    "http://" + net.JoinHostPort(host, strconv.Itoa(tcp.Port)),
		CertSHA256: a.certSHA256,
	}
	if gmExists {
		ready.GMToken = token
	} else {
		ready.SetupToken = token
	}
	line, err := json.Marshal(ready)
	if err != nil {
		a.logger.Error("encode ready line", "err", err)
		return
	}
	_, _ = fmt.Fprintln(a.out, string(line))
}
