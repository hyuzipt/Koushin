package stats

import (
	"testing"
	"time"
)

var (
	testOP  = ThemeRef{ID: 101, Type: "OP", Slug: "OP1", Song: "Song A", Artist: "Band", Exact: true}
	testED  = ThemeRef{ID: 102, Type: "ED", Slug: "ED1", Song: "Song B", Artist: "Singer", Exact: true}
	bothOE  = []ThemeRef{testOP, testED}
	epStart = time.Date(2027, 4, 1, 21, 0, 0, 0, time.UTC)
)

// watchEp simulates watching one episode in mpv (polled every 250 ms) and
// returns the recorded session. script drives playback.
func watchEp(t *testing.T, n int, ep string, dur float64, themes []ThemeRef, chapters []Chapter, script func(p *player)) *WatchSession {
	t.Helper()
	p := newPlayer("show-"+ep+".mkv", dur)
	p.now = epStart.Add(time.Duration(n) * 24 * time.Hour)
	p.t.SetMeta(p.key, Meta{AniID: 7, Title: "Show", Episode: ep})
	p.t.SetFileInfo(p.key, FileInfo{Chapters: chapters})
	p.t.SetThemes(p.key, themes)
	p.obs()
	script(p)
	w := p.end("file-change")
	if w == nil {
		t.Fatalf("episode %s: no session", ep)
	}
	return w
}

// playTo plays until the position reaches pos.
func playTo(p *player, pos float64) {
	if pos > p.pos {
		p.play(pos - p.pos)
	}
}

// arrows presses the right arrow key n times (5 s each), a poll apart.
func arrows(p *player, n int) {
	for i := 0; i < n; i++ {
		p.pos += 5
		p.play(0.25)
	}
}

func find(t *testing.T, rs []ThemeResult, ep, typ string) ThemeResult {
	t.Helper()
	for _, r := range rs {
		if r.Episode == ep && r.Theme.Type == typ {
			return r
		}
	}
	t.Fatalf("no %s result for episode %s in %+v", typ, ep, rs)
	return ThemeResult{}
}

func noResult(t *testing.T, rs []ThemeResult, ep, typ string) {
	t.Helper()
	for _, r := range rs {
		if r.Episode == ep && r.Theme.Type == typ {
			t.Fatalf("episode %s should have no %s result: %+v", ep, typ, r)
		}
	}
}

func want(t *testing.T, r ThemeResult, status, method, conf string) {
	t.Helper()
	if r.Status != status || r.Method != method || r.Confidence != conf {
		t.Fatalf("ep %s %s = %s/%s/%s, want %s/%s/%s", r.Episode, r.Theme.Type, r.Status, r.Method, r.Confidence, status, method, conf)
	}
}

func TestThemesWatchedStraightThrough(t *testing.T) {
	w := watchEp(t, 0, "2", 1440, bothOE, nil, func(p *player) { playTo(p, 1440) })
	rs := ClassifyThemes([]*WatchSession{w})
	want(t, find(t, rs, "2", "OP"), ThemeWatched, MethodPlayed, ConfHigh)
	want(t, find(t, rs, "2", "ED"), ThemeWatched, MethodPlayed, ConfHigh)
}

func TestThemesOPAtStartSkippedOnceIsUnknown(t *testing.T) {
	// OP at 0:00, skipped with one 90 s jump in a single episode: one seek
	// alone is never classified as a skip.
	w := watchEp(t, 0, "2", 1440, bothOE, nil, func(p *player) {
		p.play(2)
		p.pos += 90
		playTo(p, 1440)
	})
	rs := ClassifyThemes([]*WatchSession{w})
	want(t, find(t, rs, "2", "OP"), ThemeUnknown, "", "")
	want(t, find(t, rs, "2", "ED"), ThemeWatched, MethodPlayed, ConfHigh)
}

func TestThemesColdOpenPatternAcrossEpisodes(t *testing.T) {
	// The OP comes after a cold open of 2:40-3:30; the user jumps over it in
	// every episode. Ep 6 they watch it.
	var ws []*WatchSession
	starts := map[string]float64{"2": 160, "3": 195, "4": 210, "5": 175}
	for i, ep := range []string{"2", "3", "4", "5"} {
		at := starts[ep]
		ws = append(ws, watchEp(t, i, ep, 1440, bothOE, nil, func(p *player) {
			playTo(p, at)
			p.pos += 88 + float64(i) // lands a little differently each time
			playTo(p, 1440)
		}))
	}
	ws = append(ws, watchEp(t, 5, "6", 1440, bothOE, nil, func(p *player) { playTo(p, 1440) }))
	rs := ClassifyThemes(ws)
	for _, ep := range []string{"2", "3", "4", "5"} {
		want(t, find(t, rs, ep, "OP"), ThemeSkipped, MethodPattern, ConfMedium)
		want(t, find(t, rs, ep, "ED"), ThemeWatched, MethodPlayed, ConfHigh)
	}
	want(t, find(t, rs, "6", "OP"), ThemeWatched, MethodPlayed, ConfHigh)

	// Only two episodes: a low-confidence estimate, not used for statistics.
	rs = ClassifyThemes(ws[:2])
	r := find(t, rs, "2", "OP")
	want(t, r, ThemeSkipped, MethodPattern, ConfLow)
	if r.Reliable() {
		t.Fatal("low confidence must not be reliable")
	}
}

func TestThemesSeveralSmallSeeksAreOneJump(t *testing.T) {
	// 18 presses of the right arrow (5 s each) right after the start.
	var ws []*WatchSession
	for i, ep := range []string{"3", "4", "5"} {
		ws = append(ws, watchEp(t, i, ep, 1420, bothOE, nil, func(p *player) {
			p.play(3)
			arrows(p, 17+i)
			playTo(p, 1420)
		}))
	}
	if ws[0].SeeksFwd < 17 || len(ws[0].Seeks) < 17 {
		t.Fatalf("seeks not recorded: %d / %d", ws[0].SeeksFwd, len(ws[0].Seeks))
	}
	rs := ClassifyThemes(ws)
	for _, ep := range []string{"3", "4", "5"} {
		want(t, find(t, rs, ep, "OP"), ThemeSkipped, MethodPattern, ConfMedium)
	}
	// The same presses in one episode alone stay unknown.
	rs = ClassifyThemes(ws[:1])
	want(t, find(t, rs, "3", "OP"), ThemeUnknown, "", "")
}

func TestThemesOneOffSeekIsNotTheOP(t *testing.T) {
	// The user watches the OP everywhere; once they skip 90 s at 4:00.
	var ws []*WatchSession
	for i, ep := range []string{"2", "3", "4"} {
		ws = append(ws, watchEp(t, i, ep, 1440, bothOE, nil, func(p *player) {
			if ep == "3" {
				playTo(p, 240)
				p.pos += 90
			}
			playTo(p, 1440)
		}))
	}
	// A big jump through the middle of an episode isn't an OP candidate.
	ws = append(ws, watchEp(t, 3, "5", 1440, bothOE, nil, func(p *player) {
		playTo(p, 800)
		p.pos += 90
		playTo(p, 1440)
	}))
	rs := ClassifyThemes(ws)
	want(t, find(t, rs, "2", "OP"), ThemeWatched, MethodPlayed, ConfHigh)
	want(t, find(t, rs, "3", "OP"), ThemeUnknown, "", "")
	want(t, find(t, rs, "5", "OP"), ThemeWatched, MethodPlayed, ConfHigh)
}

func TestThemesEpisodeOneWithoutOP(t *testing.T) {
	// AnimeThemes says OP1 is "2-12": episode 1 only has the ED.
	w := watchEp(t, 0, "1", 1440, []ThemeRef{testED}, nil, func(p *player) {
		playTo(p, 30)
		p.pos += 90
		playTo(p, 1440)
	})
	rs := ClassifyThemes([]*WatchSession{w})
	noResult(t, rs, "1", "OP")
	want(t, find(t, rs, "1", "ED"), ThemeWatched, MethodPlayed, ConfHigh)

	// Themes AnimeThemes couldn't place (no episode ranges) aren't classified.
	maybe := testOP
	maybe.Exact = false
	w = watchEp(t, 1, "2", 1440, []ThemeRef{maybe}, nil, func(p *player) { playTo(p, 1440) })
	if rs := ClassifyThemes([]*WatchSession{w}); len(rs) != 0 {
		t.Fatalf("inexact themes classified: %+v", rs)
	}
}

func TestThemesPostCreditsScene(t *testing.T) {
	// ED at 21:30-23:00, then a post-credits scene to 24:00.
	full := watchEp(t, 0, "2", 1440, bothOE, nil, func(p *player) { playTo(p, 1440) })
	rs := ClassifyThemes([]*WatchSession{full})
	want(t, find(t, rs, "2", "ED"), ThemeWatched, MethodPlayed, ConfHigh)

	// The user jumps from the ED to the post-credits scene in 3 episodes.
	var ws []*WatchSession
	for i, ep := range []string{"3", "4", "5"} {
		ws = append(ws, watchEp(t, i, ep, 1440, bothOE, nil, func(p *player) {
			playTo(p, 1290+float64(i)*4)
			p.pos += 88
			playTo(p, 1440)
		}))
	}
	rs = ClassifyThemes(ws)
	for _, ep := range []string{"3", "4", "5"} {
		want(t, find(t, rs, ep, "ED"), ThemeSkipped, MethodPattern, ConfMedium)
		want(t, find(t, rs, ep, "OP"), ThemeWatched, MethodPlayed, ConfHigh)
	}
}

func TestThemesConsistentEDStopAndPreview(t *testing.T) {
	// Closing the episode when the ED starts (~1:40 before the end) every time.
	var ws []*WatchSession
	for i, ep := range []string{"2", "3", "4"} {
		ws = append(ws, watchEp(t, i, ep, 1440, bothOE, nil, func(p *player) { playTo(p, 1340-float64(i)*5) }))
	}
	rs := ClassifyThemes(ws)
	for _, ep := range []string{"2", "3", "4"} {
		want(t, find(t, rs, ep, "ED"), ThemeSkipped, MethodPattern, ConfMedium)
	}

	// Stopping at the next-episode preview (30 s left) after the ED isn't a skip.
	ws = ws[:0]
	for i, ep := range []string{"2", "3", "4"} {
		ws = append(ws, watchEp(t, i, ep, 1440, bothOE, nil, func(p *player) { playTo(p, 1410) }))
	}
	rs = ClassifyThemes(ws)
	for _, ep := range []string{"2", "3", "4"} {
		if r := find(t, rs, ep, "ED"); r.Status == ThemeSkipped {
			t.Fatalf("preview stop classified as ED skip: %+v", r)
		}
	}

	// Dropping an episode halfway says nothing about its ED.
	w := watchEp(t, 9, "9", 1440, bothOE, nil, func(p *player) { playTo(p, 700) })
	want(t, find(t, ClassifyThemes([]*WatchSession{w}), "9", "ED"), ThemeUnknown, "", "")
}

func TestThemesChapters(t *testing.T) {
	chapters := []Chapter{
		{T: 0, Title: "Prologue"}, {T: 150, Title: "Opening"}, {T: 240, Title: "Part A"},
		{T: 760, Title: "Part B"}, {T: 1290, Title: "Ending"}, {T: 1410, Title: "Preview"},
	}
	// "Skip chapter" over the OP once: exact, no pattern needed.
	w := watchEp(t, 0, "2", 1440, bothOE, chapters, func(p *player) {
		playTo(p, 150)
		p.pos = 240
		playTo(p, 1290) // and close when the ending starts
	})
	if len(w.Chapters) != 6 || w.Chapters[1].Title != "Opening" {
		t.Fatalf("chapters not recorded: %+v", w.Chapters)
	}
	rs := ClassifyThemes([]*WatchSession{w})
	want(t, find(t, rs, "2", "OP"), ThemeSkipped, MethodChapters, ConfHigh)
	want(t, find(t, rs, "2", "ED"), ThemeSkipped, MethodChapters, ConfHigh)

	// Watched through, stopping at the preview: the ED chapter played.
	w = watchEp(t, 1, "3", 1440, bothOE, chapters, func(p *player) { playTo(p, 1412) })
	rs = ClassifyThemes([]*WatchSession{w})
	want(t, find(t, rs, "3", "OP"), ThemeWatched, MethodChapters, ConfHigh)
	want(t, find(t, rs, "3", "ED"), ThemeWatched, MethodChapters, ConfHigh)

	// The same stop without chapters: no exact data, so not a "watched" claim.
	w = watchEp(t, 2, "4", 1440, bothOE, nil, func(p *player) { playTo(p, 1412) })
	if r := find(t, ClassifyThemes([]*WatchSession{w}), "4", "ED"); r.Status != ThemeUnknown {
		t.Fatalf("without chapters: %+v", r)
	}
}

func TestThemesResumedSessionsCombine(t *testing.T) {
	// The episode is watched in two sittings; together they cover it all.
	a := watchEp(t, 0, "2", 1440, bothOE, nil, func(p *player) { playTo(p, 500) })
	b := watchEp(t, 0, "2", 1440, bothOE, nil, func(p *player) {
		p.pos = 500
		p.obs()
		p.t.End(p.now, "x")
		p.t = &Tracker{}
		p.t.SetMeta(p.key, Meta{AniID: 7, Title: "Show", Episode: "2"})
		p.t.SetThemes(p.key, bothOE)
		p.obs()
		playTo(p, 1440)
	})
	rs := ClassifyThemes([]*WatchSession{a, b})
	if len(rs) != 2 {
		t.Fatalf("one episode, two themes: %+v", rs)
	}
	want(t, find(t, rs, "2", "OP"), ThemeWatched, MethodPlayed, ConfHigh)
	want(t, find(t, rs, "2", "ED"), ThemeWatched, MethodPlayed, ConfHigh)
}

func TestCountThemesAndCoverage(t *testing.T) {
	var ws []*WatchSession
	for i, ep := range []string{"2", "3", "4"} {
		ws = append(ws, watchEp(t, i, ep, 1440, bothOE, nil, func(p *player) {
			if ep != "4" {
				p.play(2)
				p.pos += 90
			}
			playTo(p, 1440)
		}))
	}
	rs := ClassifyThemes(ws)
	counts := CountThemes(rs)
	if len(counts) != 2 {
		t.Fatalf("counts: %+v", counts)
	}
	for _, c := range counts {
		if c.Episodes != 3 {
			t.Fatalf("%s in %d episodes, want 3", c.Theme.Slug, c.Episodes)
		}
		if c.Theme.Type == "OP" && (c.Watched != 1 || c.Skipped != 0) {
			// Two skips only: a low-confidence pattern, left out.
			t.Fatalf("OP counts: %+v", c)
		}
	}
	rel, total := ThemeCoverage(rs)
	if total != 6 || rel != 4 {
		t.Fatalf("coverage %d/%d, want 4/6", rel, total)
	}
}

func TestTrackerSeeksPlayedAndBounds(t *testing.T) {
	p := newPlayer("ep.mkv", 1440)
	p.obs()
	p.play(10)
	p.pos += 90
	p.play(10)
	p.pos -= 30
	p.play(10)
	w := p.t.Live()
	if len(w.Seeks) != 2 {
		t.Fatalf("seeks: %+v", w.Seeks)
	}
	if s := w.Seeks[0]; s[0] < 9.5 || s[0] > 10.6 || s[1] < 99.5 || s[1] > 100.6 || s[2] < 9 || s[2] > 11 {
		t.Fatalf("forward seek: %v", s)
	}
	if s := w.Seeks[1]; s[1] >= s[0] {
		t.Fatalf("backward seek: %v", s)
	}
	if len(w.Played) != 3 || w.Played[0][0] != 0 || w.Played[1][0] < 79 || w.Played[2][1] < 109 {
		t.Fatalf("played: %v", w.Played)
	}

	for i := 0; i < MaxSeeks+20; i++ { // 84 more forward seeks
		p.pos += 10
		p.play(0.5)
	}
	w = p.end("idle")
	if len(w.Seeks) != MaxSeeks || w.SeeksFwd != MaxSeeks+21 { // +1: the 90 s jump above
		t.Fatalf("bounded seeks: %d kept, %d counted", len(w.Seeks), w.SeeksFwd)
	}
}

func TestTrackerChaptersCleaned(t *testing.T) {
	long := make([]Chapter, 0, MaxChapters+10)
	for i := MaxChapters + 9; i >= 0; i-- {
		long = append(long, Chapter{T: float64(i * 10), Title: "A very long chapter title that keeps going and going"})
	}
	tr := &Tracker{}
	tr.SetFileInfo("k", FileInfo{Chapters: long, AudioLang: "jpn", SubLang: "eng", HasSubs: true})
	now := time.Now()
	tr.Observe(Obs{Now: now, Key: "k", Dur: 1440})
	w := tr.Live()
	if len(w.Chapters) != MaxChapters || len([]rune(w.Chapters[0].Title)) != maxChapterTitle {
		t.Fatalf("chapters not bounded: %d, %q", len(w.Chapters), w.Chapters[0].Title)
	}
	for i := 1; i < len(w.Chapters); i++ {
		if w.Chapters[i].T < w.Chapters[i-1].T {
			t.Fatal("chapters not sorted")
		}
	}
	if w.AudioLang != "jpn" || w.SubLang != "eng" || !w.HasSubs {
		t.Fatalf("languages: %+v", w)
	}
}

func TestTrackerSeekAllocs(t *testing.T) {
	tr := &Tracker{}
	now := time.Now()
	pos := 0.0
	tr.Observe(Obs{Now: now, Key: "k", Dur: 1e9})
	allocs := testing.AllocsPerRun(1000, func() {
		now = now.Add(250 * time.Millisecond)
		pos += 30 // a seek on every poll
		tr.Observe(Obs{Now: now, Key: "k", Pos: pos, Dur: 1e9, Speed: 1})
	})
	if allocs > 0.1 {
		t.Fatalf("seeking allocates %.2f times per call", allocs)
	}
}
