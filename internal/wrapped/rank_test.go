package wrapped

import "testing"

func TestWrappedRankTables(t *testing.T) {
	for year, tab := range wrappedRankTables {
		for name, steps := range map[string][]rankStep{"hours": tab.Hours, "shows": tab.Shows, "chapters": tab.Chapters} {
			if len(steps) == 0 {
				t.Errorf("%d %s: empty", year, name)
			}
			for i, s := range steps {
				if s.Top < 1 || s.Top > 50 || s.Min <= 0 {
					t.Errorf("%d %s: bad step %+v", year, name, s)
				}
				if i > 0 && (s.Top <= steps[i-1].Top || s.Min >= steps[i-1].Min) {
					t.Errorf("%d %s: steps out of order at %+v", year, name, s)
				}
			}
		}
	}
}

func TestRankTop(t *testing.T) {
	steps := []rankStep{{1, 100}, {5, 50}, {50, 10}}
	for v, want := range map[float64]int{500: 1, 100: 1, 99.9: 5, 50: 5, 11: 50, 9.9: 0, 0: 0} {
		if got := rankTop(steps, v); got != want {
			t.Errorf("rankTop(%v) = %d, want %d", v, got, want)
		}
	}
}

func TestWrappedRank(t *testing.T) {
	tab := wrappedRankTables[2026]
	build := func(year, minutes, shows, chapters int) *wRank {
		in := testInputs(nil, nil)
		in.AniList.Viewer.Statistics.Anime.StartYears = []alStartYear{{StartYear: 2020, Count: 9999, MinutesWatched: 9999999}, {StartYear: year, Count: shows, MinutesWatched: minutes}}
		in.AniList.Viewer.Statistics.Manga.StartYears = []alStartYear{{StartYear: year, ChaptersRead: chapters}}
		doc, _ := buildWrapped(in)
		return doc.Rank
	}
	if r := build(2026, int(tab.Hours[0].Min*60)+60, 1, 0); r == nil || r.Hours != tab.Hours[0].Top || r.Chapters != 0 || !r.Estimate {
		t.Errorf("biggest year: %+v", r)
	}
	if r := build(2026, 0, 0, 1e6); r != nil {
		t.Errorf("manga only: %+v, want no page", r)
	}
	if r := build(2025, 1e6, 500, 0); r != nil {
		t.Errorf("only other years: %+v, want no page", r)
	}
}
