package config

import (
	"encoding/json"
	"os"
	"path/filepath"
	"strings"
	"sync"

	"koushin/internal/util"
)

// authStore holds the AniList session and every user setting. It is
// persisted to auth.json in the app data folder.
type authStore struct {
	Mu   sync.RWMutex
	Path string

	AccessToken     string
	Username        string
	UserID          int
	ShowAniProfile  bool
	AniListTracking bool

	DiscordRPC      bool
	WarnFiller      bool
	RunOnStartup    bool
	SuwayomiEnabled bool // show manga read in Suwayomi

	// PartySyncAniList is the last choice for "Also update my AniList" when
	// joining a watch party.
	PartySyncAniList bool
	// PartyShareAniList is the last choice for "Share my AniList name" on the
	// join page (on by default). Hosting uses the same choice.
	PartyShareAniList bool
}

// authFile is the on-disk layout of auth.json. Pointer fields default to
// true when they are missing from older files.
type authFile struct {
	AccessToken     string `json:"access_token"`
	Username        string `json:"username"`
	UserID          int    `json:"user_id"`
	ShowAniProfile  bool   `json:"show_ani_profile"`
	AniListTracking *bool  `json:"anilist_tracking"`

	DiscordRPC        *bool `json:"discord_rpc"`
	WarnFiller        bool  `json:"warn_filler"`
	RunOnStartup      bool  `json:"run_on_startup"`
	SuwayomiEnabled   *bool `json:"suwayomi_enabled"`
	PartySyncAniList  *bool `json:"party_sync_anilist"`
	PartyShareAniList *bool `json:"party_share_anilist"`
}

func boolOr(p *bool, def bool) bool {
	if p == nil {
		return def
	}
	return *p
}

func (a *authStore) File() string { return filepath.Join(a.Path, "auth.json") }

func (a *authStore) Load() {
	a.Mu.Lock()
	defer a.Mu.Unlock()
	b, err := os.ReadFile(a.File())
	if err != nil {
		return
	}
	var f authFile
	if json.Unmarshal(b, &f) != nil {
		return
	}
	a.AccessToken = f.AccessToken
	a.Username = f.Username
	a.UserID = f.UserID
	a.ShowAniProfile = f.ShowAniProfile
	a.AniListTracking = boolOr(f.AniListTracking, true)

	a.DiscordRPC = boolOr(f.DiscordRPC, true)
	a.WarnFiller = f.WarnFiller
	a.RunOnStartup = f.RunOnStartup
	a.SuwayomiEnabled = boolOr(f.SuwayomiEnabled, true)
	a.PartySyncAniList = boolOr(f.PartySyncAniList, true)
	a.PartyShareAniList = boolOr(f.PartyShareAniList, true)
}

func (a *authStore) Save() {
	a.Mu.RLock()
	f := authFile{
		AccessToken:     a.AccessToken,
		Username:        a.Username,
		UserID:          a.UserID,
		ShowAniProfile:  a.ShowAniProfile,
		AniListTracking: &a.AniListTracking,

		DiscordRPC:        &a.DiscordRPC,
		WarnFiller:        a.WarnFiller,
		RunOnStartup:      a.RunOnStartup,
		SuwayomiEnabled:   &a.SuwayomiEnabled,
		PartySyncAniList:  &a.PartySyncAniList,
		PartyShareAniList: &a.PartyShareAniList,
	}
	b, _ := json.MarshalIndent(f, "", "  ")
	a.Mu.RUnlock()
	_ = os.WriteFile(a.File(), b, 0600)
}

// ClearAniList signs out of AniList. Other settings are left untouched.
func (a *authStore) ClearAniList() {
	a.Mu.Lock()
	a.AccessToken = ""
	a.Username = ""
	a.UserID = 0
	a.ShowAniProfile = false
	a.Mu.Unlock()
	a.Save()
}

// Toggle flips a boolean setting under the lock, saves, and returns the new value.
func (a *authStore) Toggle(field *bool) bool {
	a.Mu.Lock()
	*field = !*field
	on := *field
	a.Mu.Unlock()
	a.Save()
	return on
}

func (a *authStore) SuwayomiOn() bool {
	a.Mu.RLock()
	defer a.Mu.RUnlock()
	return a.SuwayomiEnabled
}

func (a *authStore) WarnFillerOn() bool {
	a.Mu.RLock()
	defer a.Mu.RUnlock()
	return a.WarnFiller
}

var Store = &authStore{Path: util.AppDataDir(), WarnFiller: true, DiscordRPC: true, AniListTracking: true, SuwayomiEnabled: true, PartySyncAniList: true, PartyShareAniList: true}

// overrideStore remembers manual "Select correct anime" picks, keyed by series.
type overrideStore struct {
	mu   sync.RWMutex
	Path string
	ByK  map[string]int
}

func (o *overrideStore) file() string { return filepath.Join(o.Path, "overrides.json") }

func (o *overrideStore) Load() {
	o.mu.Lock()
	defer o.mu.Unlock()
	if o.ByK == nil {
		o.ByK = make(map[string]int)
	}
	b, err := os.ReadFile(o.file())
	if err != nil {
		return
	}
	var tmp struct {
		ByK map[string]int `json:"by_key"`
	}
	if json.Unmarshal(b, &tmp) == nil && tmp.ByK != nil {
		o.ByK = tmp.ByK
	}
}

func (o *overrideStore) Save() {
	o.mu.RLock()
	b, _ := json.MarshalIndent(struct {
		ByK map[string]int `json:"by_key"`
	}{ByK: o.ByK}, "", "  ")
	o.mu.RUnlock()
	_ = os.WriteFile(o.file(), b, 0600)
}

func (o *overrideStore) Get(key string) int {
	key = strings.TrimSpace(key)
	if key == "" {
		return 0
	}
	o.mu.RLock()
	defer o.mu.RUnlock()
	return o.ByK[key]
}

func (o *overrideStore) Set(key string, mediaID int) {
	key = strings.TrimSpace(key)
	if key == "" || mediaID <= 0 {
		return
	}
	o.mu.Lock()
	if o.ByK == nil {
		o.ByK = make(map[string]int)
	}
	o.ByK[key] = mediaID
	o.mu.Unlock()
	o.Save()
}

var Overrides = &overrideStore{Path: util.AppDataDir()}
