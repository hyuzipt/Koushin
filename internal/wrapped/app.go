package wrapped

// app.go is where Wrapped meets the rest of Koushin: what it needs from the
// app (App, set once with Setup), and small helpers of its own.

import (
	"context"
	"crypto/rand"
	"encoding/base64"
	"encoding/json"
	"errors"
	"fmt"
	"net/http"
	"strings"
	"time"

	"koushin/internal/stats"
)

// App is what Wrapped uses from the rest of Koushin.
type App struct {
	StatsDir func() string       // the statistics folder
	StatsDB  func() *stats.Store // nil when statistics are off
	Feature  func(name string)   // records a local "feature" statistic

	LoadAccount func()                         // reads the saved account (test builds)
	Account     func() (token string, uid int) // the AniList account, if signed in
	UserAgent   func() string

	// AniList's rate limit is shared with everything else Koushin asks.
	AniListCooldown func() time.Duration
	AniListPauseFor func(time.Duration)

	// Themes looks up a show's openings and endings on AnimeThemes. It may
	// return older ones together with an error.
	Themes func(ctx context.Context, aniID int, ua string) ([]Theme, error)

	Log         func(parts ...string)
	OpenBrowser func(url string)
	MessageBox  func(title, text string, style uint32) int
}

// Theme is an opening or ending on AnimeThemes.
type Theme struct {
	ID     int
	Type   string // "OP" or "ED"
	Slug   string // "OP1"
	Group  bool
	Song   string
	Artist string
	Audio  string // address of its audio, or ""
}

var app App

// Setup connects Wrapped to the app. Call it before anything else here.
func Setup(a App) { app = a }

func statsDir() string                                { return app.StatsDir() }
func statsFeature(name string)                        { app.Feature(name) }
func anilistCooldown() time.Duration                  { return app.AniListCooldown() }
func anilistPauseFor(d time.Duration)                 { app.AniListPauseFor(d) }
func logAppend(parts ...string)                       { app.Log(parts...) }
func openBrowser(u string)                            { app.OpenBrowser(u) }
func messageBox(title, text string, style uint32) int { return app.MessageBox(title, text, style) }

// Message box styles (MB_* in the Windows API).
const (
	mbOK        = 0x00000000
	mbIconInfo  = 0x00000040
	mbIconError = 0x00000010
)

const anilistGQLURL = "https://graphql.anilist.co"

var errAniListRateLimited = errors.New("anilist rate limited")

// AniList's list statuses.
const (
	aniStatusCurrent   = "CURRENT"
	aniStatusPlanning  = "PLANNING"
	aniStatusCompleted = "COMPLETED"
	aniStatusDropped   = "DROPPED"
	aniStatusPaused    = "PAUSED"
	aniStatusRepeating = "REPEATING"
)

func firstNonEmpty(vals ...string) string {
	for _, v := range vals {
		if strings.TrimSpace(v) != "" {
			return v
		}
	}
	return ""
}

func randBase64URL(n int) string {
	b := make([]byte, n)
	if _, err := rand.Read(b); err != nil {
		return fmt.Sprintf("%d", time.Now().UnixNano())
	}
	return base64.RawURLEncoding.EncodeToString(b)
}

func writeJSON(w http.ResponseWriter, status int, v any) {
	w.Header().Set("Content-Type", "application/json")
	w.Header().Set("Cache-Control", "no-store")
	w.WriteHeader(status)
	_ = json.NewEncoder(w).Encode(v)
}
