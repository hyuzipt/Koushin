package wrapped

import (
	"encoding/json"
	"os"
	"path/filepath"
	"testing"
	"time"

	"koushin/internal/stats"
)

func ptrStr(s string) *string { return &s }
func ptrInt(v int) *int       { return &v }

func testInputs(entries []alEntry, acts []alActivity) wrappedInputs {
	loc := time.FixedZone("X", 3600)
	d := wrappedDatesFor(2026)
	return wrappedInputs{Year: 2026, Dates: d, Now: d.Cutoff.at(loc).Add(time.Hour), AniList: &alData{Anime: entries, Activities: acts}}
}

func act(id, media int, status, progress string, at time.Time) alActivity {
	a := alActivity{ID: id, Type: "ANIME_LIST", Status: status, CreatedAt: at.Unix()}
	if progress != "" {
		a.Progress = ptrStr(progress)
	}
	a.Media.ID = media
	return a
}

func TestWrappedEpisodesInYear(t *testing.T) {
	loc := time.FixedZone("X", 3600)
	day := func(m time.Month, d int) time.Time { return time.Date(2026, m, d, 21, 0, 0, 0, loc) }
	media := func(id, eps int) alMedia {
		m := alMedia{ID: id, Episodes: eps, Duration: 24, Format: "TV"}
		m.Title.Romaji = "Show"
		return m
	}
	entries := []alEntry{
		// Started in 2025, carried over: 1-14 logged in 2026 but 1-10 were before.
		{ID: 1, Status: aniStatusCompleted, Progress: 24, StartedAt: alFuzzy{ptrInt(2025), ptrInt(11), ptrInt(1)}, Media: media(1, 24)},
		// Started in 2026; overlapping ranges count once; completion fills the rest.
		{ID: 2, Status: aniStatusCompleted, Progress: 12, StartedAt: alFuzzy{ptrInt(2026), ptrInt(3), ptrInt(1)}, Media: media(2, 12)},
		// Rewatch.
		{ID: 3, Status: aniStatusCompleted, Progress: 12, Repeat: 1, StartedAt: alFuzzy{ptrInt(2024), nil, nil}, Media: media(3, 12)},
		// Planning, never touched: not in the year.
		{ID: 4, Status: aniStatusPlanning, Media: media(4, 12)},
		// Completed after the cutoff (27 Dec 2026 is exclusive): only the in-window part.
		{ID: 5, Status: aniStatusCompleted, Progress: 12, StartedAt: alFuzzy{ptrInt(2026), ptrInt(12), ptrInt(20)}, CompletedAt: alFuzzy{ptrInt(2026), ptrInt(12), ptrInt(28)}, Media: media(5, 12)},
		// Finished in 2025 but added to the list in 2026 (a new account): the
		// logging doesn't count, the rewatch started this year does.
		{ID: 6, Status: aniStatusRepeating, Progress: 3, Repeat: 1, StartedAt: alFuzzy{ptrInt(2025), ptrInt(1), ptrInt(4)}, CompletedAt: alFuzzy{ptrInt(2025), ptrInt(3), ptrInt(1)}, Media: media(6, 12)},
		// Watched in 2025; rewatched in 2026: 12 + 12 + 6 episodes.
		{ID: 8, Status: aniStatusRepeating, Progress: 6, Repeat: 3, StartedAt: alFuzzy{ptrInt(2025), ptrInt(2), nil}, CompletedAt: alFuzzy{ptrInt(2025), ptrInt(4), nil}, Media: media(8, 12)},
		// First watches this year, for the order game.
		{ID: 9, Status: aniStatusCurrent, Progress: 5, Media: media(9, 12)},
		// Start date 8 April on the list, first episode logged in October: the date wins.
		{ID: 10, Status: aniStatusCurrent, Progress: 5, StartedAt: alFuzzy{ptrInt(2026), ptrInt(4), ptrInt(8)}, Media: media(10, 12)},
		// Finished in 2024, logged in 2026, nothing watched since: not in the year.
		{ID: 7, Status: aniStatusCompleted, Progress: 12, CompletedAt: alFuzzy{ptrInt(2024), nil, nil}, Media: media(7, 12)},
	}
	acts := []alActivity{
		act(1, 1, "watched episode", "11 - 14", day(1, 5)),
		act(2, 1, "watched episode", "15", day(1, 6)),
		act(3, 2, "watched episode", "1 - 3", day(3, 1)),
		act(4, 2, "watched episode", "2 - 5", day(3, 2)), // overlaps: +2
		act(5, 2, "completed", "", day(3, 9)),            // 6-12: +7
		act(6, 3, "rewatched episode", "1 - 6", day(6, 1)),
		act(7, 5, "watched episode", "1 - 4", day(12, 21)),
		act(8, 5, "watched episode", "5 - 12", time.Date(2026, 12, 27, 1, 0, 0, 0, loc)), // after cutoff
		act(9, 1, "watched episode", "16", time.Date(2025, 12, 31, 23, 0, 0, 0, loc)),    // last year
		act(10, 6, "watched episode", "1 - 12", day(8, 10)),
		act(11, 6, "completed", "", day(8, 10)),
		act(12, 6, "rewatched episode", "1 - 3", day(12, 1)),
		act(13, 7, "completed", "", day(8, 10)),
		// Show 8: watched in 2025, rewatched three times in 2026, the way
		// Koushin logs it (each rewatch ends with "completed").
		act(14, 8, "rewatched episode", "1 - 10", day(2, 1)),
		act(15, 8, "rewatched episode", "11 - 11", day(2, 2)),
		act(16, 8, "completed", "", day(2, 3)), // +1
		act(17, 8, "rewatched episode", "1 - 11", day(5, 1)),
		act(18, 8, "completed", "", day(5, 2)),
		act(19, 8, "rewatched episode", "1 - 4", day(9, 1)),
		act(20, 8, "rewatched episode", "3 - 6", day(9, 2)), // overlap: +2
		act(21, 9, "watched episode", "1 - 5", day(6, 10)),
		act(22, 10, "watched episode", "1 - 5", day(10, 10)),
	}
	in := testInputs(entries, acts)
	b := &wrappedBuilder{in: in, loc: in.Now.Location(), win: in.Dates.window(2026), doc: &wrappedDoc{Media: map[string]*wMedia{}}, images: map[string]string{}}
	got := map[int]*yearEntry{}
	for _, y := range b.yearEntries(in.AniList.Anime, "a", b.activitiesByMedia()) {
		got[y.e.ID] = y
	}
	want := map[int]int{1: 5, 2: 12, 3: 6, 5: 4, 6: 3, 8: 30}
	for id, eps := range want {
		y := got[id]
		if y == nil {
			t.Fatalf("entry %d missing", id)
		}
		if y.eps != eps {
			t.Errorf("entry %d: %d episodes, want %d", id, y.eps, eps)
		}
	}
	if got[4] != nil {
		t.Error("planning entry counted")
	}
	if got[7] != nil {
		t.Error("show finished in 2024 counted from this year's logging")
	}
	if got[8].completed || !got[8].rewatched {
		t.Errorf("rewatched show: completed %v, rewatched %v", got[8].completed, got[8].rewatched)
	}
	b.watchOrder(b.yearEntries(in.AniList.Anime, "a", b.activitiesByMedia()), b.activitiesByMedia())
	if len(b.doc.Games.WatchOrder) < 3 {
		t.Fatalf("order game: %d shows, want 3 or more", len(b.doc.Games.WatchOrder))
	}
	for _, o := range b.doc.Games.WatchOrder {
		if o.Media == "a10" && o.Date != "2026-04-08" {
			t.Errorf("order game: a10 started %s, want the list's 2026-04-08", o.Date)
		}
		if o.Media == "a8" || o.Media == "a1" || o.Media == "a3" || o.Media == "a6" {
			t.Errorf("order game uses %s, which wasn't first watched this year", o.Media)
		}
	}
	if got[6].completed || !got[6].rewatched {
		t.Errorf("old show: completed %v, rewatched %v", got[6].completed, got[6].rewatched)
	}
	if !got[3].rewatched || got[5].completed || !got[2].completed {
		t.Errorf("flags: rewatch %v, 5 completed %v, 2 completed %v", got[3].rewatched, got[5].completed, got[2].completed)
	}
}

func TestClassifyActivity(t *testing.T) {
	cases := []struct {
		status, progress, kind string
		from, to               int
	}{
		{"watched episode", "3", "progress", 3, 3},
		{"watched episode", "12 - 14", "progress", 12, 14},
		{"rewatched episode", "1 - 2", "rewatch", 1, 2},
		{"read chapter", "40 - 45", "progress", 40, 45},
		{"completed", "", "completed", 0, 0},
		{"dropped", "", "dropped", 0, 0},
		{"plans to watch", "", "other", 0, 0},
		{"watched episode", "", "other", 0, 0},
	}
	for _, c := range cases {
		a := &alActivity{Status: c.status}
		if c.progress != "" {
			a.Progress = ptrStr(c.progress)
		}
		k, f, to := classifyActivity(a)
		if k != c.kind || f != c.from || to != c.to {
			t.Errorf("%q %q = %s %d-%d, want %s %d-%d", c.status, c.progress, k, f, to, c.kind, c.from, c.to)
		}
	}
}

func TestWrappedFuzzyWindow(t *testing.T) {
	in := testInputs(nil, nil)
	b := &wrappedBuilder{in: in, win: in.Dates.window(2026)}
	cases := []struct {
		f    alFuzzy
		want bool
	}{
		{alFuzzy{ptrInt(2026), nil, nil}, true},
		{alFuzzy{ptrInt(2026), ptrInt(12), nil}, true},
		{alFuzzy{ptrInt(2026), ptrInt(12), ptrInt(26)}, true},
		{alFuzzy{ptrInt(2026), ptrInt(12), ptrInt(27)}, false},
		{alFuzzy{ptrInt(2025), ptrInt(12), ptrInt(31)}, false},
		{alFuzzy{nil, nil, nil}, false},
	}
	for _, c := range cases {
		if got := b.inWindowFuzzy(c.f); got != c.want {
			t.Errorf("%v: %v, want %v", c.f, got, c.want)
		}
	}
}

func TestWrappedFixtures(t *testing.T) {
	for _, name := range []string{"anilist-2026", "no-anilist-2026", "almost-empty-2026", "rich-2027"} {
		in, ok := wrappedFixture(name)
		if !ok {
			t.Fatal(name)
		}
		doc, imgs := buildWrapped(in)
		for _, r := range imgs { // only stand-ins for people, no covers
			if r.Key[0] != 'c' && r.Key[0] != 'p' {
				t.Errorf("%s: unexpected image %s", name, r.Key)
			}
		}
		for key, m := range doc.Media {
			if m.Title == "" {
				t.Errorf("%s: media %s has no title", name, key)
			}
		}
		check := func(cond bool, what string) {
			t.Helper()
			if !cond {
				t.Errorf("%s: %s", name, what)
			}
		}
		switch name {
		case "anilist-2026", "rich-2027":
			check(doc.Sources.AniList.SignedIn, "signed in")
			check(doc.Numbers != nil && doc.Numbers.Episodes.Value > 50, "numbers")
			check(doc.Top != nil && len(doc.Top.Items) == 5, "top 5")
			check(doc.Months != nil, "months")
			check(doc.Genres != nil, "genres")
			check(doc.People != nil && doc.People.VoiceActor != nil && doc.People.VoiceActor.Name == "Aoi Sakuraba", "voice actor")
			check(doc.Seasons != nil, "seasons")
			check(doc.Taste != nil, "taste")
			check(doc.Finished != nil, "finished")
			check(doc.Manga != nil && doc.Manga.Rated != nil && doc.Manga.Genre != "" && len(doc.Manga.Months) == 12, "manga")
			check(doc.Rated != nil && len(doc.Rated.Items) == 5 && doc.Rated.Items[0].Score >= doc.Rated.Items[4].Score, "rated top 5")
			check(doc.FavGenre != nil, "favourite genre")
			check(doc.Games.GuessRated != nil && len(doc.Games.GuessRated.Options) == 3, "guess rated")
			check(doc.Games.GuessChapters != nil, "guess chapters")
			check(len(doc.Games.WatchOrder) >= 3, "watch order")
			check(doc.Personality != nil, "personality")
			check(doc.Games.GuessHours != nil && doc.Games.GuessHours.Source == srcAniList, "guess hours")
			check(doc.Koushin != nil, "koushin")
			check((doc.Rank != nil) == (name == "anilist-2026"), "rank only for years with a table")
		case "no-anilist-2026":
			check(!doc.Sources.AniList.SignedIn && doc.User == nil, "signed out")
			check(doc.Numbers == nil && doc.Top == nil && doc.Taste == nil && doc.Rated == nil && doc.Manga == nil && doc.FavGenre == nil, "no AniList sections")
			check(doc.Koushin != nil && len(doc.Koushin.Top) > 0, "koushin top")
			check(doc.Koushin != nil && doc.Koushin.Theme != nil, "theme")
		case "almost-empty-2026":
			check(doc.Top == nil && doc.Games.GuessHours == nil && doc.Games.GuessTop == nil, "nothing big")
		}
		if dir := os.Getenv("KOUSHIN_WRITE_FIXTURES"); dir != "" {
			data, _ := json.MarshalIndent(doc, "", " ")
			if err := os.WriteFile(filepath.Join(dir, name+".json"), data, 0o644); err != nil {
				t.Fatal(err)
			}
		}
	}
}

func TestWrappedArtistImage(t *testing.T) {
	cr := &alCredits{ID: 1}
	add := func(id int, role, name, img string) {
		cr.Staff.Edges = append(cr.Staff.Edges, struct {
			Role string   `json:"role"`
			Node alPerson `json:"node"`
		}{role, alPerson{ID: id, Name: alName{name}, Image: alImage{img}}})
	}
	add(1, "Director", "Saya Minase", "https://s4.anilist.co/file/a.png")
	add(2, "Theme Song Performance (ED1)", "Other Band", "https://s4.anilist.co/file/b.png")
	add(3, "Theme Song Performance (OP1)", "Somebody", "https://s4.anilist.co/file/c.png")
	in := testInputs(nil, nil)
	in.AniList.Credits = map[int]*alCredits{1: cr}
	b := &wrappedBuilder{in: in, images: map[string]string{}}
	if got := b.artistImage(1, stats.ThemeRef{Slug: "OP1", Artist: "Saya Minase"}); got != "p3" {
		t.Errorf("by slug: %q", got)
	}
	if got := b.artistImage(1, stats.ThemeRef{Slug: "OP2", Artist: "Other Band"}); got != "p2" {
		t.Errorf("by name: %q", got)
	}
	if got := b.artistImage(1, stats.ThemeRef{Slug: "OP3", Artist: "Nobody"}); got != "" {
		t.Errorf("no match: %q", got)
	}
	if allowedImageHost("https://x.r2.dev/a.png") || !allowedImageHost("https://s4.anilist.co/a.png") || allowedImageHost("http://s4.anilist.co/a.png") {
		t.Error("image hosts")
	}
}

func TestWrappedRatedTies(t *testing.T) {
	mk := func(id int, score float64, eps int, completed bool) *yearEntry {
		y := &yearEntry{e: &alEntry{ID: id, Score: score}, eps: eps, completed: completed, minutes: float64(eps * 24)}
		y.e.Media.ID = id
		y.e.Media.Title.Romaji = "Show"
		return y
	}
	list := []*yearEntry{
		mk(1, 90, 12, false), mk(2, 90, 3, true), mk(3, 90, 24, true), mk(4, 80, 12, true),
		mk(5, 70, 12, true), mk(6, 70, 2, true), mk(7, 70, 1, true), mk(8, 0, 30, true),
	}
	b := &wrappedBuilder{doc: &wrappedDoc{Media: map[string]*wMedia{}}, images: map[string]string{}}
	r := b.ratedList(list, "a", 3)
	got := []string{}
	for _, it := range r.Items {
		got = append(got, it.Media)
	}
	// 90s: finished first (3 has more time than 2), then 1; then 80; then the 70s by time.
	want := []string{"a3", "a2", "a1", "a4", "a5"}
	for i := range want {
		if got[i] != want[i] {
			t.Fatalf("order %v, want %v", got, want)
		}
	}
	if r.Scored != 7 || r.MoreAtLast != 2 || !r.Items[1].Tied || r.Items[3].Tied {
		t.Errorf("scored %d, more %d, tied %v %v", r.Scored, r.MoreAtLast, r.Items[1].Tied, r.Items[3].Tied)
	}
}

func TestWrappedShownScore(t *testing.T) {
	cases := []struct {
		format string
		e      alEntry
		want   string
	}{
		{"POINT_100", alEntry{Score: 87}, "87"},
		{"POINT_10_DECIMAL", alEntry{Score: 85, Score10D: 8.5}, "8.5"},
		{"POINT_10_DECIMAL", alEntry{Score: 100, Score10D: 10}, "10"},
		{"POINT_10", alEntry{Score: 90, Score10: 9}, "9"},
		{"POINT_5", alEntry{Score: 90, Score5: 5}, "5★"},
		{"POINT_5", alEntry{Score: 70, Score5: 4}, "4★"},
		{"POINT_5", alEntry{Score: 90}, "5★"},             // no converted score: worked out
		{"POINT_5", alEntry{Score: 90, Score5: 90}, "5★"}, // out of range: never "90★"
		{"POINT_3", alEntry{Score: 85, Score3: 3}, "🙂"},
		{"", alEntry{Score: 72}, "72"},
	}
	for _, c := range cases {
		b := &wrappedBuilder{doc: &wrappedDoc{ScoreFormat: c.format}}
		if got := b.shownScore(&c.e); got != c.want {
			t.Errorf("%s %+v: %q, want %q", c.format, c.e, got, c.want)
		}
	}
}

func TestWrappedFavGenreBalanced(t *testing.T) {
	var list []*yearEntry
	add := func(id int, genre string, score float64) {
		y := &yearEntry{e: &alEntry{ID: id, Score: score}, eps: 12}
		y.e.Media.ID = id
		y.e.Media.Genres = []string{genre}
		list = append(list, y)
	}
	for i := 0; i < 60; i++ {
		add(i+1, "Drama", 80)
	}
	for i := 0; i < 3; i++ {
		add(100+i, "Mecha", 100) // a few perfect scores: too few to win
	}
	for i := 0; i < 20; i++ {
		add(200+i, "Comedy", 60)
	}
	b := &wrappedBuilder{doc: &wrappedDoc{Media: map[string]*wMedia{}}, images: map[string]string{}}
	b.favGenre(list)
	if b.doc.FavGenre == nil || b.doc.FavGenre.Name != "Drama" {
		t.Fatalf("favourite genre %+v, want Drama", b.doc.FavGenre)
	}
}
