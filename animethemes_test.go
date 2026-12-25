package main

import (
	"context"
	"net/http"
	"net/http/httptest"
	"os"
	"reflect"
	"strings"
	"testing"
	"time"
)

func TestParseEpisodes(t *testing.T) {
	cases := []struct {
		in   string
		want [][2]int
		ok   bool
	}{
		{"1-12", [][2]int{{1, 12}}, true},
		{"1-7, 9-11", [][2]int{{1, 7}, {9, 11}}, true},
		{"13", [][2]int{{13, 13}}, true},
		{"25-", [][2]int{{25, 1 << 30}}, true},
		{"1000", [][2]int{{1000, 1000}}, true},
		{"", nil, false},
		{"OVA", nil, false},
		{"12-3", nil, false},
		{"1-4, BD", nil, false},
	}
	for _, c := range cases {
		got, ok := parseEpisodes(c.in)
		if ok != c.ok || (ok && !reflect.DeepEqual(got, c.want)) {
			t.Errorf("parseEpisodes(%q) = %v, %v; want %v, %v", c.in, got, ok, c.want, c.ok)
		}
	}
}

// bocchi mirrors AnimeThemes' data for Bocchi the Rock!: the OP isn't used
// in episodes 8 and 12, and four EDs cover different episodes.
var bocchi = &atAnime{AniID: 130003, URL: "https://animethemes.moe/anime/bocchi_the_rock", Themes: []atTheme{
	{ID: 1, Type: "OP", Slug: "OP1", Song: "Seishun Complex", Artist: "Kessoku Band", Entries: []atEntry{{Version: 1, Episodes: "1-7, 9-11"}}},
	{ID: 2, Type: "ED", Slug: "ED1", Song: "Distortion!!", Artist: "Kessoku Band", Entries: []atEntry{{Version: 1, Episodes: "1-3"}}},
	{ID: 3, Type: "ED", Slug: "ED2", Song: "Karakara", Artist: "Kessoku Band", Entries: []atEntry{{Version: 1, Episodes: "4-7"}}},
	{ID: 4, Type: "ED", Slug: "ED3", Song: "Nani ga Warui", Artist: "Kessoku Band", Entries: []atEntry{{Version: 1, Episodes: "8-11"}}},
	{ID: 5, Type: "ED", Slug: "ED4", Song: "Korogaru Iwa, Kimi ni Asa ga Furu", Artist: "Kessoku Band", Entries: []atEntry{{Version: 1, Episodes: "12"}}},
	{ID: 6, Type: "OP", Slug: "OP1-Dub", Group: true, Entries: []atEntry{{Version: 1, Episodes: "1-12"}}},
}}

func slugs(list []episodeTheme) string {
	var s []string
	for _, t := range list {
		x := t.Slug
		if !t.Exact {
			x += "?"
		}
		s = append(s, x)
	}
	return strings.Join(s, " ")
}

func TestThemesForEpisode(t *testing.T) {
	cases := []struct {
		a     *atAnime
		ep    string
		total int
		want  string
	}{
		{bocchi, "1", 12, "OP1 ED1"},
		{bocchi, "5", 12, "OP1 ED2"},
		{bocchi, "8", 12, "ED3"}, // no OP in episode 8, no guess
		{bocchi, "12", 12, "ED4"},
		{bocchi, "13", 12, ""},
		// No episode number: every candidate, marked as not placed.
		{bocchi, "", 12, "OP1? ED1? ED2? ED3? ED4?"},
		// Ranges missing on AnimeThemes: candidates, not placed.
		{&atAnime{URL: "https://animethemes.moe/anime/x", Themes: []atTheme{
			{ID: 1, Type: "OP", Slug: "OP1", Entries: []atEntry{{Version: 1}}},
			{ID: 2, Type: "OP", Slug: "OP2", Entries: []atEntry{{Version: 1, Episodes: "13-24"}}},
			{ID: 3, Type: "ED", Slug: "ED1", Entries: []atEntry{{Version: 1, Episodes: "1-24"}}},
		}}, "3", 24, "OP1? ED1"},
		// A movie: everything belongs to its one "episode".
		{&atAnime{URL: "https://animethemes.moe/anime/m", Themes: []atTheme{
			{ID: 1, Type: "OP", Slug: "OP1"}, {ID: 2, Type: "ED", Slug: "ED1"},
		}}, "", 1, "OP1 ED1"},
		{&atAnime{Missing: true}, "1", 12, ""},
		{nil, "1", 12, ""},
	}
	for _, c := range cases {
		if got := slugs(themesForEpisode(c.a, c.ep, c.total)); got != c.want {
			t.Errorf("ep %q: got %q, want %q", c.ep, got, c.want)
		}
	}
	// Versions link to their own page.
	op := &atAnime{URL: "https://animethemes.moe/anime/one_piece", Themes: []atTheme{
		{ID: 1, Type: "OP", Slug: "OP1", Entries: []atEntry{{Version: 1, Episodes: "1-47", Page: "OP1-NCBD1080"}, {Version: 2, Episodes: "1000", Page: "OP1v2"}, {Version: 3, Episodes: "1001"}}},
		{ID: 2, Type: "ED", Slug: "ED1", Entries: []atEntry{{Version: 1, Episodes: "2000"}}},
	}}
	if got := themesForEpisode(op, "1000", 0); len(got) != 1 || got[0].URL != "https://animethemes.moe/anime/one_piece/OP1v2" {
		t.Fatalf("version link: %+v", got)
	}
	if got := themesForEpisode(op, "3", 0); len(got) != 1 || got[0].URL != "https://animethemes.moe/anime/one_piece/OP1-NCBD1080" {
		t.Fatalf("link: %+v", got)
	}
	// No video for the episode's version: another version's page.
	if got := themesForEpisode(op, "1001", 0); len(got) != 1 || got[0].URL != "https://animethemes.moe/anime/one_piece/OP1-NCBD1080" {
		t.Fatalf("version without a video: %+v", got)
	}
	// No video at all: the anime's page, never a link to nothing.
	if got := themesForEpisode(op, "2000", 0); len(got) != 1 || got[0].URL != op.URL {
		t.Fatalf("theme without a video: %+v", got)
	}
}

// The names of real pages on animethemes.moe.
func TestThemePage(t *testing.T) {
	bd, tv := atVideo{Tags: "NCBD1080", Priority: 60}, atVideo{Priority: 20}
	cases := []struct {
		got, want string
	}{
		{themePage("OP", 2, 1, "", []atVideo{bd}), "OP2-NCBD1080"},       // Sword Art Online, episode 15
		{themePage("OP", 2, 2, "", []atVideo{bd}), "OP2v2-NCBD1080"},     // Sword Art Online, episode 18
		{themePage("OP", 1, 2, "", []atVideo{tv, bd}), "OP1v2-NCBD1080"}, // Jujutsu Kaisen
		{themePage("OP", 14, 1, "", []atVideo{{Tags: "Lyrics", Priority: 19}, tv}), "OP14"},
		{themePage("OP", 1, 1, "EN", []atVideo{{Tags: "DVD480", Priority: 50}}), "OP1-EN-DVD480"},
		{themePage("ED", 7, 0, "ShounenHen", []atVideo{tv}), "ED7-ShounenHen"},
		{themePage("OP", 1, 1, "", nil), ""},
	}
	for _, c := range cases {
		if c.got != c.want {
			t.Errorf("got %q, want %q", c.got, c.want)
		}
	}
}

// A click never opens a page that AnimeThemes says doesn't exist.
func TestWorkingThemeURL(t *testing.T) {
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.Method != http.MethodHead {
			t.Errorf("method %s", r.Method)
		}
		switch r.URL.Path {
		case "/a/gone":
			w.WriteHeader(http.StatusNotFound)
		case "/a/down":
			w.WriteHeader(http.StatusServiceUnavailable)
		}
	}))
	anime := srv.URL + "/a"
	for page, want := range map[string]string{"/ok": anime + "/ok", "/gone": anime, "/down": anime + "/down", "": anime} {
		if got := workingThemeURL(context.Background(), episodeTheme{URL: anime + page, AnimeURL: anime}, "koushin/test"); got != want {
			t.Errorf("%q: got %q, want %q", page, got, want)
		}
	}
	srv.Close() // offline: the theme's page, not an error
	if got := workingThemeURL(context.Background(), episodeTheme{URL: anime + "/ok", AnimeURL: anime}, "koushin/test"); got != anime+"/ok" {
		t.Errorf("offline: %q", got)
	}
}

func TestFitThemesAndMenuText(t *testing.T) {
	many := make([]episodeTheme, 6)
	for i := range many {
		many[i].Slug = "OP"
	}
	if got := fitThemes(many); got != nil {
		t.Fatalf("too many unplaced candidates must show nothing: %v", got)
	}
	many[0].Exact, many[1].Exact = true, true
	if got := fitThemes(many); len(got) != 2 {
		t.Fatalf("placed ones should be kept: %v", got)
	}
	if got := menuText("OP: Rock & Roll - A & B"); got != "OP: Rock && Roll - A && B" {
		t.Fatalf("menuText: %q", got)
	}
	if got := []rune(menuText(strings.Repeat("x", 200))); len(got) != 70 {
		t.Fatalf("menuText length %d", len(got))
	}
}

const bocchiResponse = `{"data":{"findAnimeByExternalSite":[
 {"siteUrl":"https:\/\/animethemes.moe\/anime\/wrong","resources":{"nodes":[{"externalId":1}]},"animethemes":[]},
 {"siteUrl":"https:\/\/animethemes.moe\/anime\/bocchi_the_rock","resources":{"nodes":[{"externalId":130003}]},
  "animethemes":[{"id":11829,"type":"OP","sequence":null,"slug":"OP1","group":null,
   "song":{"title":{"romaji":"Seishun Complex","native":null},"performances":[
    {"alias":null,"relevance":2,"artist":{"name":{"main":"Kessoku Band"}}},
    {"alias":null,"relevance":1,"artist":{"name":{"main":"Kessoku Band"}}}]},
   "animethemeentries":[{"version":1,"episodes":"1-7, 9-11","videos":{"nodes":[{"tags":null,"priority":20},{"tags":"NCBD1080","priority":60}]}}]},
   {"id":99,"type":"ED","sequence":1,"slug":"","group":{"slug":"dub"},"song":null,
   "animethemeentries":[{"version":1,"episodes":null,"videos":{"nodes":[]}}]}]}]}}`

func withTestThemes(t *testing.T, h http.HandlerFunc) {
	t.Helper()
	srv := httptest.NewServer(h)
	old := animeThemesGQLURL
	animeThemesGQLURL = srv.URL
	dir := t.TempDir()
	oldCfg := os.Getenv("APPDATA")
	os.Setenv("APPDATA", dir) // the disk cache goes to a temp folder
	os.Setenv("XDG_CONFIG_HOME", dir)
	themesCache.mu.Lock()
	themesCache.loaded = true
	themesCache.byID = map[int]*atAnime{}
	themesCache.retryAt = map[int]time.Time{}
	themesCache.failCount = map[int]int{}
	themesCache.pauseTill = time.Time{}
	themesCache.mu.Unlock()
	t.Cleanup(func() {
		srv.Close()
		animeThemesGQLURL = old
		os.Setenv("APPDATA", oldCfg)
	})
}

func TestFetchAnimeThemes(t *testing.T) {
	requests := 0
	withTestThemes(t, func(w http.ResponseWriter, r *http.Request) {
		requests++
		if ua := r.Header.Get("User-Agent"); !strings.HasPrefix(ua, "koushin/") {
			t.Errorf("user agent %q", ua)
		}
		w.Header().Set("Content-Type", "application/json")
		_, _ = w.Write([]byte(bocchiResponse))
	})
	ua := loadConfig().UserAgent
	a, err := getAnimeThemes(context.Background(), 130003, ua)
	if err != nil {
		t.Fatal(err)
	}
	if a.Missing || a.URL != "https://animethemes.moe/anime/bocchi_the_rock" || len(a.Themes) != 2 {
		t.Fatalf("parsed: %+v", a)
	}
	op, ed := a.Themes[0], a.Themes[1]
	if op.Song != "Seishun Complex" || op.Artist != "Kessoku Band" || op.Entries[0].Episodes != "1-7, 9-11" || op.Entries[0].Page != "OP1-NCBD1080" {
		t.Fatalf("op: %+v", op)
	}
	if ed.Slug != "ED1" || !ed.Group || ed.Entries[0].Episodes != "" || ed.Entries[0].Page != "" {
		t.Fatalf("ed: %+v", ed)
	}
	// Cached: no second request.
	if _, err := getAnimeThemes(context.Background(), 130003, ua); err != nil || requests != 1 {
		t.Fatalf("cache: %v, %d requests", err, requests)
	}
	// An ID AnimeThemes doesn't link is "missing", not someone else's themes.
	a, err = getAnimeThemes(context.Background(), 5, ua)
	if err != nil || !a.Missing || len(a.Themes) != 0 {
		t.Fatalf("unlinked: %+v, %v", a, err)
	}
}

func TestFetchAnimeThemesBacksOff(t *testing.T) {
	requests := 0
	withTestThemes(t, func(w http.ResponseWriter, r *http.Request) {
		requests++
		w.Header().Set("Retry-After", "30")
		w.WriteHeader(http.StatusTooManyRequests)
	})
	ua := loadConfig().UserAgent
	if _, err := getAnimeThemes(context.Background(), 1, ua); err == nil {
		t.Fatal("429 must fail")
	}
	// Paused: neither this anime nor another one is requested again.
	_, err1 := getAnimeThemes(context.Background(), 1, ua)
	_, err2 := getAnimeThemes(context.Background(), 2, ua)
	if err1 == nil || err2 == nil || requests != 1 {
		t.Fatalf("not backing off: %d requests", requests)
	}
}
