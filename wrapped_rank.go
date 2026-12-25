package main

// wrapped_rank.go: "Top X% of anime fans", how the year compares with other
// AniList users.
//
// AniList has no such numbers, so the table below comes from a one-time
// random sample of public accounts, taken while making this version. Only
// the resulting steps are kept: no names, IDs or single users. Koushin never
// looks at other people's lists, and nothing about its user is sent anywhere.
//
// Both sides are counted the same way: AniList's own totals for the titles
// started in the year (statistics.startYears). The result is a rough
// estimate, so it's given in steps, rounded towards the bigger percentage.

type rankStep struct {
	Top int     // top N percent
	Min float64 // needs at least this much
}

// wrappedRankTable is one year's steps, smallest percentage first.
type wrappedRankTable struct {
	Hours, Shows, Chapters []rankStep
}

// wrappedRankTables has the sampled years. A year without a table has no
// "Top X%" page.
var wrappedRankTables = map[int]wrappedRankTable{
	// Sampled on 24 Dec 2026: 7,400 random public accounts, of which 753
	// started 3+ shows in 2026 and 371 read manga. Rounded up, so a step is
	// never claimed too early. Chapters vary too much for a top 1%.
	2026: {
		Hours:    []rankStep{{1, 1100}, {3, 600}, {5, 500}, {10, 350}, {15, 240}, {20, 185}, {25, 145}, {30, 115}, {40, 85}, {50, 55}},
		Shows:    []rankStep{{1, 190}, {3, 135}, {5, 90}, {10, 57}, {15, 44}, {20, 34}, {25, 29}, {30, 25}, {40, 17}, {50, 13}},
		Chapters: []rankStep{{3, 7500}, {5, 5750}, {10, 3050}, {15, 2000}, {20, 1500}, {25, 1050}, {30, 760}, {40, 460}, {50, 300}},
	},
}

// rankTop returns the smallest step v reaches, or 0.
func rankTop(steps []rankStep, v float64) int {
	for _, s := range steps {
		if v >= s.Min {
			return s.Top
		}
	}
	return 0
}

func (b *wrappedBuilder) rank() {
	t, ok := wrappedRankTables[b.in.Year]
	if !ok {
		return
	}
	r := &wRank{Source: srcAniList, Estimate: true}
	for _, y := range b.in.AniList.Viewer.Statistics.Anime.StartYears {
		if y.StartYear == b.in.Year {
			r.Hours = rankTop(t.Hours, float64(y.MinutesWatched)/60)
			r.Shows = rankTop(t.Shows, float64(y.Count))
		}
	}
	for _, y := range b.in.AniList.Viewer.Statistics.Manga.StartYears {
		if y.StartYear == b.in.Year {
			r.Chapters = rankTop(t.Chapters, float64(y.ChaptersRead))
		}
	}
	if r.Hours > 0 || r.Shows > 0 {
		b.doc.Rank = r
	}
}
