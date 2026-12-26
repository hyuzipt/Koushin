package app

// themes_tray.go shows the opening/ending of the episode being watched in
// the tray menu ("OP: <song> - <artist>"), from the AnimeThemes lookup made
// once when the anime is identified. Clicking one opens its AnimeThemes page.

import (
	"context"
	"strings"
	"sync"
	"sync/atomic"

	"github.com/getlantern/systray"

	"koushin/internal/anime"
	"koushin/internal/config"
	"koushin/internal/record"
	"koushin/internal/stats"
	"koushin/internal/util"
	"koushin/internal/winapi"
)

// themeSlots is how many OP/ED entries the menu can show. When an episode
// can't be placed and there are more candidates than this, none are shown.
const themeSlots = 4

var themeMenu struct {
	mu    sync.Mutex
	items [themeSlots]*systray.MenuItem
	sep   *systray.MenuItem // the line under the entries, hidden with them
	shown [themeSlots]anime.EpisodeTheme
	want  string // key of the file whose themes may be shown ("" = none)
}

// themesNow hands the current file's themes to the playback loop, which
// attaches them to the watch session (the tracker isn't goroutine-safe).
var themesNow struct {
	mu   sync.Mutex
	key  string
	refs []stats.ThemeRef
	gen  atomic.Int64
}

// addThemeMenu creates the (hidden) OP/ED entries and the line under them.
func addThemeMenu() {
	for i := range themeMenu.items {
		item := systray.AddMenuItem("OP", "Open on AnimeThemes")
		item.Hide()
		themeMenu.items[i] = item
		go func(i int, item *systray.MenuItem) {
			for range item.ClickedCh {
				themeMenu.mu.Lock()
				t := themeMenu.shown[i]
				themeMenu.mu.Unlock()
				if t.URL != "" {
					record.Feature("animethemes." + strings.ToLower(t.Type))
					winapi.OpenBrowser(anime.WorkingThemeURL(context.Background(), t, config.Load().UserAgent))
				}
			}
		}(i, item)
	}
	sep := systray.AddSeparatorItem()
	sep.Hide()
	themeMenu.mu.Lock()
	themeMenu.sep = sep
	themeMenu.mu.Unlock()
}

// trayThemesFor starts showing themes for a new file: the old entries are
// hidden, and only results for key are shown from now on.
func trayThemesFor(key string) {
	themeMenu.mu.Lock()
	themeMenu.want = key
	themeMenu.mu.Unlock()
	traySetThemes(key, nil)
}

// trayClearThemes hides the entries (nothing playing).
func trayClearThemes() { trayThemesFor("") }

// traySetThemes shows the themes of the file key, if it's still playing.
func traySetThemes(key string, list []anime.EpisodeTheme) {
	list = fitThemes(list)
	themeMenu.mu.Lock()
	defer themeMenu.mu.Unlock()
	if key != themeMenu.want {
		return
	}
	single := map[string]bool{}
	for _, typ := range []string{"OP", "ED"} {
		n := 0
		for _, t := range list {
			if t.Type == typ && t.Exact {
				n++
			}
		}
		single[typ] = n == 1
	}
	for i, item := range themeMenu.items {
		if item == nil {
			continue
		}
		if i >= len(list) {
			themeMenu.shown[i] = anime.EpisodeTheme{}
			item.Hide()
			continue
		}
		t := list[i]
		themeMenu.shown[i] = t
		label := t.Slug
		if t.Exact && single[t.Type] {
			label = t.Type
		}
		item.SetTitle(menuText(themeLabel(label, t)))
		tip := "Open on AnimeThemes"
		if !t.Exact {
			tip = "AnimeThemes doesn't say which episodes use this theme. Open on AnimeThemes"
		}
		item.SetTooltip(tip)
		item.Show()
	}
	if themeMenu.sep != nil {
		if len(list) > 0 {
			themeMenu.sep.Show()
		} else {
			themeMenu.sep.Hide()
		}
	}
}

// fitThemes keeps what fits in the menu: everything, else only the themes
// placed in the episode, else nothing (never a silent pick).
func fitThemes(list []anime.EpisodeTheme) []anime.EpisodeTheme {
	if len(list) <= themeSlots {
		return list
	}
	var exact []anime.EpisodeTheme
	for _, t := range list {
		if t.Exact {
			exact = append(exact, t)
		}
	}
	if len(exact) <= themeSlots {
		return exact
	}
	return nil
}

func themeLabel(prefix string, t anime.EpisodeTheme) string {
	s := prefix + ": " + util.FirstNonEmpty(t.Song, "(unknown song)")
	if t.Artist != "" {
		s += " - " + t.Artist
	}
	return s
}

// menuText shortens a menu title and escapes "&" (a mnemonic in Windows menus).
func menuText(s string) string {
	r := []rune(strings.TrimSpace(s))
	if len(r) > 70 {
		s = string(r[:69]) + "…"
	}
	return strings.ReplaceAll(s, "&", "&&")
}

// lookupThemes finds the themes of an identified episode (once; cached) and
// shows them. Runs in its own goroutine so playback tracking never waits.
func lookupThemes(ctx context.Context, key string, aniID int, ep string, totalEps int) {
	defer util.LogPanic("animethemes")
	if aniID <= 0 {
		return
	}
	a, err := anime.GetThemes(ctx, aniID, config.Load().UserAgent)
	if err != nil {
		util.Log("animethemes: ", err.Error())
	}
	if a == nil {
		return
	}
	list := anime.ThemesForEpisode(a, ep, totalEps)
	themesNow.mu.Lock()
	themesNow.key, themesNow.refs = key, anime.ThemeRefs(list)
	themesNow.mu.Unlock()
	themesNow.gen.Add(1)
	traySetThemes(key, list)
}

// takeThemes returns the latest lookup result if it's newer than *seen.
// It's one atomic load when nothing changed.
func takeThemes(seen *int64) (key string, refs []stats.ThemeRef, ok bool) {
	g := themesNow.gen.Load()
	if g == *seen {
		return "", nil, false
	}
	*seen = g
	themesNow.mu.Lock()
	defer themesNow.mu.Unlock()
	return themesNow.key, themesNow.refs, true
}
