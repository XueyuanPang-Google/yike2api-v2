// Package accounts owns the on-disk account pool shared by every UI.
package accounts

import (
	"crypto/rand"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"os"
	"path/filepath"
	"sort"
	"strings"
	"sync"
	"time"
)

const timeLayout = "2006-01-02T15:04:05.000Z"

func Now() string {
	return time.Now().UTC().Format(timeLayout)
}

// NewUUID returns a random RFC 4122 version 4 UUID.
func NewUUID() string {
	var b [16]byte
	if _, err := rand.Read(b[:]); err != nil {
		return fmt.Sprintf("%d", time.Now().UnixNano())
	}
	b[6] = (b[6] & 0x0f) | 0x40
	b[8] = (b[8] & 0x3f) | 0x80
	var dst [36]byte
	hex.Encode(dst[0:8], b[0:4])
	dst[8] = '-'
	hex.Encode(dst[9:13], b[4:6])
	dst[13] = '-'
	hex.Encode(dst[14:18], b[6:8])
	dst[18] = '-'
	hex.Encode(dst[19:23], b[8:10])
	dst[23] = '-'
	hex.Encode(dst[24:36], b[10:16])
	return string(dst[:])
}

type User struct {
	UID         string `json:"uid"`
	NickName    string `json:"nickName,omitempty"`
	RealName    string `json:"realName,omitempty"`
	UnitName    string `json:"unitName,omitempty"`
	StageName   string `json:"stageName,omitempty"`
	SubjectName string `json:"subjectName,omitempty"`
	PhotoURL    string `json:"photoUrl,omitempty"`
}

type Account struct {
	ID         string  `json:"id"`
	Token      string  `json:"token"`
	User       *User   `json:"user,omitempty"`
	Enabled    bool    `json:"enabled"`
	Status     string  `json:"status,omitempty"`
	LastError  *string `json:"lastError,omitempty"`
	CreatedAt  string  `json:"createdAt,omitempty"`
	LastUsedAt string  `json:"lastUsedAt,omitempty"`
	Source     string  `json:"source,omitempty"`
}

type PublicAccount struct {
	ID          string  `json:"id"`
	UID         string  `json:"uid"`
	NickName    string  `json:"nickName"`
	UnitName    string  `json:"unitName"`
	StageName   string  `json:"stageName"`
	SubjectName string  `json:"subjectName"`
	PhotoURL    string  `json:"photoUrl"`
	Status      string  `json:"status"`
	Enabled     bool    `json:"enabled"`
	TokenTail   string  `json:"tokenTail"`
	CreatedAt   string  `json:"createdAt"`
	LastUsedAt  *string `json:"lastUsedAt"`
	LastError   *string `json:"lastError"`
}

func (a *Account) Public() PublicAccount {
	uid, nick, unit, stage, subject, photo := "", "", "", "", "", ""
	if a.User != nil {
		uid = a.User.UID
		nick = firstNonEmpty(a.User.NickName, a.User.RealName)
		unit = a.User.UnitName
		stage = a.User.StageName
		subject = a.User.SubjectName
		photo = a.User.PhotoURL
	}
	status := a.Status
	if status == "" {
		status = "ok"
	}
	tail := ""
	if len(a.Token) > 6 {
		tail = a.Token[len(a.Token)-6:]
	} else {
		tail = a.Token
	}
	var lastUsed *string
	if a.LastUsedAt != "" {
		v := a.LastUsedAt
		lastUsed = &v
	}
	var lastErr *string
	if a.LastError != nil && *a.LastError != "" {
		v := *a.LastError
		lastErr = &v
	}
	return PublicAccount{
		ID: a.ID, UID: uid, NickName: nick, UnitName: unit, StageName: stage,
		SubjectName: subject, PhotoURL: photo, Status: status, Enabled: a.Enabled,
		TokenTail: tail, CreatedAt: a.CreatedAt, LastUsedAt: lastUsed, LastError: lastErr,
	}
}

func firstNonEmpty(values ...string) string {
	for _, v := range values {
		if v != "" {
			return v
		}
	}
	return ""
}

type accountJSON struct {
	ID         string  `json:"id"`
	Token      string  `json:"token"`
	User       *User   `json:"user"`
	Enabled    *bool   `json:"enabled"`
	Status     string  `json:"status"`
	LastError  *string `json:"lastError"`
	CreatedAt  string  `json:"createdAt"`
	LastUsedAt string  `json:"lastUsedAt"`
	Source     string  `json:"source"`
}

type Store struct {
	mu       sync.Mutex
	dir      string
	file     string
	accounts []*Account
}

// Open loads dataDir/accounts.json, migrating a legacy auth.json on first run.
func Open(dataDir string) (*Store, error) {
	if dataDir == "" {
		dataDir = "data"
	}
	if err := os.MkdirAll(dataDir, 0o700); err != nil {
		return nil, err
	}
	s := &Store{dir: dataDir, file: filepath.Join(dataDir, "accounts.json")}
	if err := s.load(); err != nil {
		return nil, err
	}
	return s, nil
}

func (s *Store) load() error {
	raw, err := os.ReadFile(s.file)
	if err == nil {
		var file struct {
			Accounts []json.RawMessage `json:"accounts"`
		}
		if err := json.Unmarshal(raw, &file); err != nil {
			return err
		}
		for _, item := range file.Accounts {
			var row accountJSON
			if err := json.Unmarshal(item, &row); err != nil || row.Token == "" {
				continue
			}
			acc := &Account{
				ID: row.ID, Token: row.Token, User: row.User, Status: row.Status,
				LastError: row.LastError, CreatedAt: row.CreatedAt,
				LastUsedAt: row.LastUsedAt, Source: row.Source, Enabled: true,
			}
			if row.Enabled != nil {
				acc.Enabled = *row.Enabled
			}
			if acc.ID == "" {
				acc.ID = NewUUID()
			}
			if acc.Status == "" {
				acc.Status = "ok"
			}
			s.accounts = append(s.accounts, acc)
		}
	} else if !os.IsNotExist(err) {
		return err
	}
	if len(s.accounts) == 0 {
		if legacy, err := os.ReadFile(filepath.Join(s.dir, "auth.json")); err == nil {
			var row struct {
				Token   string `json:"token"`
				User    *User  `json:"user"`
				SavedAt string `json:"savedAt"`
				Source  string `json:"source"`
			}
			if json.Unmarshal(legacy, &row) == nil && row.Token != "" {
				acc := &Account{
					ID: NewUUID(), Token: row.Token, User: row.User, Enabled: true,
					Status: "ok", CreatedAt: row.SavedAt, Source: row.Source,
				}
				if acc.CreatedAt == "" {
					acc.CreatedAt = Now()
				}
				s.accounts = []*Account{acc}
				_ = s.persistLocked()
			}
		}
	}
	return nil
}

func (s *Store) persistLocked() error {
	body, err := json.MarshalIndent(struct {
		Accounts []*Account `json:"accounts"`
	}{Accounts: s.accounts}, "", "  ")
	if err != nil {
		return err
	}
	body = append(body, '\n')
	tmp := fmt.Sprintf("%s.%d.tmp", s.file, time.Now().UnixNano())
	if err := os.WriteFile(tmp, body, 0o600); err != nil {
		return err
	}
	if err := os.Rename(tmp, s.file); err != nil {
		_ = os.Remove(tmp)
		return err
	}
	return nil
}

// List returns the public view of every account, in insertion order.
func (s *Store) List() []PublicAccount {
	s.mu.Lock()
	defer s.mu.Unlock()
	out := make([]PublicAccount, 0, len(s.accounts))
	for _, acc := range s.accounts {
		out = append(out, acc.Public())
	}
	return out
}

// Pick returns enabled, non-invalid accounts ordered least-recently-used first.
func (s *Store) Pick() []Account {
	s.mu.Lock()
	defer s.mu.Unlock()
	out := make([]Account, 0, len(s.accounts))
	for _, acc := range s.accounts {
		if !acc.Enabled || acc.Status == "invalid" || acc.Token == "" {
			continue
		}
		out = append(out, *acc)
	}
	sort.SliceStable(out, func(i, j int) bool {
		return out[i].LastUsedAt < out[j].LastUsedAt
	})
	return out
}

// CountEnabled reports how many enabled accounts are present.
func (s *Store) CountEnabled() int {
	s.mu.Lock()
	defer s.mu.Unlock()
	n := 0
	for _, acc := range s.accounts {
		if acc.Enabled {
			n++
		}
	}
	return n
}

// Upsert adds or refreshes an account by UID (falling back to token match).
func (s *Store) Upsert(token string, user *User, source string) (PublicAccount, error) {
	s.mu.Lock()
	defer s.mu.Unlock()
	idx := -1
	for i, acc := range s.accounts {
		if user != nil && user.UID != "" && acc.User != nil && acc.User.UID == user.UID {
			idx = i
			break
		}
		if acc.Token == token {
			idx = i
			break
		}
	}
	if idx >= 0 {
		old := s.accounts[idx]
		next := &Account{
			ID: old.ID, Token: token, User: user, Enabled: true, Status: "ok",
			CreatedAt: old.CreatedAt, LastUsedAt: old.LastUsedAt, Source: source,
		}
		if next.User == nil {
			next.User = old.User
		}
		if next.CreatedAt == "" {
			next.CreatedAt = Now()
		}
		s.accounts[idx] = next
		if err := s.persistLocked(); err != nil {
			return PublicAccount{}, err
		}
		return next.Public(), nil
	}
	next := &Account{
		ID: NewUUID(), Token: token, User: user, Enabled: true, Status: "ok",
		CreatedAt: Now(), Source: source,
	}
	s.accounts = append(s.accounts, next)
	if err := s.persistLocked(); err != nil {
		return PublicAccount{}, err
	}
	return next.Public(), nil
}

// Update mutates one account by ID and persists the result.
func (s *Store) Update(id string, fn func(*Account)) error {
	s.mu.Lock()
	defer s.mu.Unlock()
	for _, acc := range s.accounts {
		if acc.ID == id {
			fn(acc)
			return s.persistLocked()
		}
	}
	return nil
}

// Remove deletes one account by ID.
func (s *Store) Remove(id string) error {
	s.mu.Lock()
	defer s.mu.Unlock()
	next := s.accounts[:0]
	for _, acc := range s.accounts {
		if acc.ID != id {
			next = append(next, acc)
		}
	}
	s.accounts = next
	return s.persistLocked()
}

// Clear removes every account.
func (s *Store) Clear() error {
	s.mu.Lock()
	defer s.mu.Unlock()
	s.accounts = nil
	return s.persistLocked()
}

// MarkUsed records a successful upstream request.
func (s *Store) MarkUsed(id string) error {
	return s.Update(id, func(a *Account) {
		a.Status = "ok"
		a.LastError = nil
		a.LastUsedAt = Now()
	})
}

// MarkInvalid marks an account as needing a fresh login.
func (s *Store) MarkInvalid(id string, message string) error {
	return s.Update(id, func(a *Account) {
		a.Status = "invalid"
		v := message
		a.LastError = &v
		a.LastUsedAt = Now()
	})
}

// MarkLimited marks an account as rate-limited but still selectable later.
func (s *Store) MarkLimited(id string, message string) error {
	return s.Update(id, func(a *Account) {
		a.Status = "limited"
		v := message
		a.LastError = &v
		a.LastUsedAt = Now()
	})
}

// ValidateToken rejects tokens that would break the Cookie header.
func ValidateToken(token string) error {
	if token == "" {
		return fmt.Errorf("token 不能为空")
	}
	for _, r := range token {
		if r <= 0x20 || r >= 0x7f || strings.ContainsRune(";\"\\", r) {
			return fmt.Errorf("token 格式不合法")
		}
	}
	return nil
}
