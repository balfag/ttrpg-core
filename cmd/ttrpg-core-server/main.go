// Command ttrpg-core-server is the TTRPG CORE game server; the Rust client embeds and runs it.
package main

import (
	"context"
	"crypto/tls"
	"errors"
	"flag"
	"fmt"
	"io"
	"log/slog"
	"net"
	"os"
	"os/signal"
	"path/filepath"
	"syscall"
	"time"

	"github.com/balfag/ttrpg-core/internal/app"
	"github.com/balfag/ttrpg-core/internal/config"
	"github.com/balfag/ttrpg-core/internal/lan"
	"github.com/balfag/ttrpg-core/internal/store"
)

// version is set at build time: -ldflags "-X main.version=1.2.3".
var version = "dev"

func main() { os.Exit(run()) }

// run holds all the logic so deferred calls fire before os.Exit.
func run() int {
	ctx, stop := signal.NotifyContext(context.Background(), os.Interrupt, syscall.SIGTERM)
	defer stop()

	cfg, err := config.Load(os.Args[1:], os.Getenv)
	if err != nil {
		if errors.Is(err, flag.ErrHelp) {
			return 0
		}
		fmt.Fprintln(os.Stderr, "config error:", err)
		return 2
	}

	opts := &slog.HandlerOptions{Level: cfg.LogLevel}
	var handler slog.Handler
	if cfg.Dev {
		handler = slog.NewTextHandler(os.Stderr, opts)
	} else {
		handler = slog.NewJSONHandler(os.Stderr, opts)
	}
	logger := slog.New(handler)
	slog.SetDefault(logger)

	logger.Info("starting", "version", version, "dataDir", cfg.DataDir, "dev", cfg.Dev, "host", cfg.Host)

	if cfg.Host {
		// The client holds our stdin open for as long as it wants us alive:
		// EOF means it exited (or crashed), so shut down with it.
		go func() {
			_, _ = io.Copy(io.Discard, os.Stdin)
			logger.Info("client closed stdin, stopping")
			stop()
		}()
	}

	dbPath := filepath.Join(cfg.DataDir, "ttrpg-core.db")
	st, err := store.Open(ctx, dbPath)
	if err != nil {
		logger.Error("open database", "path", dbPath, "err", err)
		return 1
	}
	defer func() {
		if err := st.Close(); err != nil {
			logger.Error("close database", "err", err)
		}
	}()
	schemaVersion, err := st.SchemaVersion(ctx)
	if err != nil {
		logger.Error("read schema version", "err", err)
		return 1
	}
	logger.Info("database ready", "path", dbPath, "schemaVersion", schemaVersion)

	var lc net.ListenConfig
	ln, err := lc.Listen(ctx, "tcp", cfg.HTTPAddr)
	if err != nil {
		logger.Error("listen", "addr", cfg.HTTPAddr, "err", err)
		return 1
	}

	var certDER []byte
	if cfg.TLS == "auto" {
		hosts, err := lan.Hosts()
		if err != nil {
			logger.Warn("list lan addresses", "err", err)
			hosts = nil
		}
		cert, created, err := lan.LoadOrCreateCert(filepath.Join(cfg.DataDir, "tls"), hosts, time.Now())
		if err != nil {
			logger.Error("tls certificate", "err", err)
			_ = ln.Close()
			return 1
		}
		logger.Info("tls certificate", "created", created, "hosts", hosts)
		certDER = cert.Certificate[0]
		ln = lan.NewListener(ln, &tls.Config{Certificates: []tls.Certificate{cert}, MinVersion: tls.VersionTLS12})
	}

	a, err := app.New(cfg, logger, version, st.DB())
	if err != nil {
		logger.Error("create app", "err", err)
		return 1
	}
	if certDER != nil {
		a.SetCertificate(certDER)
	}
	if err := a.Run(ctx, ln); err != nil {
		logger.Error("run", "err", err)
		return 1
	}
	return 0
}
