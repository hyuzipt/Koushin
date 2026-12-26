package main

// wrapped.go connects Koushin Wrapped (internal/wrapped) to the app.

import (
	"context"
	"strings"

	"koushin/internal/stats"
	"koushin/internal/wrapped"
)

func setupWrapped() {
	wrapped.Setup(wrapped.App{
		StatsDir:    statsDir,
		StatsDB:     func() *stats.Store { return statsDB },
		Feature:     statsFeature,
		LoadAccount: store.Load,
		Account: func() (string, int) {
			store.mu.RLock()
			defer store.mu.RUnlock()
			return strings.TrimSpace(store.AccessToken), store.UserID
		},
		UserAgent:       func() string { return loadConfig().UserAgent },
		AniListCooldown: anilistCooldown,
		AniListPauseFor: anilistPauseFor,
		Themes: func(ctx context.Context, aniID int, ua string) ([]wrapped.Theme, error) {
			a, err := getAnimeThemes(ctx, aniID, ua)
			return wrappedThemes(a), err
		},
		Log:         logAppend,
		OpenBrowser: openBrowser,
		MessageBox:  messageBox,
	})
}

// wrappedThemes converts a show's themes, each with its first audio file.
func wrappedThemes(a *atAnime) []wrapped.Theme {
	if a == nil {
		return nil
	}
	var list []wrapped.Theme
	for _, t := range a.Themes {
		th := wrapped.Theme{ID: t.ID, Type: t.Type, Slug: t.Slug, Group: t.Group, Song: t.Song, Artist: t.Artist}
		for _, e := range t.Entries {
			if e.Audio != "" {
				th.Audio = e.Audio
				break
			}
		}
		list = append(list, th)
	}
	return list
}
