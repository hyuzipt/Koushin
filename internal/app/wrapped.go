package app

// wrapped.go connects Koushin Wrapped (internal/wrapped) to the app.

import (
	"context"
	"strings"

	"koushin/internal/anilist"
	"koushin/internal/anime"
	"koushin/internal/config"
	"koushin/internal/record"
	"koushin/internal/stats"
	"koushin/internal/util"
	"koushin/internal/winapi"
	"koushin/internal/wrapped"
)

func setupWrapped() {
	wrapped.Setup(wrapped.App{
		StatsDir:    record.Dir,
		StatsDB:     func() *stats.Store { return record.DB },
		Feature:     record.Feature,
		LoadAccount: config.Store.Load,
		Account: func() (string, int) {
			config.Store.Mu.RLock()
			defer config.Store.Mu.RUnlock()
			return strings.TrimSpace(config.Store.AccessToken), config.Store.UserID
		},
		UserAgent:       func() string { return config.Load().UserAgent },
		AniListCooldown: anilist.Cooldown,
		AniListPauseFor: anilist.PauseFor,
		Themes: func(ctx context.Context, aniID int, ua string) ([]wrapped.Theme, error) {
			a, err := anime.GetThemes(ctx, aniID, ua)
			return wrappedThemes(a), err
		},
		Log:         util.Log,
		OpenBrowser: winapi.OpenBrowser,
		MessageBox:  winapi.MessageBox,
	})
}

// wrappedThemes converts a show's themes, each with its first audio file.
func wrappedThemes(a *anime.AnimeThemes) []wrapped.Theme {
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
