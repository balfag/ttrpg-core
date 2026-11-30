package store

import (
	"context"
	"database/sql"
	"io/fs"
	"path/filepath"
	"strings"
	"testing"
	"testing/fstest"
)

func openTestDB(t *testing.T) *sql.DB {
	t.Helper()
	db, err := sql.Open("sqlite", dsn(filepath.Join(t.TempDir(), "test.db")))
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = db.Close() })
	return db
}

func mustLoad(t *testing.T, files map[string]string) []migration {
	t.Helper()
	fsys := fstest.MapFS{}
	for name, body := range files {
		fsys[name] = &fstest.MapFile{Data: []byte(body)}
	}
	ms, err := loadMigrations(fsys)
	if err != nil {
		t.Fatal(err)
	}
	return ms
}

func tableExists(t *testing.T, db *sql.DB, name string) bool {
	t.Helper()
	var n int
	err := db.QueryRow(`SELECT COUNT(*) FROM sqlite_schema WHERE type = 'table' AND name = ?`, name).Scan(&n)
	if err != nil {
		t.Fatal(err)
	}
	return n == 1
}

func appliedAt(t *testing.T, db *sql.DB, version int) int64 {
	t.Helper()
	var at int64
	if err := db.QueryRow(`SELECT applied_at FROM schema_migrations WHERE version = ?`, version).Scan(&at); err != nil {
		t.Fatal(err)
	}
	return at
}

func countMigrations(t *testing.T, db *sql.DB) int {
	t.Helper()
	var n int
	if err := db.QueryRow(`SELECT COUNT(*) FROM schema_migrations`).Scan(&n); err != nil {
		t.Fatal(err)
	}
	return n
}

func TestLoadMigrationsSorted(t *testing.T) {
	ms := mustLoad(t, map[string]string{
		"0002_b.sql": "SELECT 2;",
		"0001_a.sql": "SELECT 1;",
	})
	if len(ms) != 2 {
		t.Fatalf("len = %d, want 2", len(ms))
	}
	if ms[0].version != 1 || ms[0].name != "0001_a.sql" || ms[0].sql != "SELECT 1;" {
		t.Errorf("ms[0] = %+v", ms[0])
	}
	if ms[1].version != 2 || ms[1].name != "0002_b.sql" || ms[1].sql != "SELECT 2;" {
		t.Errorf("ms[1] = %+v", ms[1])
	}
}

func TestLoadMigrationsErrors(t *testing.T) {
	tests := []struct {
		name  string
		files fstest.MapFS
	}{
		{"version without padding", fstest.MapFS{"1_a.sql": {Data: []byte("x")}}},
		{"uppercase name", fstest.MapFS{"0001_A.sql": {Data: []byte("x")}}},
		{"wrong extension", fstest.MapFS{"0001_a.txt": {Data: []byte("x")}}},
		{"gap", fstest.MapFS{"0001_a.sql": {Data: []byte("x")}, "0003_c.sql": {Data: []byte("x")}}},
		{"duplicate", fstest.MapFS{"0001_a.sql": {Data: []byte("x")}, "0001_b.sql": {Data: []byte("x")}}},
		{"directory", fstest.MapFS{"0001_a.sql/x.sql": {Data: []byte("x")}}},
	}
	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			if _, err := loadMigrations(tt.files); err == nil {
				t.Fatal("loadMigrations succeeded, want error")
			}
		})
	}
}

func TestLoadMigrationsEmpty(t *testing.T) {
	ms, err := loadMigrations(fstest.MapFS{})
	if err != nil {
		t.Fatal(err)
	}
	if len(ms) != 0 {
		t.Errorf("len = %d, want 0", len(ms))
	}
}

func TestLoadMigrationsEmbedded(t *testing.T) {
	sub, err := fs.Sub(migrationFiles, "migrations")
	if err != nil {
		t.Fatal(err)
	}
	ms, err := loadMigrations(sub)
	if err != nil {
		t.Fatal(err)
	}
	if len(ms) == 0 || ms[0].version != 1 || ms[0].name != "0001_init.sql" {
		t.Fatalf("first embedded migration = %+v", ms)
	}
}

func TestMigration10KeepsChatMessages(t *testing.T) {
	ctx := context.Background()
	db := openTestDB(t)
	if _, err := db.Exec(`PRAGMA foreign_keys = ON`); err != nil {
		t.Fatal(err)
	}
	sub, err := fs.Sub(migrationFiles, "migrations")
	if err != nil {
		t.Fatal(err)
	}
	ms, err := loadMigrations(sub)
	if err != nil {
		t.Fatal(err)
	}
	if len(ms) < 10 || ms[9].name != "0010_handouts.sql" {
		t.Fatalf("migration 10 = %+v", ms)
	}
	if err := applyMigrations(ctx, db, ms[:9]); err != nil {
		t.Fatal(err)
	}

	for _, q := range []string{
		`INSERT INTO campaign (id, name, created_at) VALUES ('c1', 'n', 1)`,
		`INSERT INTO chat_message (id, campaign_id, kind, visibility, recipients, payload, created_at)
		 VALUES ('m1', 'c1', 'text', 'public', '[]', '{"text":"a"}', 1)`,
		`INSERT INTO chat_message (id, campaign_id, kind, visibility, recipients, payload, created_at)
		 VALUES ('m2', 'c1', 'roll', 'blind', '[]', '{"formula":"d20"}', 2)`,
		`INSERT INTO chat_message (id, campaign_id, kind, visibility, recipients, payload, created_at)
		 VALUES ('m3', 'c1', 'text', 'private', '["p1"]', '{"text":"b"}', 3)`,
	} {
		if _, err := db.Exec(q); err != nil {
			t.Fatalf("%s: %v", q, err)
		}
	}

	if err := applyMigrations(ctx, db, ms); err != nil {
		t.Fatal(err)
	}
	var n int
	if err := db.QueryRow(`SELECT count(*) FROM chat_message`).Scan(&n); err != nil || n != 3 {
		t.Fatalf("messages = %d, %v; want 3", n, err)
	}
	var idx int
	err = db.QueryRow(`SELECT count(*) FROM sqlite_schema WHERE type = 'index' AND name IN ('chat_message_campaign_id', 'chat_message_asset_asset')`).Scan(&idx)
	if err != nil || idx != 2 {
		t.Errorf("indexes = %d, %v; want 2", idx, err)
	}
	if !tableExists(t, db, "chat_message_asset") || tableExists(t, db, "chat_message_new") {
		t.Error("chat_message_asset must exist and chat_message_new must not")
	}
	rows, err := db.Query(`PRAGMA foreign_key_check`)
	if err != nil {
		t.Fatal(err)
	}
	if rows.Next() {
		t.Error("foreign_key_check must be empty")
	}
	_ = rows.Close()

	insert := `INSERT INTO chat_message (id, campaign_id, kind, visibility, recipients, payload, created_at)
		 VALUES (?, 'c1', ?, ?, '[]', '{}', 4)`
	for _, c := range []struct {
		kind, vis string
		ok        bool
	}{
		{"handout", "public", true},
		{"handout", "gm", false},
		{"handout", "blind", false},
		{"handout", "self", false},
		{"text", "gm", false},
	} {
		_, err := db.Exec(insert, "x-"+c.kind+c.vis, c.kind, c.vis)
		if (err == nil) != c.ok {
			t.Errorf("%s/%s: err = %v, want ok=%v", c.kind, c.vis, err, c.ok)
		}
	}
	if _, err := db.Exec(`INSERT INTO chat_message (id, campaign_id, kind, visibility, recipients, payload, created_at)
		 VALUES ('hp', 'c1', 'handout', 'private', '["p1"]', '{}', 5)`); err != nil {
		t.Errorf("private handout: %v", err)
	}
}

func TestApplyMigrations(t *testing.T) {
	ctx := context.Background()
	db := openTestDB(t)
	ms := mustLoad(t, map[string]string{
		"0001_a.sql": "CREATE TABLE a (x INTEGER);",
		"0002_b.sql": "CREATE TABLE b (x INTEGER);",
	})

	if err := applyMigrations(ctx, db, ms); err != nil {
		t.Fatal(err)
	}
	if !tableExists(t, db, "a") || !tableExists(t, db, "b") {
		t.Error("tables a and b must exist")
	}
	if v, err := currentVersion(ctx, db); err != nil || v != 2 {
		t.Errorf("currentVersion = %d, %v; want 2", v, err)
	}
	if n := countMigrations(t, db); n != 2 {
		t.Errorf("schema_migrations rows = %d, want 2", n)
	}
	if appliedAt(t, db, 1) <= 0 || appliedAt(t, db, 2) <= 0 {
		t.Error("applied_at must be positive")
	}

	// Idempotent.
	if err := applyMigrations(ctx, db, ms); err != nil {
		t.Fatalf("second apply: %v", err)
	}
	if n := countMigrations(t, db); n != 2 {
		t.Errorf("schema_migrations rows after reapply = %d, want 2", n)
	}
}

func TestApplyMigrationsIncremental(t *testing.T) {
	ctx := context.Background()
	db := openTestDB(t)
	ms := mustLoad(t, map[string]string{
		"0001_a.sql": "CREATE TABLE a (x INTEGER);",
		"0002_b.sql": "CREATE TABLE b (x INTEGER);",
	})

	if err := applyMigrations(ctx, db, ms[:1]); err != nil {
		t.Fatal(err)
	}
	// Force a distinguishable timestamp so a re-application would show.
	if _, err := db.Exec(`UPDATE schema_migrations SET applied_at = 111 WHERE version = 1`); err != nil {
		t.Fatal(err)
	}
	if err := applyMigrations(ctx, db, ms); err != nil {
		t.Fatal(err)
	}
	if at := appliedAt(t, db, 1); at != 111 {
		t.Errorf("migration 1 applied_at = %d, want unchanged 111", at)
	}
	if !tableExists(t, db, "b") {
		t.Error("table b must exist")
	}
	if v, _ := currentVersion(ctx, db); v != 2 {
		t.Errorf("currentVersion = %d, want 2", v)
	}
}

func TestApplyMigrationsRollsBack(t *testing.T) {
	ctx := context.Background()
	db := openTestDB(t)
	ms := mustLoad(t, map[string]string{
		"0001_a.sql": "CREATE TABLE a (x INTEGER);",
		"0002_b.sql": "CREATE TABLE t2 (x INTEGER); CREATE TABLE broken (;",
	})

	err := applyMigrations(ctx, db, ms)
	if err == nil {
		t.Fatal("applyMigrations succeeded, want error")
	}
	if !strings.Contains(err.Error(), "0002_") {
		t.Errorf("error %q does not name the failing file", err)
	}
	if tableExists(t, db, "t2") {
		t.Error("table t2 must be rolled back")
	}
	if v, _ := currentVersion(ctx, db); v != 1 {
		t.Errorf("currentVersion = %d, want 1", v)
	}
}

func TestApplyMigrationsNewerDatabase(t *testing.T) {
	ctx := context.Background()
	db := openTestDB(t)
	ms := mustLoad(t, map[string]string{
		"0001_a.sql": "CREATE TABLE a (x INTEGER);",
		"0002_b.sql": "CREATE TABLE b (x INTEGER);",
	})
	if err := applyMigrations(ctx, db, ms); err != nil {
		t.Fatal(err)
	}

	err := applyMigrations(ctx, db, ms[:1])
	if err == nil || !strings.Contains(err.Error(), "newer than this build supports") {
		t.Fatalf("err = %v, want \"newer than this build supports\"", err)
	}
}

func TestApplyMigrationsRenamed(t *testing.T) {
	ctx := context.Background()
	db := openTestDB(t)
	orig := mustLoad(t, map[string]string{"0001_a.sql": "CREATE TABLE a (x INTEGER);"})
	if err := applyMigrations(ctx, db, orig); err != nil {
		t.Fatal(err)
	}

	renamed := mustLoad(t, map[string]string{"0001_renamed.sql": "CREATE TABLE a (x INTEGER);"})
	err := applyMigrations(ctx, db, renamed)
	if err == nil || !strings.Contains(err.Error(), "was applied as") {
		t.Fatalf("err = %v, want \"was applied as\"", err)
	}
}

func TestMigration11KeepsChatAssets(t *testing.T) {
	ctx := context.Background()
	db := openTestDB(t)
	if _, err := db.Exec(`PRAGMA foreign_keys = ON`); err != nil {
		t.Fatal(err)
	}
	sub, err := fs.Sub(migrationFiles, "migrations")
	if err != nil {
		t.Fatal(err)
	}
	ms, err := loadMigrations(sub)
	if err != nil {
		t.Fatal(err)
	}
	if len(ms) < 11 || ms[10].name != "0011_characters.sql" {
		t.Fatalf("migration 11 = %+v", ms)
	}
	if err := applyMigrations(ctx, db, ms[:10]); err != nil {
		t.Fatal(err)
	}
	for _, q := range []string{
		`INSERT INTO campaign (id, name, created_at) VALUES ('c1', 'n', 1)`,
		`INSERT INTO asset (id, campaign_id, sha256, mime, size, width, height, original_name, kind, created_at)
		 VALUES ('a1', 'c1', '` + strings.Repeat("0", 64) + `', 'image/png', 1, 1, 1, 'x.png', 'handout', 1)`,
		`INSERT INTO chat_message (id, campaign_id, kind, visibility, recipients, payload, created_at)
		 VALUES ('m1', 'c1', 'handout', 'public', '[]', '{}', 1)`,
		`INSERT INTO chat_message_asset (message_id, asset_id) VALUES ('m1', 'a1')`,
	} {
		if _, err := db.Exec(q); err != nil {
			t.Fatalf("%s: %v", q, err)
		}
	}

	if err := applyMigrations(ctx, db, ms); err != nil {
		t.Fatal(err)
	}
	var n int
	if err := db.QueryRow(`SELECT count(*) FROM chat_message_asset WHERE message_id = 'm1' AND asset_id = 'a1'`).Scan(&n); err != nil || n != 1 {
		t.Fatalf("handout assets = %d, %v; want 1", n, err)
	}
	if tableExists(t, db, "chat_message_asset_keep") || tableExists(t, db, "chat_message_new") {
		t.Error("temporary tables must be gone")
	}
	rows, err := db.Query(`PRAGMA foreign_key_check`)
	if err != nil {
		t.Fatal(err)
	}
	if rows.Next() {
		t.Error("foreign_key_check must be empty")
	}
	_ = rows.Close()

	insert := `INSERT INTO chat_message (id, campaign_id, kind, visibility, recipients, payload, created_at)
		 VALUES (?, 'c1', 'action', ?, '[]', '{}', 2)`
	if _, err := db.Exec(insert, "act-public", "public"); err != nil {
		t.Errorf("public action: %v", err)
	}
	if _, err := db.Exec(insert, "act-gm", "gm"); err == nil {
		t.Error("an action must be public")
	}
	if _, err := db.Exec(`INSERT INTO character (id, campaign_id, system_id, name, field_values, created_at, updated_at)
		VALUES ('ch', 'c1', 'example', 'Ия', '[1]', 1, 1)`); err == nil {
		t.Error("character values must be an object")
	}
}

func TestMigration14ShowsEveryProperty(t *testing.T) {
	ctx := context.Background()
	db := openTestDB(t)
	sub, err := fs.Sub(migrationFiles, "migrations")
	if err != nil {
		t.Fatal(err)
	}
	ms, err := loadMigrations(sub)
	if err != nil {
		t.Fatal(err)
	}
	if len(ms) < 14 || ms[13].name != "0014_wiki_view_visible.sql" {
		t.Fatalf("migration 14 = %+v", ms)
	}
	if err := applyMigrations(ctx, db, ms[:13]); err != nil {
		t.Fatal(err)
	}
	for _, q := range []string{
		`INSERT INTO campaign (id, name, created_at) VALUES ('c1', 'n', 1)`,
		`INSERT INTO wiki_page (id, campaign_id, kind, title, position, content, content_text, version, created_at, updated_at)
		 VALUES ('db', 'c1', 'database', 'DB', 0, '{}', '', 1, 1, 1)`,
		`INSERT INTO wiki_property (id, database_page_id, name, type, position) VALUES ('p2', 'db', 'B', 'text', 1)`,
		`INSERT INTO wiki_property (id, database_page_id, name, type, position) VALUES ('p1', 'db', 'A', 'text', 0)`,
		`INSERT INTO wiki_view (id, database_page_id, name, kind, config, position)
		 VALUES ('v1', 'db', 'T', 'table', '{"filters":[],"sorts":[],"visible":[],"widths":{}}', 0)`,
	} {
		if _, err := db.Exec(q); err != nil {
			t.Fatalf("%s: %v", q, err)
		}
	}
	if err := applyMigrations(ctx, db, ms); err != nil {
		t.Fatal(err)
	}
	var config string
	if err := db.QueryRow(`SELECT config FROM wiki_view WHERE id = 'v1'`).Scan(&config); err != nil {
		t.Fatal(err)
	}
	if want := `{"filters":[],"sorts":[],"visible":["p1","p2"],"widths":{}}`; config != want {
		t.Errorf("config = %s, want %s", config, want)
	}
}
