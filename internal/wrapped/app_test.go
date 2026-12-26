package wrapped

import (
	"context"
	"time"

	"koushin/internal/stats"
)

// A stand-in for the rest of Koushin.
var (
	testPausedUntil time.Time
	testThemes      = map[int][]Theme{}
)

func init() {
	Setup(App{
		StatsDir:        func() string { return "" },
		StatsDB:         func() *stats.Store { return nil },
		Feature:         func(string) {},
		LoadAccount:     func() {},
		Account:         func() (string, int) { return "", 0 },
		UserAgent:       func() string { return "" },
		AniListCooldown: func() time.Duration { return time.Until(testPausedUntil) },
		AniListPauseFor: func(d time.Duration) {
			if until := time.Now().Add(d); until.After(testPausedUntil) {
				testPausedUntil = until
			}
		},
		Themes:      func(_ context.Context, aniID int, _ string) ([]Theme, error) { return testThemes[aniID], nil },
		Log:         func(...string) {},
		OpenBrowser: func(string) {},
		MessageBox:  func(string, string, uint32) int { return 0 },
	})
}
