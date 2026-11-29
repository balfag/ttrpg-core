// Package config loads the server configuration from flags and environment.
package config

import (
	"errors"
	"flag"
	"fmt"
	"log/slog"
	"os"
	"path/filepath"
	"strconv"
)

// Config is the runtime configuration of the server.
type Config struct {
	HTTPAddr string     // HTTP listen address
	DataDir  string     // data directory (absolute after Load)
	Dev      bool       // development mode
	LogLevel slog.Level // minimum log level
	TLS      string     // "auto" (HTTPS and HTTP on one port) or "off" (HTTP only)

	OpenBrowser bool // open the GM sign-in link in the default browser on start

	// Host means the Rust client started this process: the sign-in token
	// goes to stdout as one JSON line, no browser opens, and the server
	// stops when stdin closes.
	Host bool
}

const defaultHTTPAddr = ":7777"

// Load reads the configuration. Priority: flag > environment variable > default.
// getenv is a parameter for tests; main passes os.Getenv.
// On -h/-help the returned error satisfies errors.Is(err, flag.ErrHelp).
// Load creates DataDir.
func Load(args []string, getenv func(string) string) (Config, error) {
	httpAddrDefault := defaultHTTPAddr
	if v := getenv("TTRPG_CORE_HTTP_ADDR"); v != "" {
		httpAddrDefault = v
	}

	devDefault := false
	if v := getenv("TTRPG_CORE_DEV"); v != "" {
		b, err := strconv.ParseBool(v)
		if err != nil {
			return Config{}, fmt.Errorf("invalid TTRPG_CORE_DEV %q: %w", v, err)
		}
		devDefault = b
	}

	var openBrowserEnv, openBrowserEnvSet bool
	if v := getenv("TTRPG_CORE_OPEN_BROWSER"); v != "" {
		b, err := strconv.ParseBool(v)
		if err != nil {
			return Config{}, fmt.Errorf("invalid TTRPG_CORE_OPEN_BROWSER %q: %w", v, err)
		}
		openBrowserEnv, openBrowserEnvSet = b, true
	}

	logLevelDefault := "info"
	if v := getenv("TTRPG_CORE_LOG_LEVEL"); v != "" {
		logLevelDefault = v
	}

	tlsDefault := "auto"
	if v := getenv("TTRPG_CORE_TLS"); v != "" {
		tlsDefault = v
	}

	fs := flag.NewFlagSet("ttrpg-core-server", flag.ContinueOnError)
	httpAddr := fs.String("http-addr", httpAddrDefault, "HTTP listen address")
	dataDir := fs.String("data-dir", getenv("TTRPG_CORE_DATA_DIR"), "data directory")
	dev := fs.Bool("dev", devDefault, "development mode")
	logLevel := fs.String("log-level", logLevelDefault, "log level: debug, info, warn, error")
	tlsMode := fs.String("tls", tlsDefault, "LAN HTTPS: auto, off")
	// The default depends on the final -dev value, so it is resolved after
	// parsing; only fs.Visit can tell an explicit -open-browser=false apart
	// from an absent flag.
	host := fs.Bool("host", false, "run under the TTRPG CORE client: JSON ready line on stdout, stop on stdin EOF")
	openBrowser := fs.Bool("open-browser", false, "open the GM sign-in link in the default browser on start (default: true unless -dev)")
	if err := fs.Parse(args); err != nil {
		return Config{}, err
	}
	openSet := false
	fs.Visit(func(f *flag.Flag) {
		if f.Name == "open-browser" {
			openSet = true
		}
	})
	var openBrowserValue bool
	switch {
	case *host:
		openBrowserValue = false
	case openSet:
		openBrowserValue = *openBrowser
	case openBrowserEnvSet:
		openBrowserValue = openBrowserEnv
	default:
		openBrowserValue = !*dev
	}

	if *httpAddr == "" {
		return Config{}, errors.New("http address must not be empty")
	}

	var level slog.Level
	if err := level.UnmarshalText([]byte(*logLevel)); err != nil {
		return Config{}, fmt.Errorf("invalid log level %q: %w", *logLevel, err)
	}

	if *tlsMode != "auto" && *tlsMode != "off" {
		return Config{}, fmt.Errorf("invalid tls mode %q", *tlsMode)
	}

	dir := *dataDir
	if dir == "" {
		// The app is portable (ADR-0016): it never picks a folder in the user
		// profile, so outside -dev the caller must say where data lives.
		if !*dev {
			return Config{}, errors.New("data directory is required: pass -data-dir or set TTRPG_CORE_DATA_DIR")
		}
		dir = "data"
	}
	abs, err := filepath.Abs(dir)
	if err != nil {
		return Config{}, fmt.Errorf("resolve data dir %q: %w", dir, err)
	}
	if err := os.MkdirAll(abs, 0o700); err != nil {
		return Config{}, fmt.Errorf("create data dir %q: %w", abs, err)
	}

	return Config{
		HTTPAddr:    *httpAddr,
		DataDir:     abs,
		Dev:         *dev,
		LogLevel:    level,
		TLS:         *tlsMode,
		OpenBrowser: openBrowserValue,
		Host:        *host,
	}, nil
}
