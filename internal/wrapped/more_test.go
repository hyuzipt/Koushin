package wrapped

import (
	"context"
	"errors"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"slices"
	"strconv"
	"strings"
	"testing"
	"time"

	"koushin/internal/stats"
)

func moreEntry(id, eps int, status string, start, done alFuzzy) alEntry {
	e := alEntry{ID: id, Status: status, Progress: eps, StartedAt: start, CompletedAt: done}
	e.Media = alMedia{ID: id, Format: "TV", Episodes: eps, Duration: 24}
	e.Media.Title.Romaji = strings.Repeat("Q", id) + " show"
	return e
}

func fz(y, m, d int) alFuzzy { return alFuzzy{&y, &m, &d} }

func TestWrappedFastestFinish(t *testing.T) {
	at := func(m, d, h int) time.Time { return time.Date(2026, time.Month(m), d, h, 0, 0, 0, time.UTC) }
	entries := []alEntry{
		moreEntry(1, 12, aniStatusCompleted, fz(2026, 3, 1), fz(2026, 3, 4)),   // 3 a day
		moreEntry(2, 24, aniStatusCompleted, fz(2026, 4, 1), fz(2026, 4, 1)),   // a day, logged once: added afterwards
		moreEntry(3, 100, aniStatusCompleted, fz(2026, 5, 1), fz(2026, 5, 2)),  // impossible in two days
		moreEntry(4, 12, aniStatusCompleted, fz(2026, 6, 1), fz(2026, 6, 30)),  // slow
		moreEntry(5, 3, aniStatusCompleted, fz(2026, 7, 1), fz(2026, 7, 1)),    // too short to count
		moreEntry(6, 12, aniStatusCompleted, fz(2025, 12, 1), fz(2026, 1, 20)), // started last year
	}
	acts := []alActivity{act(1, 1, "watched episode", "1 - 6", at(3, 1, 20)), act(2, 1, "completed", "", at(3, 4, 20)), act(3, 2, "completed", "", at(4, 1, 20))}
	doc, _ := buildWrapped(testInputs(entries, acts))
	f := doc.Fast
	if f == nil || len(f.Items) != 2 || f.Items[0].Media != "a1" || f.Items[0].Days != 4 || f.Items[1].Media != "a4" {
		t.Fatalf("fast: %+v", f)
	}
}

func TestWrappedBacklogAndCalendar(t *testing.T) {
	at := func(m, d int) time.Time { return time.Date(2026, time.Month(m), d, 12, 0, 0, 0, time.UTC) }
	waited := moreEntry(1, 12, aniStatusCurrent, fz(2026, 3, 1), alFuzzy{})
	waited.CreatedAt = time.Date(2024, 3, 1, 12, 0, 0, 0, time.UTC).Unix()
	direct := moreEntry(2, 12, aniStatusCurrent, fz(2026, 3, 1), alFuzzy{})
	direct.CreatedAt = at(3, 1).Unix()
	plan := moreEntry(3, 12, aniStatusPlanning, alFuzzy{}, alFuzzy{})
	plan.CreatedAt = at(4, 1).Unix()
	old := moreEntry(4, 12, aniStatusPlanning, alFuzzy{}, alFuzzy{})
	old.CreatedAt = time.Date(2020, 3, 1, 12, 0, 0, 0, time.UTC).Unix()
	acts := []alActivity{act(1, 5, "plans to watch", "", at(5, 5)), act(2, 3, "plans to watch", "", at(4, 1))}
	for i, d := range []int{1, 2, 3, 7, 8} {
		acts = append(acts, act(10+i, 1, "watched episode", []string{"1", "2", "3 - 5", "6", "7"}[i], at(3, d)))
	}
	doc, _ := buildWrapped(testInputs([]alEntry{waited, direct, plan, old}, acts))
	b := doc.Backlog
	if b == nil || b.Added != 2 || b.Started != 1 || b.Waiting != 2 || b.Longest != "a1" || b.Days != 730 {
		t.Errorf("backlog: %+v", b)
	}
	c := doc.Calendar
	if c == nil || c.Active != 5 || c.Days[59] != 1 || c.Best != 61 || c.Days[61] != 3 || c.Streak != 3 || c.StreakFrom != 59 {
		t.Errorf("calendar: %+v", c)
	}
}

func TestWrappedNothingToShow(t *testing.T) {
	// One show and a few minutes of Koushin: none of the extra pages.
	in := testInputs([]alEntry{moreEntry(1, 12, aniStatusCurrent, fz(2026, 3, 1), alFuzzy{})}, nil)
	in.Koushin = &stats.KoushinYear{Days: map[string]float64{}, PlaySec: 600, Sessions: 1}
	doc, _ := buildWrapped(in)
	if doc.Calendar != nil || doc.Fast != nil || doc.Gems != nil || doc.Stayed != nil || doc.Decades != nil || doc.Crew != nil || doc.Tags != nil ||
		doc.Backlog != nil || doc.Simulcast != nil || doc.Movies != nil || doc.Covers != nil || doc.Games.SameVoice != nil || doc.Games.GuessOpening != nil {
		t.Errorf("extra AniList pages for an almost empty year: %+v", doc)
	}
	k := doc.Koushin
	if k == nil {
		t.Fatal("no Koushin numbers")
	}
	if k.When != nil || k.Binges != nil || k.Speed != nil || k.Skips != nil || k.Rewound != nil || k.Openings != nil || k.Party != nil ||
		k.Setup != nil || k.Rewatched != nil || k.Filler != nil || k.App != nil {
		t.Errorf("extra Koushin pages for an almost empty year: %+v", k)
	}
}

func TestWrappedMorePagesInFixtures(t *testing.T) {
	in, _ := wrappedFixture("rich-2027")
	doc, _ := buildWrapped(in)
	k := doc.Koushin
	for name, ok := range map[string]bool{
		"calendar": doc.Calendar != nil, "fast": doc.Fast != nil, "gems": doc.Gems != nil, "stayed": doc.Stayed != nil, "decades": doc.Decades != nil,
		"crew": doc.Crew != nil && doc.Crew.Director != nil && doc.Crew.Composer != nil, "tags": doc.Tags != nil, "backlog": doc.Backlog != nil,
		"simulcast": doc.Simulcast != nil, "movies": doc.Movies != nil, "covers": len(doc.Covers) > 10, "voice": doc.Games.SameVoice != nil,
		"opening game": doc.Games.GuessOpening != nil, "when": k.When != nil, "binges": k.Binges != nil, "speed": k.Speed != nil, "skips": k.Skips != nil,
		"rewound": k.Rewound != nil, "openings": k.Openings != nil, "party": k.Party != nil, "setup": k.Setup != nil, "rewatched": k.Rewatched != nil,
		"filler": k.Filler != nil, "app": k.App != nil, "theme": k.Theme != nil,
	} {
		if !ok {
			t.Errorf("no %s", name)
		}
	}
	if doc.Crew.Director.Name == "Not The Director" {
		t.Error("an episode director counted as the director")
	}
	for _, g := range doc.Tags.Items {
		if g.Name == "The Ending Twist" || g.Name == "Male Protagonist" {
			t.Errorf("tag %q shown", g.Name)
		}
	}
	v := doc.Games.SameVoice
	voices := map[string]int{}
	for _, c := range in.AniList.Credits {
		for _, e := range c.Characters.Edges {
			voices[e.Node.Name.Full+" a"+strconv.Itoa(c.ID)] = e.VoiceActors[0].ID
		}
	}
	id := func(c wCharacter) int { return voices[c.Name+" "+c.Media] }
	for i, o := range v.Options {
		if (id(o) == id(v.Clue)) != (i == v.Answer) {
			t.Errorf("option %d: voice %d, clue %d, answer %d", i, id(o), id(v.Clue), v.Answer)
		}
	}
	g := doc.Games.GuessOpening
	seen := map[string]bool{}
	for _, o := range g.Options {
		if doc.Media[o] == nil || seen[o] {
			t.Errorf("bad option %q", o)
		}
		seen[o] = true
	}
	if len(g.Options) != 4 || !seen[g.Answer] {
		t.Errorf("opening game: %+v", g)
	}
}

func TestGivesAway(t *testing.T) {
	for _, c := range []struct {
		title, song, artist string
		want                bool
	}{
		{"Sword Art Online", "crossing field", "LiSA", false},
		{"Naruto", "Naruto Main Theme", "", true},
		{"K-ON!", "Cagayake! GIRLS", "Ho-kago Tea Time", false},
		{"Bocchi the Rock!", "Seishun Complex", "Kessoku Band", false},
		{"Dan Da Dan", "Otonoke", "Creepy Nuts", false},
		{"Air", "Fresh Air", "", false}, // too short to tell
		{"進撃の巨人", "進撃の巨人", "", true},
	} {
		if got := givesAway([]string{c.title}, c.song, c.artist); got != c.want {
			t.Errorf("%s / %s: %v", c.title, c.song, got)
		}
	}
}

func TestSameFranchise(t *testing.T) {
	m := func(s string) *alMedia { var x alMedia; x.Title.Romaji = s; return &x }
	for _, c := range []struct {
		a, b string
		want bool
	}{
		{"Kaguya-sama wa Kokurasetai", "Kaguya-sama wa Kokurasetai?: Tensai-tachi", true},
		{"Haikyuu!!", "Haikyuu!! Second Season", true},
		{"The Eminence in Shadow", "The Promised Neverland", false},
		{"One Piece", "One Punch Man", false},
	} {
		if got := sameFranchise(m(c.a), m(c.b)); got != c.want {
			t.Errorf("%s / %s: %v", c.a, c.b, got)
		}
	}
}

// The audio is fetched once, retried for a day, then given up.
func TestPrepareWrappedOpening(t *testing.T) {
	in, _ := wrappedFixture("rich-2027")
	dir := t.TempDir()
	mode, hits := "down", 0
	srv := httptest.NewTLSServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		hits++
		switch mode {
		case "down":
			w.WriteHeader(http.StatusBadGateway)
		case "gone":
			w.WriteHeader(http.StatusNotFound)
		default:
			_, _ = w.Write([]byte("OggS and the song"))
		}
	}))
	defer srv.Close()
	oldClient := openingClient
	openingClient = &http.Client{Transport: rewriteHost{srv.Client().Transport, strings.TrimPrefix(srv.URL, "https://")}}
	defer func() { openingClient = oldClient }()

	// Every show has an opening.
	for _, s := range openingShows(&in) {
		id := 1
		if s.theme != nil {
			id = s.theme.Theme.ID
		}
		testThemes[s.aniID] = []Theme{{ID: id, Type: "OP", Slug: "OP1", Song: "A Song", Audio: "https://a.animethemes.moe/X-OP1.ogg"}}
	}
	defer func() { testThemes = map[int][]Theme{} }()

	ctx := context.Background()
	var wait errOpeningWait
	if err := prepareWrappedOpening(ctx, dir, &in, "t"); !errors.As(err, &wait) || !wait.audio {
		t.Fatalf("while the audio can't be fetched: %v", err)
	}
	if st := loadOpeningState(dir, in.Year); st.Want == "" {
		t.Fatal("doesn't remember which audio to ask for")
	}
	in.Now = in.Now.Add(23 * time.Hour)
	if err := prepareWrappedOpening(ctx, dir, &in, "t"); err == nil {
		t.Fatal("gave up before a day")
	}
	in.Now = in.Now.Add(2 * time.Hour)
	if err := prepareWrappedOpening(ctx, dir, &in, "t"); err != nil || in.Opening == nil {
		t.Fatalf("after a day: %v, opening %+v", err, in.Opening)
	}
	if loadOpeningAudio(dir, in.Year) != nil {
		t.Fatal("audio out of nowhere")
	}
	mode = "gone"
	if err := prepareWrappedOpening(ctx, t.TempDir(), &in, "t"); err != nil {
		t.Fatalf("a missing file should not be retried: %v", err)
	}
	mode = "ok"
	if err := prepareWrappedOpening(ctx, dir, &in, "t"); err != nil {
		t.Fatal(err)
	}
	if a := loadOpeningAudio(dir, in.Year); a == nil || a.Type != "audio/ogg" {
		t.Fatal("audio not saved")
	}
	n := hits
	if err := prepareWrappedOpening(ctx, dir, &in, "t"); err != nil || hits != n {
		t.Fatalf("downloaded again (%d): %v", hits-n, err)
	}
	removeOldWrapped(dir, in.Year)
	if loadOpeningAudio(dir, in.Year) == nil {
		t.Fatal("removed during the period")
	}
	removeOldWrapped(dir, 0)
	if files, _ := os.ReadDir(dir); len(files) != 0 {
		t.Fatalf("left behind: %v", files)
	}
	if _, err := downloadOpening(ctx, "https://example.com/x.ogg", ""); !errors.Is(err, errAudioMissing) {
		t.Errorf("another host was asked: %v", err)
	}
}

// While only the audio is missing, just the audio is asked for again, soon,
// and AniList isn't.
func TestOpeningAudioRetry(t *testing.T) {
	down, hits := true, 0
	srv := httptest.NewTLSServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		hits++
		if down {
			w.WriteHeader(http.StatusBadGateway)
			return
		}
		_, _ = w.Write([]byte("OggS and the song"))
	}))
	defer srv.Close()
	oldClient, oldApp := openingClient, app
	openingClient = &http.Client{Transport: rewriteHost{srv.Client().Transport, strings.TrimPrefix(srv.URL, "https://")}}
	dir := t.TempDir()
	app.StatsDir = func() string { return dir }
	app.StatsDB = func() *stats.Store { return nil }
	app.Account = func() (string, int) { return "", 0 }
	app.UserAgent = func() string { return "t" }
	defer func() {
		openingClient, app = oldClient, oldApp
		wrapped.failures, wrapped.retryAt, wrapped.nothing = 0, time.Time{}, nil
	}()

	const year, url = 2026, "https://a.animethemes.moe/X-OP1.ogg"
	ctx, dates := context.Background(), wrappedDatesFor(2026)
	state := func(since time.Duration) {
		if err := saveOpeningState(dir, year, openingState{Since: time.Now().Add(-since), Want: url}); err != nil {
			t.Fatal(err)
		}
	}

	// Still down: again in 10 minutes, however often anything failed before.
	state(time.Hour)
	wrapped.failures = 3
	for range 2 {
		wrappedGenerateAndFreeze(ctx, year, dates, nil)
		if wait := time.Until(wrapped.retryAt); wait < 9*time.Minute || wait > openingAudioRetry {
			t.Fatalf("next try in %s", wait)
		}
	}
	if hits != 2 || wrapped.failures != 0 || wrapped.nothing[year] {
		t.Fatalf("hits %d, failures %d, went on %v", hits, wrapped.failures, wrapped.nothing[year])
	}

	// After a day it goes on without asking here.
	state(25 * time.Hour)
	if err := retryOpeningAudio(ctx, dir, year, time.Now(), "t"); err != nil || hits != 2 {
		t.Fatalf("after a day: %v, hits %d", err, hits)
	}

	// It's back: saved, remembered, and the rest goes on.
	down = false
	state(time.Hour)
	wrappedGenerateAndFreeze(ctx, year, dates, nil)
	if st := loadOpeningState(dir, year); st.URL != url || st.Want != "" || loadOpeningAudio(dir, year) == nil {
		t.Fatalf("not saved: %+v", st)
	}
	if !wrapped.nothing[year] {
		t.Fatal("the rest didn't go on")
	}
}

// After the period everything made for Wrapped is gone, and nothing else.
func TestRemoveOldWrapped(t *testing.T) {
	dir := t.TempDir()
	other := []string{"2026-12.dat", "index.dat", "session.dat", "wrapped-notes.txt"}
	old := []string{"wrapped-2026.dat", "wrapped-2026.dat.tmp", "wrapped-2026-opening.ogg", "wrapped-2026-opening.json"}
	current := []string{"wrapped-2027.dat", "wrapped-2027-opening.ogg", "wrapped-2027-opening.json"}
	for _, name := range slices.Concat(other, old, current) {
		if err := os.WriteFile(filepath.Join(dir, name), []byte("x"), 0o600); err != nil {
			t.Fatal(err)
		}
	}
	if err := os.Mkdir(filepath.Join(dir, "wrapped-test"), 0o700); err != nil {
		t.Fatal(err)
	}
	check := func(want ...[]string) {
		t.Helper()
		var got []string
		files, _ := os.ReadDir(dir)
		for _, f := range files {
			if !f.IsDir() {
				got = append(got, f.Name())
			}
		}
		all := slices.Concat(want...)
		slices.Sort(all)
		slices.Sort(got)
		if !slices.Equal(got, all) {
			t.Fatalf("left %v, want %v", got, all)
		}
	}
	removeOldWrapped(dir, 2027)
	check(other, current)
	removeOldWrapped(dir, 0)
	check(other)
	if _, err := os.Stat(filepath.Join(dir, "wrapped-test")); err != nil {
		t.Fatal("removed the test folder")
	}
}

type rewriteHost struct {
	rt   http.RoundTripper
	host string
}

func (r rewriteHost) RoundTrip(q *http.Request) (*http.Response, error) {
	q = q.Clone(q.Context())
	q.URL.Host = r.host
	return r.rt.RoundTrip(q)
}

// The voice game asks about main characters only, with the voice heard in the
// most shows that has two of them.
func TestSameVoiceMainCharacters(t *testing.T) {
	build := func(change func(show int, role *string, va *int)) *wSameVoice {
		in, _ := wrappedFixture("rich-2027")
		for id, c := range in.AniList.Credits {
			for i := range c.Characters.Edges {
				e := &c.Characters.Edges[i]
				va := e.VoiceActors[0]
				change(id, &e.Role, &va.ID)
				e.VoiceActors = []alPerson{va}
			}
		}
		doc, _ := buildWrapped(in)
		return doc.Games.SameVoice
	}
	if v := build(func(int, *string, *int) {}); v == nil || v.Actor != "Aoi Sakuraba" || !v.Most {
		t.Errorf("not the voice heard most: %+v", v)
	}
	// The voice heard most only has supporting characters: the next one.
	if v := build(func(_ int, role *string, va *int) {
		if *va == 7777 {
			*role = "SUPPORTING"
		}
	}); v == nil || v.Actor == "Aoi Sakuraba" || v.Most {
		t.Errorf("supporting characters used: %+v", v)
	}
	if v := build(func(_ int, role *string, _ *int) { *role = "SUPPORTING" }); v != nil {
		t.Errorf("a game without main characters: %+v", v)
	}
}
