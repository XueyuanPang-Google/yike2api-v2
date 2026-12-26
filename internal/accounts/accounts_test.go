package accounts

import (
	"encoding/json"
	"os"
	"path/filepath"
	"testing"
)

func TestStoreLifecycle(t *testing.T) {
	dir := t.TempDir()
	store, err := Open(dir)
	if err != nil {
		t.Fatal(err)
	}
	acc, err := store.Upsert("tok1", &User{UID: "u1", NickName: "A"}, "test")
	if err != nil {
		t.Fatal(err)
	}
	if acc.UID != "u1" || acc.TokenTail != "tok1" || !acc.Enabled {
		t.Fatalf("unexpected public account: %#v", acc)
	}
	if _, err := store.Upsert("tok1", &User{UID: "u1", NickName: "B"}, "test"); err != nil {
		t.Fatal(err)
	}
	if got := len(store.List()); got != 1 {
		t.Fatalf("upsert by uid should update, got %d accounts", got)
	}
	if err := store.MarkUsed(acc.ID); err != nil {
		t.Fatal(err)
	}
	picked := store.Pick()
	if len(picked) != 1 || picked[0].LastUsedAt == "" {
		t.Fatalf("unexpected picked accounts: %#v", picked)
	}
	if err := store.MarkInvalid(acc.ID, "HTTP 401"); err != nil {
		t.Fatal(err)
	}
	if len(store.Pick()) != 0 {
		t.Fatal("invalid account must not be picked")
	}
	store2, err := Open(dir)
	if err != nil {
		t.Fatal(err)
	}
	list := store2.List()
	if len(list) != 1 || list[0].Status != "invalid" {
		t.Fatalf("persistence failed: %#v", list)
	}
}

func TestLegacyAuthMigration(t *testing.T) {
	dir := t.TempDir()
	legacy := map[string]any{
		"token": "legacy-token", "savedAt": "2026-01-01T00:00:00.000Z",
		"user": map[string]any{"uid": "u9", "nickName": "Legacy"},
	}
	raw, _ := json.Marshal(legacy)
	if err := os.WriteFile(filepath.Join(dir, "auth.json"), raw, 0o600); err != nil {
		t.Fatal(err)
	}
	store, err := Open(dir)
	if err != nil {
		t.Fatal(err)
	}
	list := store.List()
	if len(list) != 1 || list[0].UID != "u9" || list[0].TokenTail != "-token" {
		t.Fatalf("legacy migration failed: %#v", list)
	}
	if _, err := os.Stat(filepath.Join(dir, "accounts.json")); err != nil {
		t.Fatal("accounts.json should be written")
	}
}
